//! Client orchestration for 1:1 call history (`messages.search` with
//! `InputMessagesFilterPhoneCalls`), post-call quality rating (`phone.setCallRating`),
//! and optional transport debug log upload (`phone.saveCallDebug`) (`C03`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    CallDebugConsent, CallDirectionKind, CallHistoryEntry, CallHistoryFilter, CallHistoryPage,
    CallHistoryState, ChatId, DirtySlices, MAX_CALL_FEEDBACK_COMMENT_CHARS, PendingCallFeedback,
    updates::{UserRecord, extract_discard_reason, format_time_label, peer_to_chat_id},
};

const CALL_HISTORY_PAGE_LIMIT: i32 = 30;

pub(crate) fn handle_load_call_history(
    c: &mut TelegramClient,
    filter: CallHistoryFilter,
    page: CallHistoryPage,
) {
    if page == CallHistoryPage::Older
        && (c.call_history.loading || !c.call_history.has_more || c.call_history.filter != filter)
    {
        return;
    }
    if !c.link.is_ready() {
        c.call_history.error = Some("Reconnect to load call history".into());
        c.mark_dirty_slices(DirtySlices::CALL);
        return;
    }
    let offset_id = match page {
        CallHistoryPage::Initial => 0,
        CallHistoryPage::Older => c
            .call_history
            .entries
            .last()
            .map_or(0, |entry| entry.message_id),
    };
    c.call_history_seq = c.call_history_seq.wrapping_add(1);
    let seq = c.call_history_seq;
    c.call_history.filter = filter;
    c.call_history.loading = true;
    c.call_history.error = None;
    if page == CallHistoryPage::Initial {
        c.call_history.entries.clear();
        c.call_history.has_more = false;
    }

    let req = functions::messages::Search {
        peer: enums::InputPeer::Empty(types::InputPeerEmpty),
        q: String::new(),
        from_id: None,
        saved_peer_id: None,
        saved_reaction: None,
        top_msg_id: None,
        filter: enums::MessagesFilter::InputMessagesFilterPhoneCalls(
            types::InputMessagesFilterPhoneCalls {
                missed: filter == CallHistoryFilter::Missed,
            },
        ),
        min_date: 0,
        max_date: 0,
        offset_id,
        add_offset: 0,
        limit: CALL_HISTORY_PAGE_LIMIT,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::LoadCallHistory { seq, filter, page },
    ) {
        c.call_history.loading = false;
        c.call_history.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_load_call_history_result(
    c: &mut TelegramClient,
    seq: u64,
    filter: CallHistoryFilter,
    page: CallHistoryPage,
    body: &[u8],
) {
    if seq != c.call_history_seq || c.call_history.filter != filter {
        return;
    }
    c.call_history.loading = false;
    let Ok(reply) = enums::messages::Messages::from_bytes(body) else {
        c.call_history.error = Some("Unexpected call history reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::CALL);
        return;
    };
    let (raw_messages, chats, users, maybe_more) = match reply {
        enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users, false),
        enums::messages::Messages::Slice(s) => (
            s.messages,
            s.chats,
            s.users,
            s.count > c.call_history.entries.len() as i32,
        ),
        enums::messages::Messages::ChannelMessages(cm) => {
            (cm.messages, cm.chats, cm.users, cm.count > 0)
        }
        enums::messages::Messages::NotModified(_) => {
            c.call_history.loaded = true;
            c.mark_dirty_slices(DirtySlices::CALL);
            return;
        }
    };
    sync::ingest_users_chats(c, &users, &chats);

    let now_secs = unix_time_secs() as i32;
    let raw_count = raw_messages.len();
    let mut parsed = Vec::with_capacity(raw_count);
    for msg in &raw_messages {
        if let Some(entry) = decode_call_service_message(c, msg, now_secs) {
            if filter == CallHistoryFilter::Missed && entry.direction != CallDirectionKind::Missed {
                continue;
            }
            parsed.push(entry);
        }
    }

    if page == CallHistoryPage::Initial {
        c.call_history.entries = parsed;
    } else {
        for entry in parsed {
            let duplicate = c.call_history.entries.iter().any(|existing| {
                existing.message_id == entry.message_id && existing.peer_chat == entry.peer_chat
            });
            if !duplicate {
                c.call_history.entries.push(entry);
            }
        }
    }
    c.call_history.loaded = true;
    c.call_history.has_more = maybe_more && raw_count >= CALL_HISTORY_PAGE_LIMIT as usize;
    c.call_history.error = None;
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_load_call_history_error(
    c: &mut TelegramClient,
    seq: u64,
    filter: CallHistoryFilter,
    err: &RpcErrorInfo,
) {
    if seq != c.call_history_seq || c.call_history.filter != filter {
        return;
    }
    c.call_history.loading = false;
    c.call_history.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn record_pending_feedback(c: &mut TelegramClient, feedback: PendingCallFeedback) {
    c.call_history.pending_feedback = Some(feedback);
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn handle_submit_feedback(
    c: &mut TelegramClient,
    rating: u8,
    comment: String,
    include_debug: CallDebugConsent,
) {
    let Some(pending) = c.call_history.pending_feedback.clone() else {
        return;
    };
    if pending.submitting {
        return;
    }
    if !(1..=5).contains(&rating) {
        if let Some(ref mut fb) = c.call_history.pending_feedback {
            fb.error = Some("Choose a rating from 1 to 5 stars".into());
        }
        c.mark_dirty_slices(DirtySlices::CALL);
        return;
    }
    if !c.link.is_ready() {
        if let Some(ref mut fb) = c.call_history.pending_feedback {
            fb.error = Some("Reconnect to submit call feedback".into());
        }
        c.mark_dirty_slices(DirtySlices::CALL);
        return;
    }
    let trimmed_comment: String = comment
        .trim()
        .chars()
        .take(MAX_CALL_FEEDBACK_COMMENT_CHARS)
        .collect();
    let peer = types::InputPhoneCall {
        id: pending.call_id,
        access_hash: pending.access_hash,
    };
    let req = functions::phone::SetCallRating {
        user_initiative: !pending.need_rating,
        peer,
        rating: i32::from(rating),
        comment: trimmed_comment,
    };
    let debug_payload = if include_debug == CallDebugConsent::Include {
        pending.debug_json.clone()
    } else {
        None
    };

    if let Some(ref mut fb) = c.call_history.pending_feedback {
        fb.submitting = true;
        fb.error = None;
    }
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SetCallRating {
            call_id: pending.call_id,
            access_hash: pending.access_hash,
            debug_json: debug_payload,
        },
    ) && let Some(ref mut fb) = c.call_history.pending_feedback
    {
        fb.submitting = false;
        fb.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(crate) fn on_set_call_rating_result(
    c: &mut TelegramClient,
    call_id: i64,
    access_hash: i64,
    debug_json: Option<String>,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    if let Some(data) = debug_json {
        let req = functions::phone::SaveCallDebug {
            peer: types::InputPhoneCall {
                id: call_id,
                access_hash,
            },
            debug: types::DataJson { data },
        };
        if let Err(reason) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::SaveCallDebug { call_id },
        ) {
            if let Some(ref mut fb) = c.call_history.pending_feedback
                && fb.call_id == call_id
            {
                fb.submitting = false;
                fb.error = Some(reason);
            }
            c.mark_dirty_slices(DirtySlices::CALL);
        }
        return;
    }
    finish_feedback_submission(c, call_id);
}

pub(crate) fn on_set_call_rating_error(c: &mut TelegramClient, call_id: i64, err: &RpcErrorInfo) {
    if let Some(ref mut fb) = c.call_history.pending_feedback
        && fb.call_id == call_id
    {
        fb.submitting = false;
        fb.error = Some(format_rpc_error(err));
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn on_save_call_debug_result(c: &mut TelegramClient, call_id: i64, body: &[u8]) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        if let Some(ref mut fb) = c.call_history.pending_feedback
            && fb.call_id == call_id
        {
            fb.submitting = false;
            fb.error = Some("Telegram declined saving call debug data".into());
            c.mark_dirty_slices(DirtySlices::CALL);
        }
        return;
    }
    finish_feedback_submission(c, call_id);
}

pub(crate) fn on_save_call_debug_error(c: &mut TelegramClient, call_id: i64, err: &RpcErrorInfo) {
    if let Some(ref mut fb) = c.call_history.pending_feedback
        && fb.call_id == call_id
    {
        fb.submitting = false;
        fb.error = Some(format_rpc_error(err));
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn handle_dismiss_feedback(c: &mut TelegramClient) {
    if c.call_history.pending_feedback.take().is_some() {
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut changed = false;
    if c.call_history.loading {
        c.call_history.loading = false;
        c.call_history.error = Some("Disconnected from Telegram".into());
        changed = true;
    }
    if let Some(ref mut fb) = c.call_history.pending_feedback
        && fb.submitting
    {
        fb.submitting = false;
        fb.error = Some("Disconnected from Telegram".into());
        changed = true;
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.call_history_seq = c.call_history_seq.wrapping_add(1);
    c.call_history = CallHistoryState::default();
}

fn finish_feedback_submission(c: &mut TelegramClient, call_id: i64) {
    if let Some(ref mut fb) = c.call_history.pending_feedback
        && fb.call_id == call_id
    {
        fb.submitting = false;
        fb.submitted = true;
        fb.error = None;
        c.status_banner = Some("Thank you for your call feedback".into());
        c.mark_dirty_slices(DirtySlices::CALL.union(DirtySlices::BANNER));
    }
}

fn decode_call_service_message(
    c: &TelegramClient,
    msg: &enums::Message,
    now_secs: i32,
) -> Option<CallHistoryEntry> {
    let enums::Message::Service(service) = msg else {
        return None;
    };
    let enums::MessageAction::PhoneCall(action) = &service.action else {
        return None;
    };
    let peer_chat = peer_to_chat_id(&service.peer_id);
    let reason = extract_discard_reason(action.reason.as_ref());
    let direction = if matches!(
        action.reason.as_ref(),
        Some(enums::PhoneCallDiscardReason::Missed(_) | enums::PhoneCallDiscardReason::Busy(_))
    ) && !service.out
    {
        CallDirectionKind::Missed
    } else if service.out {
        CallDirectionKind::Outgoing
    } else {
        CallDirectionKind::Incoming
    };
    let duration_secs = action.duration.and_then(|d| u32::try_from(d).ok());
    let peer_name = resolve_peer_name(c, peer_chat);
    Some(CallHistoryEntry {
        message_id: service.id,
        call_id: action.call_id,
        peer_chat,
        peer_name,
        direction,
        is_video: action.video,
        duration_secs,
        date: service.date,
        time_label: format_time_label(service.date, now_secs),
        reason,
    })
}

fn resolve_peer_name(c: &TelegramClient, chat: ChatId) -> String {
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
