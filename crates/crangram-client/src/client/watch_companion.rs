// Watch companion bridge inside TelegramClient: builds compact chat/unread sync
// snapshots and handles incoming watch quick replies, mark-read actions, and sync requests.

use cranpose_services::unix_time_ms;

use super::{TelegramClient, messaging};
use crate::{
    DirtySlices, MAX_WATCH_CHATS, SharedBytes, WatchChatSummary, WatchCommand, WatchCompanionState,
    WatchLinkAvailability, WatchPeerSummary, WatchPushRequest, WatchSyncMode, WatchSyncPayload,
    decode_watch_command, encode_watch_sync, sanitize_quick_replies,
};

#[derive(Default)]
pub(crate) struct WatchCompanionRuntime {
    pub(crate) state: WatchCompanionState,
    next_push_seq: u64,
}

pub(crate) fn handle_update_peers(
    c: &mut TelegramClient,
    availability: WatchLinkAvailability,
    peers: Vec<WatchPeerSummary>,
) {
    c.watch_companion.state.availability = availability;
    c.watch_companion.state.peers = peers;
    c.watch_companion.state.error = None;
    refresh_snapshot_preview(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_set_sync_mode(c: &mut TelegramClient, mode: WatchSyncMode) {
    c.watch_companion.state.sync_mode = mode;
    c.watch_companion.state.status_message = Some(match mode {
        WatchSyncMode::Enabled => "Automatic watch sync enabled.".to_owned(),
        WatchSyncMode::Disabled => "Automatic watch sync paused.".to_owned(),
    });
    c.watch_companion.state.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_set_quick_replies(c: &mut TelegramClient, replies: Vec<String>) {
    c.watch_companion.state.quick_replies = sanitize_quick_replies(replies);
    c.watch_companion.state.status_message = Some("Saved watch quick replies.".to_owned());
    c.watch_companion.state.error = None;
    refresh_snapshot_preview(c);
    if c.watch_companion.state.sync_mode == WatchSyncMode::Enabled {
        queue_push(c, None);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_request_sync(c: &mut TelegramClient, target_peer: Option<String>) {
    refresh_snapshot_preview(c);
    queue_push(c, target_peer);
    c.watch_companion.state.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_sync_completed(
    c: &mut TelegramClient,
    seq: u64,
    delivered_peers: usize,
    error: Option<String>,
) {
    if c.watch_companion
        .state
        .pending_push
        .as_ref()
        .is_some_and(|pending| pending.seq == seq)
    {
        c.watch_companion.state.pending_push = None;
    }
    if let Some(err) = error {
        c.watch_companion.state.error = Some(err);
    } else {
        c.watch_companion.state.last_sync_secs =
            Some(i64::try_from(unix_time_ms() / 1_000).unwrap_or(i64::MAX));
        c.watch_companion.state.error = None;
        c.watch_companion.state.status_message = Some(if delivered_peers == 0 {
            "No paired watch with CranGram installed.".to_owned()
        } else if delivered_peers == 1 {
            "Synced chats to 1 paired watch.".to_owned()
        } else {
            format!("Synced chats to {delivered_peers} paired watches.")
        });
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_incoming(c: &mut TelegramClient, peer: String, path: String, data: Vec<u8>) {
    if !c.app_lock.admits_content() {
        c.watch_companion.state.last_received_action =
            Some("Ignored watch action while app is locked.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    match decode_watch_command(&path, &data) {
        Ok(WatchCommand::Reply { chat, text }) => {
            let parsed = crate::parse_markdown(&text);
            let result = messaging::handle_send_text(
                c,
                chat,
                parsed,
                messaging::TextReply::Direct {
                    topic_id: None,
                    parent: None,
                },
                crate::SendDeliveryMode::Normal,
                crate::LinkPreview::Automatic,
            );
            if result != super::DispatchFeedback::Handled {
                c.watch_companion.state.error =
                    Some("CranGram could not send the watch reply.".into());
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
                return;
            }
            c.watch_companion.state.last_received_action = Some(format!(
                "Sent watch reply to chat {} ({peer})",
                chat.stable_key()
            ));
            c.watch_companion.state.error = None;
            refresh_snapshot_preview(c);
            queue_push(c, Some(peer));
        }
        Ok(WatchCommand::MarkRead { chat, max_id }) => {
            let max_opt = (max_id > 0).then_some(max_id);
            if !messaging::mark_dialog_read(c, chat, max_opt, messaging::ReadSource::External) {
                c.watch_companion.state.error =
                    Some("CranGram could not mark the chat as read.".into());
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
                return;
            }
            c.watch_companion.state.last_received_action = Some(format!(
                "Marked chat {} read from watch ({peer})",
                chat.stable_key()
            ));
            c.watch_companion.state.error = None;
            refresh_snapshot_preview(c);
            queue_push(c, Some(peer));
        }
        Ok(WatchCommand::RequestSync) => {
            c.watch_companion.state.last_received_action =
                Some(format!("Watch {peer} requested sync"));
            c.watch_companion.state.error = None;
            refresh_snapshot_preview(c);
            queue_push(c, Some(peer));
        }
        Err(reason) => {
            c.watch_companion.state.error = Some(format!("Invalid watch message: {reason}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn refresh_snapshot_preview(c: &mut TelegramClient) {
    c.watch_companion.state.latest_snapshot = build_sync_payload(c);
}

fn queue_push(c: &mut TelegramClient, target_peer: Option<String>) {
    let payload = &c.watch_companion.state.latest_snapshot;
    let encoded = encode_watch_sync(payload);
    c.watch_companion.next_push_seq = c.watch_companion.next_push_seq.saturating_add(1);
    c.watch_companion.state.pending_push = Some(WatchPushRequest {
        seq: c.watch_companion.next_push_seq,
        target_peer,
        payload_bytes: SharedBytes::from(encoded),
        chat_count: payload.chats.len(),
    });
}

fn build_sync_payload(c: &TelegramClient) -> WatchSyncPayload {
    let mut visible: Vec<_> = c.dialogs.values().filter(|d| d.folder_id != 1).collect();
    visible.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.last_date.cmp(&a.last_date))
            .then_with(|| b.id.stable_key().cmp(&a.id.stable_key()))
    });
    let total_unread: u32 = visible
        .iter()
        .filter(|d| !d.muted)
        .map(|d| d.unread_count)
        .fold(0u32, u32::saturating_add);
    let chats = visible
        .into_iter()
        .take(MAX_WATCH_CHATS)
        .map(|d| {
            let last_message_id = c
                .messages
                .get(&d.id.stable_key())
                .and_then(|msgs| msgs.last())
                .map_or(0, |msg| msg.id);
            WatchChatSummary {
                chat: d.id,
                title: d.title.clone(),
                preview: d.preview.clone(),
                unread_count: d.unread_count,
                last_message_id,
                muted: d.muted,
                timestamp_label: d.time_label.clone(),
            }
        })
        .collect();
    WatchSyncPayload {
        total_unread,
        synced_at_secs: i64::try_from(unix_time_ms() / 1_000).unwrap_or(i64::MAX),
        chats,
        quick_replies: c.watch_companion.state.quick_replies.clone(),
    }
}
