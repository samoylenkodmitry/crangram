//! Live stream comment overlay, moderation (`L884`), and external RTMP credentials (`L885`).

use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};

use super::{
    PendingRpc, TelegramClient,
    group_calls::{extract_input_group_call, input_group_call, resolve_chat_title, set_error},
    random_i64, sync, tracked_rpc,
};
use crate::{
    DirtySlices, GroupCallCommentItem, GroupCallCommentModeration, GroupCallRtmpConfig,
    RtmpKeyVisibility, RtmpUrlAction, updates::peer_to_chat_id,
};

pub(super) const MAX_LIVE_COMMENTS: usize = 120;

pub(crate) fn handle_send_comment(c: &mut TelegramClient, text: String) {
    if c.group_call
        .room
        .as_ref()
        .is_some_and(|room| room.kind == crate::GroupCallKind::Conference)
    {
        set_error(c, "Join the encrypted conference chat to send messages");
        return;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to comment during this live stream");
        return;
    }
    let Some((call_ref, messages_enabled)) = c
        .group_call
        .room
        .as_ref()
        .map(|r| (r.call_ref, r.messages_enabled))
    else {
        return;
    };
    if !messages_enabled {
        set_error(c, "Comments are disabled for this live stream");
        return;
    }
    let req = functions::phone::SendGroupCallMessage {
        call: input_group_call(call_ref),
        random_id: random_i64(),
        message: types::TextWithEntities {
            text: trimmed.to_owned(),
            entities: Vec::new(),
        },
        // CranGram only sends free live comments; paid Stars highlights are never authorized.
        allow_paid_stars: None,
        send_as: None,
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    c.group_call.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SendGroupCallMessage {
            call_id: call_ref.id,
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_send_comment_result(
    c: &mut TelegramClient,
    call_id: i64,
    body: &[u8],
    now_ms: u64,
) {
    c.group_call.busy = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if c.group_call
        .room
        .as_ref()
        .is_some_and(|r| r.call_ref.id == call_id)
    {
        c.group_call.status_message = Some("Comment sent".into());
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_delete_comments(
    c: &mut TelegramClient,
    message_ids: Vec<i32>,
    moderation: GroupCallCommentModeration,
) {
    if message_ids.is_empty() {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to moderate live stream comments");
        return;
    }
    let Some((call_ref, can_manage)) = c
        .group_call
        .room
        .as_ref()
        .map(|r| (r.call_ref, r.can_manage))
    else {
        return;
    };
    if !can_manage {
        set_error(c, "Only stream administrators can delete viewer comments");
        return;
    }
    let req = functions::phone::DeleteGroupCallMessages {
        report_spam: moderation.report_spam(),
        call: input_group_call(call_ref),
        messages: message_ids.clone(),
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    c.group_call.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::DeleteGroupCallMessages {
            call_id: call_ref.id,
            message_ids,
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_delete_comments_result(
    c: &mut TelegramClient,
    call_id: i64,
    message_ids: &[i32],
    body: &[u8],
    now_ms: u64,
) {
    c.group_call.busy = false;
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_id
    {
        room.comments.retain(|msg| !message_ids.contains(&msg.id));
        c.group_call.status_message = Some("Comment removed".into());
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_load_rtmp_url(c: &mut TelegramClient, action: RtmpUrlAction) {
    if !c.link.is_ready() {
        set_error(c, "Reconnect to load external RTMP stream credentials");
        return;
    }
    let target_chat = c
        .group_call
        .room
        .as_ref()
        .and_then(|r| r.chat)
        .or(c.group_call.target_chat);
    let Some(chat) = target_chat else {
        set_error(c, "Open a channel or group broadcast to configure RTMP");
        return;
    };
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Broadcast peer is unavailable");
        return;
    };
    let call_id = c.group_call.room.as_ref().map(|r| r.call_ref.id);
    if let Some(ref mut room) = c.group_call.room {
        let cfg = room.rtmp.get_or_insert_with(GroupCallRtmpConfig::default);
        cfg.loading = true;
    }
    c.group_call.error = None;
    c.group_call.status_message = None;
    let req = functions::phone::GetGroupCallStreamRtmpUrl {
        live_story: false,
        peer,
        revoke: action.revoke(),
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetGroupCallRtmpUrl { call_id, action },
    ) {
        if let Some(ref mut room) = c.group_call.room
            && let Some(ref mut cfg) = room.rtmp
        {
            cfg.loading = false;
        }
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_load_rtmp_url_result(
    c: &mut TelegramClient,
    call_id: Option<i64>,
    action: RtmpUrlAction,
    body: &[u8],
) {
    let Ok(rtmp) = types::phone::GroupCallStreamRtmpUrl::from_bytes(body) else {
        if let Some(ref mut room) = c.group_call.room
            && let Some(ref mut cfg) = room.rtmp
        {
            cfg.loading = false;
        }
        set_error(c, "Failed to decode RTMP stream credentials");
        return;
    };
    if let Some(ref mut room) = c.group_call.room
        && (call_id.is_none() || Some(room.call_ref.id) == call_id)
    {
        let prev_revoked = room.rtmp.as_ref().map_or(0, |r| r.revoked_count);
        room.rtmp_stream = true;
        room.rtmp = Some(GroupCallRtmpConfig {
            url: rtmp.url,
            stream_key: rtmp.key,
            // Always return to masked visibility after fetch or key rotation.
            visibility: RtmpKeyVisibility::Masked,
            loading: false,
            revoked_count: if action.revoke() {
                prev_revoked.saturating_add(1)
            } else {
                prev_revoked
            },
        });
        c.group_call.status_message = Some(if action.revoke() {
            "Stream key revoked and rotated (masked)".into()
        } else {
            "RTMP stream server ready (key masked)".into()
        });
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_set_rtmp_key_visibility(
    c: &mut TelegramClient,
    visibility: RtmpKeyVisibility,
) {
    if let Some(ref mut room) = c.group_call.room
        && let Some(ref mut rtmp) = room.rtmp
        && rtmp.visibility != visibility
    {
        rtmp.visibility = visibility;
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn on_live_comment_update(c: &mut TelegramClient, u: &types::UpdateGroupCallMessage) {
    let Some(call_ref) = extract_input_group_call(&u.call) else {
        return;
    };
    let item = decode_group_call_comment(c, &u.message);
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_ref.id
    {
        if let Some(existing) = room.comments.iter_mut().find(|m| m.id == item.id) {
            *existing = item;
        } else {
            room.comments.push(item);
            if room.comments.len() > MAX_LIVE_COMMENTS {
                let drop_count = room.comments.len() - MAX_LIVE_COMMENTS;
                room.comments.drain(..drop_count);
            }
        }
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn on_live_comments_deleted(
    c: &mut TelegramClient,
    u: &types::UpdateDeleteGroupCallMessages,
) {
    let Some(call_ref) = extract_input_group_call(&u.call) else {
        return;
    };
    if let Some(ref mut room) = c.group_call.room
        && room.call_ref.id == call_ref.id
    {
        room.comments.retain(|m| !u.messages.contains(&m.id));
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn decode_group_call_comment(
    c: &TelegramClient,
    raw: &types::GroupCallMessage,
) -> GroupCallCommentItem {
    let sender_peer = peer_to_chat_id(&raw.from_id);
    let sender_name = if c.session.user_id.map(crate::ChatId::User) == Some(sender_peer) {
        "You".to_owned()
    } else {
        resolve_chat_title(c, sender_peer)
    };
    GroupCallCommentItem {
        id: raw.id,
        sender_peer,
        sender_name,
        date: raw.date,
        text: raw.message.text.clone(),
        from_admin: raw.from_admin,
        paid_stars: raw.paid_message_stars.filter(|&stars| stars > 0),
    }
}
