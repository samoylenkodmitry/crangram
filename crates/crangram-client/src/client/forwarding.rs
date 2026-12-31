// Forwards go through Telegram so the server preserves attribution, albums, and restrictions.

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};

use super::{ChatId, PendingRpc, TelegramClient, random_i64, sync};
use crate::{
    forwarding::{
        ForwardBatch, ForwardOptions, can_hide_author, expand_album_ids, message_has_media_caption,
    },
    rich_text::{encode_entities, parse_markdown},
    updates::chat_protected,
};

#[derive(Clone, Copy, Debug)]
pub(crate) struct ForwardBatchProgress {
    pub(crate) message_count: usize,
    pub(crate) total_targets: usize,
    pub(crate) succeeded: usize,
    pub(crate) failed: usize,
}

enum TargetOutcome<'a> {
    Succeeded,
    Failed(Option<&'a str>),
}

pub(super) fn send(c: &mut TelegramClient, source: ChatId, message_id: i32, destination: ChatId) {
    send_many(c, source, vec![message_id], destination);
}

pub(super) fn send_many(
    c: &mut TelegramClient,
    source: ChatId,
    message_ids: Vec<i32>,
    destination: ChatId,
) {
    send_batch(
        c,
        ForwardBatch {
            source,
            message_ids,
            destinations: vec![destination],
            comment: String::new(),
            options: ForwardOptions::default(),
        },
    );
}

// A linked group and its channel use independent message IDs. Use the
// current discussion rows for both album expansion and permission checks.
fn source_rows<'a>(c: &'a TelegramClient, batch: &ForwardBatch) -> &'a [crate::ChatMessage] {
    if let Some(session) = &c.discussion {
        let view = &session.view;
        let root_chat = view
            .root_chat
            .unwrap_or(ChatId::Channel(view.target.channel_id));
        if root_chat == batch.source
            && view
                .root_messages
                .iter()
                .any(|m| batch.message_ids.iter().any(|id| i64::from(*id) == m.id))
        {
            return &view.root_messages;
        }
        if view.group_chat == Some(batch.source) {
            return &view.messages;
        }
    }
    c.messages
        .get(&batch.source.stable_key())
        .map_or(&[], Vec::as_slice)
}

pub(super) fn send_batch(c: &mut TelegramClient, batch: ForwardBatch) {
    if batch
        .destinations
        .iter()
        .any(|chat| super::contact_policy::reject(c, *chat))
    {
        return;
    }
    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect before forwarding".into());
        c.mark_dirty();
        return;
    }
    if chat_protected(batch.source, &c.chats) {
        c.status_banner = Some("Protected messages cannot be forwarded".into());
        c.mark_dirty();
        return;
    }
    let Some(from_peer) = c.input_peer_for(batch.source) else {
        c.status_banner = Some("Selected messages can no longer be forwarded".into());
        c.mark_dirty();
        return;
    };
    let list = source_rows(c, &batch);
    let profile = c
        .chat_info
        .as_ref()
        .filter(|i| i.chat == batch.source && !batch.source.is_secret());

    let mut ids = if batch.options.preserve_albums {
        expand_album_ids(list, batch.source, &batch.message_ids)
    } else {
        batch
            .message_ids
            .iter()
            .copied()
            .filter(|id| {
                list.iter()
                    .find(|m| m.id == i64::from(*id))
                    .is_some_and(|m| m.forward_id(batch.source) == Some(*id))
            })
            .collect()
    };
    if let Some(info) = profile {
        for &id in &batch.message_ids {
            if list.iter().all(|m| m.id != i64::from(id))
                && info
                    .shared_items
                    .iter()
                    .any(|item| item.message_id == i64::from(id) && item.forward_id == Some(id))
            {
                ids.push(id);
            }
        }
    }
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        c.status_banner = Some("Selected messages can no longer be forwarded".into());
        c.mark_dirty();
        return;
    }

    let selected_msgs: Vec<_> = ids
        .iter()
        .filter_map(|id| list.iter().find(|m| m.id == i64::from(*id)))
        .collect();
    let normalized = batch.options.normalized();
    let allow_hide_author = selected_msgs.is_empty() || can_hide_author(&selected_msgs);
    let allow_hide_captions = selected_msgs
        .iter()
        .any(|msg| message_has_media_caption(msg));
    let drop_media_captions =
        allow_hide_author && allow_hide_captions && normalized.drop_media_captions;
    let drop_author = allow_hide_author && (normalized.drop_author || drop_media_captions);

    let mut targets: Vec<(ChatId, enums::InputPeer)> = Vec::new();
    for dest in batch.destinations {
        if targets.iter().any(|(existing, _)| *existing == dest) {
            continue;
        }
        let Some(dialog) = c.dialogs.get(&dest.stable_key()) else {
            continue;
        };
        if dialog.id != dest || !dialog.accepts_forwards() {
            continue;
        }
        if let Some(to_peer) = c.input_peer_for(dest) {
            targets.push((dest, to_peer));
        }
    }
    if targets.is_empty() {
        c.status_banner = Some("Selected messages can no longer be forwarded to that chat".into());
        c.mark_dirty();
        return;
    }

    let comment_trimmed = batch.comment.trim();
    let parsed_comment = (!comment_trimmed.is_empty()).then(|| parse_markdown(comment_trimmed));
    let comment_entities = parsed_comment
        .as_ref()
        .map(|rich| encode_entities(&rich.text, &rich.entities))
        .filter(|ents| !ents.is_empty());

    c.forward_batch_seq = c.forward_batch_seq.wrapping_add(1);
    let batch_id = c.forward_batch_seq;
    let message_count = ids.len();
    c.forward_batches.insert(
        batch_id,
        ForwardBatchProgress {
            message_count,
            total_targets: targets.len(),
            succeeded: 0,
            failed: 0,
        },
    );

    for (destination, to_peer) in targets {
        if let Some(rich) = &parsed_comment {
            let comment_req = functions::messages::SendMessage {
                no_webpage: false,
                silent: false,
                background: false,
                clear_draft: false,
                noforwards: false,
                update_stickersets_order: false,
                invert_media: false,
                allow_paid_floodskip: false,
                peer: to_peer.clone(),
                reply_to: None,
                message: rich.text.clone(),
                random_id: random_i64(),
                reply_markup: None,
                entities: comment_entities.clone(),
                schedule_date: None,
                schedule_repeat_period: None,
                send_as: super::send_as::input_peer_for(c, destination),
                quick_reply_shortcut: None,
                effect: None,
                allow_paid_stars: None,
                suggested_post: None,
                rich_message: None,
            };
            c.send_rpc_tracked(&comment_req, PendingRpc::ForwardComment);
        }
        let random_id: Vec<i64> = (0..message_count).map(|_| random_i64()).collect();
        let req = functions::messages::ForwardMessages {
            silent: false,
            background: false,
            with_my_score: false,
            drop_author,
            drop_media_captions,
            noforwards: false,
            allow_paid_floodskip: false,
            from_ephemeral: false,
            from_peer: from_peer.clone(),
            id: ids.clone(),
            random_id,
            to_peer,
            top_msg_id: None,
            reply_to: None,
            schedule_date: None,
            schedule_repeat_period: None,
            send_as: super::send_as::input_peer_for(c, destination),
            quick_reply_shortcut: None,
            effect: None,
            video_timestamp: None,
            allow_paid_stars: None,
            suggested_post: None,
        };
        c.send_rpc_tracked(&req, PendingRpc::ForwardMessage { batch_id });
    }
}

pub(super) fn on_result(c: &mut TelegramClient, batch_id: u64, body: &[u8], now_ms: u64) {
    let outcome = if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
        TargetOutcome::Succeeded
    } else {
        TargetOutcome::Failed(None)
    };
    record_outcome(c, batch_id, outcome);
}

pub(super) fn on_error(c: &mut TelegramClient, batch_id: u64, error: &RpcErrorInfo) {
    record_outcome(c, batch_id, TargetOutcome::Failed(Some(&error.message)));
}

pub(super) fn on_comment_result(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    sync::handle_updates_bytes(c, body, now_ms);
}

pub(super) fn clear_batches(c: &mut TelegramClient) {
    c.forward_batches.clear();
}

fn record_outcome(c: &mut TelegramClient, batch_id: u64, outcome: TargetOutcome<'_>) {
    let Some(progress) = c.forward_batches.get_mut(&batch_id) else {
        return;
    };
    let detail = match outcome {
        TargetOutcome::Succeeded => {
            progress.succeeded += 1;
            None
        }
        TargetOutcome::Failed(msg) => {
            progress.failed += 1;
            msg
        }
    };
    let done = progress.succeeded + progress.failed >= progress.total_targets;
    let snapshot = *progress;
    if done {
        c.forward_batches.remove(&batch_id);
        c.status_banner = Some(format_batch_summary(snapshot, detail));
        c.mark_dirty();
    }
}

fn format_batch_summary(progress: ForwardBatchProgress, err_detail: Option<&str>) -> String {
    if progress.failed == 0 {
        return match (progress.message_count, progress.total_targets) {
            (1, 1) => "Message forwarded".into(),
            (n, 1) => format!("Forwarded {n} messages"),
            (1, targets) => format!("Forwarded message to {targets} chats"),
            (n, targets) => format!("Forwarded {n} messages to {targets} chats"),
        };
    }
    if progress.succeeded == 0 {
        if let Some(detail) = err_detail {
            return format!("Forward failed: {detail}");
        }
        return "Telegram did not confirm the forward".into();
    }
    format!(
        "Forwarded to {} of {} chats ({} failed)",
        progress.succeeded, progress.total_targets, progress.failed
    )
}
