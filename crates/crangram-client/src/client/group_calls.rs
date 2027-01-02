//! Client orchestration for group calls, scheduled rooms, raise hand, host moderation (`C01`),
//! and live broadcasts with viewer mode, screen sharing, recording indicators, and stream replay (`C02`).

pub(super) mod connection;
pub(super) mod listener;
pub(super) mod recording;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, random_i32, sync, tracked_rpc};
use crate::{
    ActiveGroupCall, ChatId, DirtySlices, GroupCallInviteScope, GroupCallJoinMode, GroupCallKind,
    GroupCallParticipantAction, GroupCallParticipantView, GroupCallRef, GroupCallSettingsAction,
    GroupCallState, JoinMutedPolicy, RoomMessagesPolicy, ScheduledReminderAction,
    updates::{UserRecord, peer_to_chat_id},
};

pub(super) const PARTICIPANTS_PAGE_LIMIT: i32 = 50;

pub(crate) fn record_chat_call(
    c: &mut TelegramClient,
    chat: ChatId,
    call: Option<&enums::InputGroupCall>,
) {
    let key = chat.stable_key();
    match call.and_then(extract_input_group_call) {
        Some(call_ref) => {
            c.chat_group_calls.insert(key, call_ref);
        }
        None => {
            c.chat_group_calls.remove(&key);
        }
    }
    refresh_active_chat_call(c);
}

pub(crate) fn refresh_active_chat_call(c: &mut TelegramClient) {
    let next = c.active_chat.and_then(|chat| {
        c.chat_group_calls
            .get(&chat.stable_key())
            .map(|&r| (chat, r))
    });
    if c.group_call.active_chat_call != next {
        c.group_call.active_chat_call = next;
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn handle_open_sheet(c: &mut TelegramClient, chat: ChatId) {
    if c.conference.is_some() {
        set_error(c, "Leave the encrypted conference first");
        return;
    }
    if chat.is_secret() || matches!(chat, ChatId::User(_)) {
        set_error(
            c,
            "Group calls and live broadcasts require a group or channel",
        );
        return;
    }
    c.group_call.open = true;
    c.group_call.target_chat = Some(chat);
    c.group_call.error = None;
    c.group_call.status_message = None;
    if let Some(call_ref) = c.chat_group_calls.get(&chat.stable_key()).copied() {
        if c.group_call
            .room
            .as_ref()
            .is_some_and(|r| r.call_ref == call_ref)
        {
            c.mark_dirty_slices(DirtySlices::CALL);
            return;
        }
        handle_load_room(c, Some(chat), call_ref);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

fn clear_room(c: &mut TelegramClient) {
    c.group_call.watching_story = None;
    super::group_call_stream::rtmp::clear(c);
    recording::detach(c);
    super::room_audio::stop(c);
    super::conference::clear(c);
    c.group_call.room = None;
    c.group_connection = None;
}

pub(crate) fn handle_close_sheet(c: &mut TelegramClient) {
    super::group_call_stream::rtmp::clear(c);
    if c.group_call.open {
        recording::detach(c);
        let story = c.group_call.watching_story.is_some();
        if story {
            connection::cancel_pending(c);
        }
        if (c.group_call.audio.is_some() || story) && c.conference.is_none() {
            handle_leave_room(c);
            super::room_audio::stop(c);
        }
        super::conference::leave(c);
        super::broadcast::cancel(c);
        c.group_call_seq = c.group_call_seq.wrapping_add(1);
        c.group_call.open = false;
        c.group_call.loading = false;
        if story || c.group_call.room.as_ref().is_some_and(|r| !r.joined) {
            clear_room(c);
        }
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn extract_conference_slug(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(crate::TelegramDeepLink::Call {
        username: None,
        slug: Some(slug),
        ..
    }) = crate::parse_telegram_link(trimmed)
    {
        return Some(slug);
    }
    if !trimmed.contains('/')
        && !trimmed.contains(':')
        && !trimmed.contains('?')
        && trimmed.len() <= 128
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Some(trimmed.to_owned());
    }
    None
}

pub(crate) fn handle_create_conference(c: &mut TelegramClient) {
    if c.group_call.loading || c.group_call.busy {
        return;
    }
    if c.group_call.room.as_ref().is_some_and(|r| r.joined) {
        c.group_call.open = true;
        set_error(c, "Leave the active call before creating a conference link");
        return;
    }
    if !c.link.is_ready() {
        super::broadcast::cancel(c);
        c.group_call_seq = c.group_call_seq.wrapping_add(1);
        c.group_call.open = true;
        c.group_call.target_chat = None;
        clear_room(c);
        c.group_call.status_message = None;
        set_error(c, "Reconnect to create a conference link");
        return;
    }
    super::broadcast::cancel(c);
    c.group_call_seq = c.group_call_seq.wrapping_add(1);
    let seq = c.group_call_seq;
    c.group_call.open = true;
    c.group_call.target_chat = None;
    clear_room(c);
    c.group_call.loading = true;
    c.group_call.error = None;
    c.group_call.status_message = None;
    let req = functions::phone::CreateConferenceCall {
        muted: false,
        video_stopped: true,
        join: false,
        random_id: random_i32(),
        public_key: None,
        block: None,
        params: None,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::CreateConferenceCall { seq },
    ) {
        c.group_call.loading = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_create_conference_result(
    c: &mut TelegramClient,
    seq: u64,
    body: &[u8],
    now_ms: u64,
) {
    if seq != c.group_call_seq {
        return;
    }
    c.group_call.loading = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(ref mut room) = c.group_call.room
        && room.chat.is_none()
    {
        room.kind = GroupCallKind::Conference;
        c.group_call.status_message = Some(if room.invite_link.is_some() {
            "Conference link ready to share".into()
        } else {
            "Conference link created".into()
        });
    } else {
        c.group_call.error = Some("Conference response did not include room details".into());
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_open_conference_link(c: &mut TelegramClient, raw_link: String) {
    if c.conference.is_some() || c.group_call.room.as_ref().is_some_and(|r| r.joined) {
        c.group_call.open = true;
        set_error(c, "Leave the active call before opening a conference link");
        return;
    }
    super::broadcast::cancel(c);
    c.group_call_seq = c.group_call_seq.wrapping_add(1);
    let seq = c.group_call_seq;
    c.group_call.open = true;
    c.group_call.target_chat = None;
    clear_room(c);
    c.group_call.loading = false;
    c.group_call.status_message = None;
    let Some(slug) = extract_conference_slug(&raw_link) else {
        set_error(c, "Enter a valid t.me/call/ conference link or slug");
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to open this conference link");
        return;
    }
    c.group_call.loading = true;
    c.group_call.error = None;
    let req = functions::phone::GetGroupCall {
        call: enums::InputGroupCall::Slug(types::InputGroupCallSlug { slug }),
        limit: PARTICIPANTS_PAGE_LIMIT,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetGroupCall { seq, chat: None },
    ) {
        c.group_call.loading = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_create_room(
    c: &mut TelegramClient,
    chat: ChatId,
    title: String,
    schedule_date: Option<i32>,
    kind: GroupCallKind,
) {
    if kind == GroupCallKind::LiveStory {
        return;
    }
    if c.group_call.loading || c.group_call.busy {
        return;
    }
    if c.conference.is_some() {
        set_error(c, "Leave the encrypted conference first");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to start a group call or live broadcast");
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Group or channel peer is unavailable");
        return;
    };
    let clean_title = title.trim();
    let req = functions::phone::CreateGroupCall {
        rtmp_stream: kind == GroupCallKind::LiveStream,
        peer,
        random_id: random_i32(),
        title: (!clean_title.is_empty()).then(|| clean_title.to_owned()),
        schedule_date,
    };
    c.group_call.open = true;
    c.group_call.target_chat = Some(chat);
    c.group_call.loading = true;
    c.group_call.error = None;
    c.group_call.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::CreateGroupCall { chat, kind },
    ) {
        c.group_call.loading = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_create_room_result(
    c: &mut TelegramClient,
    chat: ChatId,
    kind: GroupCallKind,
    body: &[u8],
    now_ms: u64,
) {
    c.group_call.loading = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(ref mut room) = c.group_call.room
        && room.chat == Some(chat)
    {
        if kind == GroupCallKind::LiveStream {
            room.kind = GroupCallKind::LiveStream;
        }
        c.group_call.status_message = Some(if room.schedule_date.is_some() {
            "Scheduled room created".into()
        } else {
            format!("{} started", room.kind.label())
        });
    } else if let Some(&call_ref) = c.chat_group_calls.get(&chat.stable_key()) {
        handle_load_room(c, Some(chat), call_ref);
        return;
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_load_room(
    c: &mut TelegramClient,
    chat: Option<ChatId>,
    call_ref: GroupCallRef,
) {
    if c.conference.is_some()
        && c.group_call
            .room
            .as_ref()
            .is_none_or(|room| room.call_ref != call_ref)
    {
        set_error(c, "Leave the encrypted conference first");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to load room details");
        return;
    }
    // Stream discovery can reload the room using its publisher. That peer may have
    // a different ordinary call. Keep all story refreshes outside the chat index.
    let chat = if let Some(story) = c.group_call.watching_story {
        if story.target.call != call_ref {
            return;
        }
        None
    } else {
        chat
    };
    recording::detach(c);
    super::broadcast::cancel(c);
    if c.group_call
        .room
        .as_ref()
        .is_some_and(|room| room.call_ref != call_ref)
    {
        clear_room(c);
    }
    c.group_call_seq = c.group_call_seq.wrapping_add(1);
    let seq = c.group_call_seq;
    c.group_call.open = true;
    c.group_call.target_chat = chat;
    c.group_call.loading = true;
    c.group_call.error = None;
    let req = functions::phone::GetGroupCall {
        call: input_group_call(call_ref),
        limit: PARTICIPANTS_PAGE_LIMIT,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetGroupCall { seq, chat },
    ) {
        c.group_call.loading = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_load_room_result(
    c: &mut TelegramClient,
    seq: u64,
    chat: Option<ChatId>,
    body: &[u8],
) {
    if seq != c.group_call_seq {
        return;
    }
    c.group_call.loading = false;
    let Ok(resp) = types::phone::GroupCall::from_bytes(body) else {
        set_error(c, "Unexpected group call reply from Telegram");
        return;
    };
    let watching = c.group_call.watching_story;
    if let Some(story) = watching {
        match &resp.call {
            enums::GroupCall::Discarded(call) => {
                super::stories::tray::discarded(c, Some(story.peer), call.id);
                listener::end(c);
                return;
            }
            enums::GroupCall::GroupCall(gc)
                if gc.id != story.target.call.id
                    || gc.access_hash != story.target.call.access_hash
                    || gc.conference =>
            {
                set_error(c, "The live story changed. Reopen it from Stories.");
                return;
            }
            _ => {}
        }
    }
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    match resp.call {
        enums::GroupCall::Discarded(disc) => {
            if let Some(chat) = chat {
                c.chat_group_calls.remove(&chat.stable_key());
            }
            refresh_active_chat_call(c);
            if c.group_call
                .room
                .as_ref()
                .is_some_and(|r| r.call_ref.id == disc.id)
            {
                super::broadcast::cancel(c);
                clear_room(c);
            }
            c.group_call.status_message = Some("This room has ended".into());
            c.mark_dirty_slices(DirtySlices::CALL);
        }
        enums::GroupCall::GroupCall(gc) if gc.min => {
            if let Some(room) = c
                .group_call
                .room
                .as_mut()
                .filter(|room| room.call_ref.id == gc.id)
            {
                if gc.version >= room.version {
                    apply_tl_call_to_room(room, &gc);
                }
                c.mark_dirty_slices(DirtySlices::CALL);
            } else {
                set_error(
                    c,
                    "Telegram returned incomplete room details. Refresh the room.",
                );
            }
        }
        enums::GroupCall::GroupCall(gc) => {
            let mut room = build_room_from_tl(
                c,
                chat.or_else(|| watching.map(|story| story.peer)),
                &gc,
                &resp.participants,
                resp.participants_next_offset,
            );
            if watching.is_some() {
                listener::restrict(&mut room);
            }
            let should_load_channels = room.has_broadcast_timeline();
            if let Some(chat) = chat.filter(|_| watching.is_none()) {
                c.chat_group_calls.insert(chat.stable_key(), room.call_ref);
            }
            c.group_call.room = Some(room);
            super::group_call_stream::policy::load(c);
            refresh_active_chat_call(c);
            c.mark_dirty_slices(DirtySlices::CALL);
            if should_load_channels {
                super::broadcast::load(c);
            }
        }
    }
}

pub(crate) fn handle_leave_room(c: &mut TelegramClient) {
    super::room_audio::screen_share::stop(c);
    super::room_audio::camera::stop(c);
    super::room_audio::viewer::stop(c);
    super::room_audio::mute(c);
    if c.conference.is_some() {
        super::conference::leave(c);
        return;
    }
    if c.group_call.busy {
        return;
    }
    let Some(room) = c.group_call.room.clone() else {
        return;
    };
    if !room.joined {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to leave this room cleanly");
        return;
    }
    super::room_audio::stop(c);
    let req = functions::phone::LeaveGroupCall {
        call: input_group_call(room.call_ref),
        source: room.self_source,
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::LeaveGroupCall {
            call_id: room.call_ref.id,
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_leave_room_result(c: &mut TelegramClient, call_id: i64, body: &[u8], now_ms: u64) {
    c.group_call.busy = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_id
    {
        c.group_connection = None;
        room.joined = false;
        room.media_mode = None;
        room.self_muted = true;
        room.self_hand_raised = false;
        super::broadcast::cancel(c);
        c.group_call.status_message = Some("Left room".into());
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_discard_room(c: &mut TelegramClient) {
    if c.group_call.busy {
        return;
    }
    let Some(room) = c.group_call.room.clone() else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to end this room");
        return;
    }
    let req = functions::phone::DiscardGroupCall {
        call: input_group_call(room.call_ref),
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::DiscardGroupCall {
            chat: room.chat,
            call_id: room.call_ref.id,
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_discard_room_result(
    c: &mut TelegramClient,
    chat: Option<ChatId>,
    call_id: i64,
    body: &[u8],
    now_ms: u64,
) {
    c.group_call.busy = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(chat) = chat {
        c.chat_group_calls.remove(&chat.stable_key());
    }
    refresh_active_chat_call(c);
    if c.group_call
        .room
        .as_ref()
        .is_some_and(|r| r.call_ref.id == call_id)
    {
        super::broadcast::cancel(c);
        clear_room(c);
        c.group_call.status_message = Some("Room ended for all participants".into());
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_load_more_participants(c: &mut TelegramClient) {
    if c.group_call.participants_loading {
        return;
    }
    let Some(room) = c.group_call.room.clone() else {
        return;
    };
    if room.participants_next_offset.is_empty() {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to load more participants");
        return;
    }
    let req = functions::phone::GetGroupParticipants {
        call: input_group_call(room.call_ref),
        ids: Vec::new(),
        sources: Vec::new(),
        offset: room.participants_next_offset,
        limit: PARTICIPANTS_PAGE_LIMIT,
    };
    c.group_call.participants_loading = true;
    c.group_call.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetGroupCallParticipants {
            call_id: room.call_ref.id,
        },
    ) {
        c.group_call.participants_loading = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_load_more_participants_result(c: &mut TelegramClient, call_id: i64, body: &[u8]) {
    c.group_call.participants_loading = false;
    let Ok(resp) = types::phone::GroupParticipants::from_bytes(body) else {
        set_error(c, "Unexpected group participants reply from Telegram");
        return;
    };
    sync::ingest_users_chats(c, &resp.users, &resp.chats);
    let decoded: Vec<GroupCallParticipantView> = resp
        .participants
        .iter()
        .filter(|p| !p.left)
        .map(|p| decode_participant(c, p))
        .collect();
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_id
    {
        room.participants_count = resp.count.max(room.participants_count);
        room.version = resp.version;
        room.participants_next_offset = resp.next_offset;
        for part in decoded {
            upsert_participant(&mut room.participants, part);
        }
        super::room_audio::viewer::reconcile(c);
        super::broadcast::participants_changed(c);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_edit_participant(
    c: &mut TelegramClient,
    peer: ChatId,
    action: GroupCallParticipantAction,
) {
    if c.group_call.busy {
        return;
    }
    let Some(room) = c.group_call.room.clone() else {
        return;
    };
    if room.kind == GroupCallKind::Conference {
        set_error(
            c,
            "Media controls are unavailable in a text-only conference",
        );
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update participant state");
        return;
    }
    let is_self = c.session.user_id.map(ChatId::User) == Some(peer);
    let tl_peer = if is_self {
        enums::InputPeer::Self_(types::InputPeerSelf)
    } else if let Some(input) = c.input_peer_for(peer) {
        input
    } else {
        set_error(c, "Participant peer is unavailable");
        return;
    };
    let (muted, volume, raise_hand) = match action {
        GroupCallParticipantAction::Mute => (Some(true), None, None),
        GroupCallParticipantAction::Unmute | GroupCallParticipantAction::AllowSelfUnmute => {
            (Some(false), None, None)
        }
        GroupCallParticipantAction::RaiseHand => (None, None, Some(true)),
        GroupCallParticipantAction::LowerHand => (None, None, Some(false)),
        GroupCallParticipantAction::SetVolume(pct) => {
            let clamped = pct.clamp(0, 200);
            (None, Some(clamped * 100), None)
        }
    };
    let req = functions::phone::EditGroupCallParticipant {
        call: input_group_call(room.call_ref),
        participant: tl_peer,
        muted,
        volume,
        raise_hand,
        video_stopped: None,
        video_paused: None,
        presentation_paused: None,
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::EditGroupCallParticipant {
            call_id: room.call_ref.id,
            peer,
            action,
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_edit_participant_result(
    c: &mut TelegramClient,
    call_id: i64,
    peer: ChatId,
    action: GroupCallParticipantAction,
    body: &[u8],
    now_ms: u64,
) {
    c.group_call.busy = false;
    sync::handle_updates_bytes(c, body, now_ms);
    let is_self = c.session.user_id.map(ChatId::User) == Some(peer);
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_id
    {
        if is_self {
            match action {
                GroupCallParticipantAction::Mute => room.self_muted = true,
                GroupCallParticipantAction::Unmute
                | GroupCallParticipantAction::AllowSelfUnmute => {
                    room.self_muted = false;
                }
                GroupCallParticipantAction::RaiseHand => room.self_hand_raised = true,
                GroupCallParticipantAction::LowerHand => room.self_hand_raised = false,
                GroupCallParticipantAction::SetVolume(_) => {}
            }
        }
        if let Some(part) = room.participants.iter_mut().find(|p| p.peer == peer) {
            match action {
                GroupCallParticipantAction::Mute => {
                    part.muted = true;
                    if !is_self {
                        part.can_self_unmute = false;
                    }
                }
                GroupCallParticipantAction::Unmute => part.muted = false,
                GroupCallParticipantAction::AllowSelfUnmute => {
                    part.can_self_unmute = true;
                    part.raise_hand_rating = None;
                }
                GroupCallParticipantAction::RaiseHand => {
                    part.raise_hand_rating = Some(1);
                }
                GroupCallParticipantAction::LowerHand => {
                    part.raise_hand_rating = None;
                }
                GroupCallParticipantAction::SetVolume(pct) => {
                    part.volume_percent = pct.clamp(0, 200);
                }
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_export_invite(c: &mut TelegramClient, scope: GroupCallInviteScope) {
    if c.group_call.busy {
        return;
    }
    let Some(room) = c.group_call.room.clone() else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to export an invitation link");
        return;
    }
    let req = functions::phone::ExportGroupCallInvite {
        can_self_unmute: scope == GroupCallInviteScope::Speakers,
        call: input_group_call(room.call_ref),
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ExportGroupCallInvite {
            call_id: room.call_ref.id,
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_export_invite_result(c: &mut TelegramClient, call_id: i64, body: &[u8]) {
    c.group_call.busy = false;
    let Ok(resp) = types::phone::ExportedGroupCallInvite::from_bytes(body) else {
        set_error(c, "Unexpected group call invite reply from Telegram");
        return;
    };
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_id
    {
        room.invite_link = Some(resp.link);
        c.group_call.status_message = Some("Invitation link ready".into());
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_update_settings(c: &mut TelegramClient, action: GroupCallSettingsAction) {
    if c.group_call.busy {
        return;
    }
    let Some(room) = c.group_call.room.clone() else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update room settings");
        return;
    }
    let (reset_invite_hash, join_muted, messages_enabled) = match action {
        GroupCallSettingsAction::SetJoinMuted(policy) => {
            (false, Some(policy == JoinMutedPolicy::JoinMuted), None)
        }
        GroupCallSettingsAction::SetMessagesEnabled(policy) => {
            (false, None, Some(policy == RoomMessagesPolicy::Enabled))
        }
        GroupCallSettingsAction::ResetInviteLink => (true, None, None),
    };
    let req = functions::phone::ToggleGroupCallSettings {
        reset_invite_hash,
        call: input_group_call(room.call_ref),
        join_muted,
        messages_enabled,
        send_paid_messages_stars: None,
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ToggleGroupCallSettings {
            call_id: room.call_ref.id,
            action,
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_update_settings_result(
    c: &mut TelegramClient,
    call_id: i64,
    action: GroupCallSettingsAction,
    body: &[u8],
    now_ms: u64,
) {
    c.group_call.busy = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_id
    {
        match action {
            GroupCallSettingsAction::SetJoinMuted(policy) => {
                room.join_muted = policy == JoinMutedPolicy::JoinMuted;
            }
            GroupCallSettingsAction::SetMessagesEnabled(policy) => {
                room.messages_enabled = policy == RoomMessagesPolicy::Enabled;
            }
            GroupCallSettingsAction::ResetInviteLink => {
                room.invite_link = None;
            }
        }
        c.group_call.status_message = Some("Room settings updated".into());
        super::group_call_stream::policy::load(c);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_start_scheduled(c: &mut TelegramClient) {
    if c.group_call.busy {
        return;
    }
    let Some(room) = c.group_call.room.clone() else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to start scheduled room");
        return;
    }
    let req = functions::phone::StartScheduledGroupCall {
        call: input_group_call(room.call_ref),
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::StartScheduledGroupCall {
            call_id: room.call_ref.id,
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_start_scheduled_result(
    c: &mut TelegramClient,
    call_id: i64,
    body: &[u8],
    now_ms: u64,
) {
    c.group_call.busy = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_id
    {
        room.schedule_date = None;
        c.group_call.status_message = Some("Scheduled room is now live".into());
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_toggle_scheduled_reminder(
    c: &mut TelegramClient,
    action: ScheduledReminderAction,
) {
    if c.group_call.busy {
        return;
    }
    let Some(room) = c.group_call.room.clone() else {
        return;
    };
    if !c.link.is_ready() {
        set_error(c, "Reconnect to update reminder subscription");
        return;
    }
    let subscribed = action == ScheduledReminderAction::Subscribe;
    let req = functions::phone::ToggleGroupCallStartSubscription {
        call: input_group_call(room.call_ref),
        subscribed,
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ToggleGroupCallStartSubscription {
            call_id: room.call_ref.id,
            action,
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_toggle_scheduled_reminder_result(
    c: &mut TelegramClient,
    call_id: i64,
    action: ScheduledReminderAction,
    body: &[u8],
    now_ms: u64,
) {
    c.group_call.busy = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_id
    {
        room.schedule_subscribed = action == ScheduledReminderAction::Subscribe;
        c.group_call.status_message = Some(if room.schedule_subscribed {
            "Reminder enabled for scheduled start".into()
        } else {
            "Reminder removed".into()
        });
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_seek_replay(c: &mut TelegramClient, timestamp_ms: Option<i64>) {
    let Some(room) = &mut c.group_call.room else {
        return;
    };
    if room.live_edge_ms().is_none()
        || !c.group_call.open
        || c.group_call.loading
        || c.group_call.stream_channels_loading
        || c.group_call.busy
        || timestamp_ms.is_some_and(|at| at < 0)
    {
        return;
    }
    room.replay_timestamp_ms = room.replay_position(timestamp_ms);
    super::broadcast::seek(c);
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_sequenced_group_call_error(c: &mut TelegramClient, seq: u64, err: &RpcErrorInfo) {
    if seq != c.group_call_seq {
        return;
    }
    on_group_call_error(c, err);
}

pub(crate) fn on_group_call_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.group_call.loading = false;
    c.group_call.busy = false;
    c.group_call.participants_loading = false;
    c.group_call.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::CALL);
}

fn broadcast_end(c: &mut TelegramClient, id: i64) {
    c.chat_group_calls.retain(|_, call| call.id != id);
    refresh_active_chat_call(c);
    if c.group_call
        .room
        .as_ref()
        .is_some_and(|room| room.call_ref.id == id)
    {
        super::broadcast::cancel(c);
        clear_room(c);
        c.group_call.status_message = Some("Room ended".into());
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn on_live_group_call_update(c: &mut TelegramClient, u: &types::UpdateGroupCall) {
    if u.live_story {
        super::story_extras::live::call_update(c, u);
        if let enums::GroupCall::Discarded(call) = &u.call {
            super::stories::tray::discarded(
                c,
                u.peer.as_ref().map(|p| peer_to_chat_id(p)),
                call.id,
            );
        }
        let Some(story) = c.group_call.watching_story else {
            return;
        };
        if u.peer
            .as_ref()
            .is_some_and(|peer| peer_to_chat_id(peer) != story.peer)
        {
            return;
        }
        match &u.call {
            enums::GroupCall::Discarded(gc) if gc.id == story.target.call.id => listener::end(c),
            enums::GroupCall::GroupCall(gc) if gc.id == story.target.call.id && !gc.conference => {
                if let Some(room) = c
                    .group_call
                    .room
                    .as_mut()
                    .filter(|r| r.call_ref == story.target.call && r.version <= gc.version)
                {
                    let route = room.stream_dc_id;
                    apply_tl_call_to_room(room, gc);
                    listener::restrict(room);
                    if route != room.stream_dc_id {
                        room.stream_channels.clear();
                        super::broadcast::route_changed(c);
                    }
                    c.mark_dirty_slices(DirtySlices::CALL);
                }
            }
            _ => {}
        }
        return;
    }
    let peer_chat = u.peer.as_ref().map(peer_to_chat_id);
    match &u.call {
        enums::GroupCall::Discarded(disc) => {
            broadcast_end(c, disc.id);
        }
        enums::GroupCall::GroupCall(gc) => {
            let previous = c
                .group_call
                .room
                .as_ref()
                .filter(|room| room.call_ref.id == gc.id);
            if (gc.min && previous.is_none())
                || previous.is_some_and(|room| room.version > gc.version)
            {
                return;
            }
            let call_ref = GroupCallRef {
                id: gc.id,
                access_hash: gc.access_hash,
            };
            if let Some(chat) = peer_chat {
                c.chat_group_calls.insert(chat.stable_key(), call_ref);
            }
            if c.group_call.watching_story.is_some() {
                refresh_active_chat_call(c);
                return;
            }
            let target = peer_chat
                .or_else(|| c.group_call.room.as_ref().and_then(|r| r.chat))
                .or(c.group_call.target_chat);
            if let Some(ref mut room) = c.group_call.room
                && room.call_ref.id == gc.id
            {
                let previous = room.stream_dc_id;
                let recording = room.record_start_date;
                apply_tl_call_to_room(room, gc);
                if recording != room.record_start_date {
                    c.group_call.recording_stopped = None;
                    c.group_call.status_message = None;
                }
                if previous != room.stream_dc_id {
                    room.stream_channels.clear();
                    // Channel discovery checks the selected timestamp against the new edge.
                    super::broadcast::route_changed(c);
                }
            } else if c.group_call.open
                && c.conference.is_none()
                && ((target.is_some() && c.group_call.target_chat == target)
                    || (peer_chat.is_none() && c.group_call.target_chat.is_none()))
            {
                recording::detach(c);
                let room = build_room_from_tl(c, target, gc, &[], String::new());
                super::broadcast::cancel(c);
                super::room_audio::stop(c);
                c.group_connection = None;
                c.group_call.room = Some(room);
                super::group_call_stream::policy::load(c);
            }
            refresh_active_chat_call(c);
            c.mark_dirty_slices(DirtySlices::CALL);
        }
    }
    super::room_audio::screen_share::room_changed(c);
}

pub(crate) fn on_live_participants_update(
    c: &mut TelegramClient,
    u: &types::UpdateGroupCallParticipants,
) {
    let Some(call_ref) = extract_input_group_call(&u.call) else {
        return;
    };
    let updates: Vec<(ChatId, bool, GroupCallParticipantView)> = u
        .participants
        .iter()
        .map(|p| {
            let view = decode_participant(c, p);
            (view.peer, p.left, view)
        })
        .collect();
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_ref.id
    {
        room.version = u.version;
        let mut departed = false;
        let mut silenced = false;
        for (peer, left, view) in updates {
            if view.is_self && view.source == room.self_source {
                departed |= left;
                silenced |= view.muted;
            }
            if left {
                room.participants.retain(|p| p.peer != peer);
            } else {
                if view.is_self {
                    room.self_muted = view.muted;
                    room.self_hand_raised = view.raise_hand_rating.is_some();
                }
                upsert_participant(&mut room.participants, view);
            }
        }
        if departed {
            room.joined = false;
            super::room_audio::stop(c);
            super::conference::clear(c);
        } else if silenced {
            super::room_audio::mute(c);
        }
        super::room_audio::viewer::reconcile(c);
        super::broadcast::participants_changed(c);
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.group_call.watching_story.is_some() {
        connection::cancel_pending(c);
        c.group_call_seq = c.group_call_seq.wrapping_add(1);
        clear_room(c);
        c.group_call.error = Some("Disconnected. Reopen the live story to watch again.".into());
        c.mark_dirty_slices(DirtySlices::CALL);
    }
    super::group_call_stream::rtmp::clear(c);
    if c.room_audio.is_some() {
        super::room_audio::stop(c);
        c.group_connection = None;
        if let Some(room) = &mut c.group_call.room {
            room.joined = false;
            room.self_muted = true;
            room.media_mode = None;
        }
        c.group_call.error = Some("Disconnected from room audio".into());
    }
    let changed = c.group_call.loading
        || c.group_call.busy
        || c.group_call.participants_loading
        || c.group_call.stream_channels_loading
        || c.group_call.broadcast.is_some();
    c.group_call.loading = false;
    c.group_call.busy = false;
    c.group_call.participants_loading = false;
    super::broadcast::cancel(c);
    if changed {
        c.group_call.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    super::group_call_stream::rtmp::clear(c);
    super::room_audio::stop(c);
    super::conference::clear(c);
    super::broadcast::cancel(c);
    c.group_call_seq = c.group_call_seq.wrapping_add(1);
    c.group_connection = None;
    c.chat_group_calls.clear();
    c.group_call = GroupCallState::default();
}

fn build_room_from_tl(
    c: &TelegramClient,
    chat: Option<ChatId>,
    gc: &types::GroupCall,
    raw_participants: &[types::GroupCallParticipant],
    next_offset: String,
) -> ActiveGroupCall {
    let chat_title = chat.map_or_else(
        || "Encrypted Conference".to_owned(),
        |id| resolve_chat_title(c, id),
    );
    let is_broadcast = matches!(
        chat,
        Some(ChatId::Channel(cid)) if c.chats.get(&cid).is_some_and(|ch| ch.is_broadcast)
    );
    let kind = if gc.conference || chat.is_none() {
        GroupCallKind::Conference
    } else if gc.rtmp_stream || gc.listeners_hidden || is_broadcast {
        GroupCallKind::LiveStream
    } else {
        GroupCallKind::VoiceChat
    };
    let mut participants = Vec::with_capacity(raw_participants.len());
    let mut self_muted = gc.join_muted;
    let mut self_hand_raised = false;
    let mut self_source = 0;
    for raw in raw_participants {
        if raw.left {
            continue;
        }
        let view = decode_participant(c, raw);
        if view.is_self {
            self_muted = view.muted;
            self_hand_raised = view.raise_hand_rating.is_some();
            self_source = view.source;
        }
        participants.push(view);
    }
    let existing = c
        .group_call
        .room
        .as_ref()
        .filter(|r| r.call_ref.id == gc.id);
    ActiveGroupCall {
        chat,
        chat_title: chat_title.clone(),
        call_ref: GroupCallRef {
            id: gc.id,
            access_hash: gc.access_hash,
        },
        kind,
        title: gc
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map_or(chat_title, str::to_owned),
        participants_count: gc.participants_count,
        joined: existing.is_some_and(|r| r.joined),
        join_mode: existing.map_or(GroupCallJoinMode::Speaker, |r| r.join_mode),
        media_mode: existing.and_then(|r| r.media_mode),
        self_source: if self_source != 0 {
            self_source
        } else {
            existing.map_or(0, |r| r.self_source)
        },
        self_muted,
        self_hand_raised,
        join_muted: gc.join_muted,
        can_manage: gc.can_change_join_muted || gc.creator,
        messages_enabled: gc.messages_enabled,
        schedule_date: gc.schedule_date,
        schedule_subscribed: gc.schedule_start_subscribed,
        record_start_date: gc.record_start_date,
        record_video_active: gc.record_video_active,
        rtmp_stream: gc.rtmp_stream,
        listeners_hidden: gc.listeners_hidden,
        invite_link: gc
            .invite_link
            .clone()
            .or_else(|| existing.and_then(|r| r.invite_link.clone())),
        participants,
        participants_next_offset: next_offset,
        stream_dc_id: stream_dc(gc),
        stream_channels: existing
            .filter(|r| r.stream_dc_id == stream_dc(gc))
            .map_or_else(Vec::new, |r| r.stream_channels.clone()),
        // A new data center invalidates channel metadata, not the user's replay selection.
        replay_timestamp_ms: existing.and_then(|r| r.replay_timestamp_ms),
        comments: existing.map_or_else(Vec::new, |r| r.comments.clone()),
        rtmp: existing.and_then(|r| r.rtmp.clone()),
        version: gc.version,
    }
}

fn stream_dc(gc: &types::GroupCall) -> Option<i16> {
    gc.stream_dc_id
        .and_then(|dc| i16::try_from(dc).ok())
        .filter(|dc| *dc > 0)
}

fn apply_tl_call_to_room(room: &mut ActiveGroupCall, gc: &types::GroupCall) {
    if gc.conference {
        room.kind = GroupCallKind::Conference;
    }
    room.participants_count = gc.participants_count;
    if let Some(title) = gc.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        title.clone_into(&mut room.title);
    }
    // Telegram's min groupCall omits host permissions and the stream route.
    // https://core.telegram.org/constructor/groupCall
    if !gc.min {
        room.join_muted = gc.join_muted;
        room.can_manage = gc.can_change_join_muted || gc.creator;
        if !room.can_manage {
            room.rtmp = None;
        }
        room.schedule_subscribed = gc.schedule_start_subscribed;
        room.stream_dc_id = stream_dc(gc);
        if gc.invite_link.is_some() {
            room.invite_link.clone_from(&gc.invite_link);
        }
    }
    if !gc.min || gc.schedule_date.is_some() {
        room.schedule_date = gc.schedule_date;
    }
    if !gc.min || gc.record_start_date.is_some() {
        room.record_start_date = gc.record_start_date;
        room.record_video_active = gc.record_start_date.is_some() && gc.record_video_active;
    }
    if !gc.min || gc.rtmp_stream {
        room.rtmp_stream = gc.rtmp_stream;
    }
    if !gc.min || gc.messages_enabled {
        room.messages_enabled = gc.messages_enabled;
    }
    if !gc.min || gc.listeners_hidden {
        room.listeners_hidden = gc.listeners_hidden;
    }
    room.version = gc.version;
}

pub(super) fn decode_participant(
    c: &TelegramClient,
    raw: &types::GroupCallParticipant,
) -> GroupCallParticipantView {
    let peer = peer_to_chat_id(&raw.peer);
    let is_self = raw.self_ || c.session.user_id.map(ChatId::User) == Some(peer);
    let display_name = if is_self {
        "You".to_owned()
    } else {
        resolve_chat_title(c, peer)
    };
    let endpoint = |video: &types::GroupCallParticipantVideo| {
        (!video.paused && !video.endpoint.is_empty()).then(|| video.endpoint.clone())
    };
    GroupCallParticipantView {
        peer,
        display_name,
        source: raw.source,
        is_self,
        muted: raw.muted,
        can_self_unmute: raw.can_self_unmute,
        muted_by_you: raw.muted_by_you,
        raise_hand_rating: raw.raise_hand_rating,
        volume_percent: raw.volume.map_or(100, |v| (v / 100).clamp(0, 200)),
        has_video: raw.video.is_some(),
        camera_endpoint: raw.video.as_ref().and_then(endpoint),
        presentation_endpoint: raw.presentation.as_ref().and_then(endpoint),
        is_screen_sharing: raw.presentation.is_some(),
        active_date: raw.active_date,
    }
}

fn upsert_participant(list: &mut Vec<GroupCallParticipantView>, part: GroupCallParticipantView) {
    if let Some(existing) = list.iter_mut().find(|p| p.peer == part.peer) {
        *existing = part;
    } else {
        list.push(part);
    }
}

pub(super) fn extract_input_group_call(call: &enums::InputGroupCall) -> Option<GroupCallRef> {
    match call {
        enums::InputGroupCall::InputGroupCall(gc) => Some(GroupCallRef {
            id: gc.id,
            access_hash: gc.access_hash,
        }),
        _ => None,
    }
}

pub(super) fn input_group_call(call_ref: GroupCallRef) -> enums::InputGroupCall {
    enums::InputGroupCall::InputGroupCall(types::InputGroupCall {
        id: call_ref.id,
        access_hash: call_ref.access_hash,
    })
}

pub(super) fn resolve_chat_title(c: &TelegramClient, chat: ChatId) -> String {
    if let Some(dialog) = c.dialogs.get(&chat.stable_key()) {
        return dialog.title.clone();
    }
    match chat {
        ChatId::User(uid) => c
            .users
            .get(&uid)
            .map_or_else(|| format!("User {uid}"), UserRecord::display_name),
        ChatId::Group(gid) => c
            .chats
            .get(&gid)
            .map_or_else(|| format!("Group {gid}"), |ch| ch.title.clone()),
        ChatId::Channel(cid) => c
            .chats
            .get(&cid)
            .map_or_else(|| format!("Channel {cid}"), |ch| ch.title.clone()),
        ChatId::Secret(sid) => format!("Secret #{sid}"),
    }
}

pub(super) fn set_error(c: &mut TelegramClient, msg: &str) {
    c.group_call.error = Some(msg.to_owned());
    c.mark_dirty_slices(DirtySlices::CALL);
}
