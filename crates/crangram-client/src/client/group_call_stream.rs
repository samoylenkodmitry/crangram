//! Live stream comment overlay, moderation (`L884`), and external RTMP credentials (`L885`).

pub(super) mod moderation;
pub(super) mod policy;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    PendingRpc, TelegramClient,
    group_calls::{extract_input_group_call, input_group_call, resolve_chat_title, set_error},
    random_i64, sync, tracked_rpc,
};
use crate::{
    DirtySlices, GroupCallCommentItem, GroupCallCommentModeration, GroupCallRef,
    GroupCallRtmpConfig, RtmpKeyVisibility, RtmpUrlAction, updates::peer_to_chat_id,
};

pub(super) const MAX_LIVE_COMMENTS: usize = 120;

#[derive(Clone, Debug)]
pub(crate) enum CommentChange {
    Sent(i64),
    Removed(Vec<i32>),
}

fn accepts_comments(c: &TelegramClient, call: GroupCallRef) -> bool {
    !c.group_call.busy
        && c.group_call.room.as_ref().is_some_and(|room| {
            room.call_ref == call
                && room.kind != crate::GroupCallKind::Conference
                && room.messages_enabled
        })
}

pub(super) fn free_comment(
    call: GroupCallRef,
    text: &str,
) -> functions::phone::SendGroupCallMessage {
    functions::phone::SendGroupCallMessage {
        call: input_group_call(call),
        random_id: random_i64(),
        message: types::TextWithEntities {
            text: text.to_owned(),
            entities: Vec::new(),
        },
        // Neither the stream nor story composer authorizes paid highlights.
        allow_paid_stars: None,
        send_as: None,
    }
}

pub(crate) fn handle_send_comment(c: &mut TelegramClient, call: GroupCallRef, text: String) {
    if !accepts_comments(c, call) {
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
    if let Some((_, limit)) = c.group_call.comment_policy.overflow(trimmed) {
        set_error(c, &format!("Shorten this comment to {limit} characters."));
        return;
    }
    let req = free_comment(call, trimmed);
    c.group_call.busy = true;
    c.group_call.error = None;
    c.group_call.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::RoomComment {
            call,
            change: CommentChange::Sent(req.random_id),
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_delete_comments(
    c: &mut TelegramClient,
    call: GroupCallRef,
    message_ids: Vec<i32>,
    moderation: GroupCallCommentModeration,
) {
    if message_ids.is_empty() || !accepts_comments(c, call) {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to moderate live stream comments");
        return;
    }
    let Some(room) = &c.group_call.room else {
        return;
    };
    let viewer = c.session.user_id.map(crate::ChatId::User);
    let permitted = message_ids.iter().all(|id| {
        room.comments
            .iter()
            .find(|item| item.id == *id)
            .is_some_and(|item| {
                (room.can_manage || item.is_by(viewer))
                    && (!moderation.report_spam() || (room.can_manage && !item.is_by(viewer)))
            })
    });
    if !permitted {
        set_error(
            c,
            "You can no longer remove this selection of live comments",
        );
        return;
    }
    let req = functions::phone::DeleteGroupCallMessages {
        report_spam: moderation.report_spam(),
        call: input_group_call(call),
        messages: message_ids.clone(),
    };
    c.group_call.busy = true;
    c.group_call.error = None;
    c.group_call.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::RoomComment {
            call,
            change: CommentChange::Removed(message_ids),
        },
    ) {
        c.group_call.busy = false;
        c.group_call.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_comment_result(
    c: &mut TelegramClient,
    call: GroupCallRef,
    change: CommentChange,
    body: &[u8],
    now_ms: u64,
) {
    let updates = enums::Updates::from_bytes(body);
    let confirmed = updates.is_ok();
    if let Ok(batch) = updates {
        sync::process_updates(c, batch, now_ms);
    }
    let Some(room) = c
        .group_call
        .room
        .as_mut()
        .filter(|room| room.call_ref == call)
    else {
        return;
    };
    c.group_call.busy = false;
    if !confirmed {
        set_error(c, "Telegram did not confirm this comment change");
        return;
    }
    match change {
        CommentChange::Sent(random_id) => {
            c.group_call.comment_sent = Some((call, random_id));
            c.group_call.status_message = Some("Comment sent".into());
        }
        CommentChange::Removed(ids) => {
            room.comments.retain(|msg| !ids.contains(&msg.id));
            c.group_call.status_message = Some("Comment removed".into());
        }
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

fn comment_list(
    c: &mut TelegramClient,
    call: GroupCallRef,
) -> Option<(&mut Vec<GroupCallCommentItem>, DirtySlices)> {
    if let Some(live) = c.stories.state.live_story.as_mut()
        && live.target.is_some_and(|t| t.call.id == call.id)
    {
        if !matches!(
            live.phase,
            crate::LiveStoryPhase::Live | crate::LiveStoryPhase::Ending
        ) {
            return None;
        }
        return Some((&mut live.comments, DirtySlices::STORIES));
    }
    let room = c
        .group_call
        .room
        .as_mut()
        .filter(|room| room.call_ref.id == call.id)?;
    Some((&mut room.comments, DirtySlices::CALL))
}

pub(crate) fn on_live_comment_update(c: &mut TelegramClient, u: &types::UpdateGroupCallMessage) {
    let Some(call_ref) = extract_input_group_call(&u.call) else {
        return;
    };
    if policy::expired(
        c.group_call.comment_policy,
        u.message.date,
        cranpose_services::unix_time_ms(),
    ) {
        return;
    }
    let item = decode_group_call_comment(c, &u.message);
    let Some((list, dirty)) = comment_list(c, call_ref) else {
        return;
    };
    if let Some(existing) = list.iter_mut().find(|m| m.id == item.id) {
        *existing = item;
    } else {
        list.push(item);
        if list.len() > MAX_LIVE_COMMENTS {
            let drop_count = list.len() - MAX_LIVE_COMMENTS;
            list.drain(..drop_count);
        }
    }
    c.mark_dirty_slices(dirty);
}

pub(crate) fn on_live_comments_deleted(
    c: &mut TelegramClient,
    u: &types::UpdateDeleteGroupCallMessages,
) {
    let Some(call_ref) = extract_input_group_call(&u.call) else {
        return;
    };
    let Some((list, dirty)) = comment_list(c, call_ref) else {
        return;
    };
    list.retain(|m| !u.messages.contains(&m.id));
    c.mark_dirty_slices(dirty);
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
