//! Pinned dialog ordering, server pin-limit handling, and batch dialog operations (`D03`).

use std::collections::HashSet;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, sync::PinState, tracked_rpc};
use crate::{
    ChatId, DialogBatchAction, DialogBatchFailure, DialogBatchSummary, DirtySlices,
    MAX_ARCHIVE_BATCH_CHUNK,
};

#[derive(Clone, Debug)]
pub(crate) struct ActiveDialogBatch {
    pub(crate) id: u64,
    pub(crate) action: DialogBatchAction,
    pub(crate) total: usize,
    pub(crate) succeeded: usize,
    pub(crate) pending: usize,
    pub(crate) failed: Vec<DialogBatchFailure>,
}

impl ActiveDialogBatch {
    pub(crate) fn summary(&self) -> DialogBatchSummary {
        DialogBatchSummary {
            action: self.action,
            total: self.total,
            succeeded: self.succeeded,
            failed: self.failed.clone(),
            in_progress: self.pending > 0,
        }
    }
}

pub(crate) fn record_server_pinned_order(
    c: &mut TelegramClient,
    folder_id: i32,
    pinned_chats: Vec<ChatId>,
) {
    let mut seen = HashSet::with_capacity(pinned_chats.len());
    let deduped: Vec<ChatId> = pinned_chats
        .into_iter()
        .filter(|chat| seen.insert(*chat))
        .collect();
    c.pinned_order.insert(folder_id, deduped);
}

pub(crate) fn pin_rank(c: &TelegramClient, folder_id: i32, chat: ChatId) -> usize {
    if folder_id >= 2
        && let Some(filter) = c.dialog_filters.iter().find(|f| f.id() == folder_id)
    {
        let pinned_peers = match filter {
            crate::updates::DialogFilterRule::Filter { pinned_peers, .. }
            | crate::updates::DialogFilterRule::Chatlist { pinned_peers, .. } => pinned_peers,
        };
        return pinned_peers
            .iter()
            .position(|&peer| peer == chat)
            .unwrap_or(usize::MAX);
    }
    c.pinned_order
        .get(&folder_id)
        .and_then(|order| order.iter().position(|&id| id == chat))
        .unwrap_or(usize::MAX)
}

pub(crate) fn handle_pin_dialog(c: &mut TelegramClient, chat: ChatId, state: PinState) {
    let pinned = state == PinState::Pinned;
    let Some((folder_id, prev_pinned)) = c
        .dialogs
        .get(&chat.stable_key())
        .map(|d| (d.folder_id, d.pinned))
    else {
        return;
    };
    if prev_pinned == pinned {
        return;
    }

    if !chat.is_secret() && !c.link.is_ready() {
        c.status_banner = Some("Reconnect to update pinned chats".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }

    if pinned && !chat.is_secret() {
        let current_count = c
            .dialogs
            .values()
            .filter(|d| d.folder_id == folder_id && d.pinned && !d.id.is_secret())
            .count();
        let limit = pin_limit_for_folder(c, folder_id);
        if let Some(cap) = limit
            && current_count >= cap
        {
            c.status_banner = Some(format!(
                "Pin limit reached ({cap} pinned chats in this folder). Unpin a chat first."
            ));
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
    }

    let previous_order = c.pinned_order.get(&folder_id).cloned().unwrap_or_default();
    if let Some(dialog) = c.dialogs.get_mut(&chat.stable_key()) {
        dialog.pinned = pinned;
    }
    apply_pin_in_order(c, folder_id, chat, pinned);
    c.mark_dirty_slices(DirtySlices::DIALOGS);

    if chat.is_secret() {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        rollback_pin(c, chat, folder_id, prev_pinned, previous_order);
        c.status_banner = Some("Chat peer is unavailable for pinning".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    let req = functions::messages::ToggleDialogPin {
        pinned,
        peer: enums::InputDialogPeer::InputDialogPeer(types::InputDialogPeer { peer }),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ToggleDialogPin(Box::new(TogglePinPending {
            chat,
            folder_id,
            prev_pinned,
            previous_order: previous_order.clone(),
        })),
    ) {
        rollback_pin(c, chat, folder_id, prev_pinned, previous_order);
        c.status_banner = Some(err);
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TogglePinPending {
    pub(crate) chat: ChatId,
    pub(crate) folder_id: i32,
    pub(crate) prev_pinned: bool,
    pub(crate) previous_order: Vec<ChatId>,
}

#[derive(Clone, Debug)]
pub(crate) struct BatchArchivePending {
    pub(crate) batch_id: u64,
    pub(crate) folder_id: i32,
    pub(crate) chats: Vec<ChatId>,
    pub(crate) can_split: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct BatchClearPending {
    pub(crate) batch_id: u64,
    pub(crate) chat: ChatId,
    pub(crate) max_id: i32,
    pub(crate) max_date: Option<i32>,
    pub(crate) step: u16,
}

const MAX_CLEAR_HISTORY_CHUNKS: u16 = 64;

pub(crate) fn on_toggle_pin_result(c: &mut TelegramClient, pending: TogglePinPending, body: &[u8]) {
    if matches!(bool::from_bytes(body), Ok(true)) {
        return;
    }
    rollback_pin(
        c,
        pending.chat,
        pending.folder_id,
        pending.prev_pinned,
        pending.previous_order,
    );
    c.status_banner = Some("Telegram declined the pin update".into());
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}

pub(crate) fn on_toggle_pin_error(
    c: &mut TelegramClient,
    pending: TogglePinPending,
    error: &RpcErrorInfo,
) {
    let folder_id = pending.folder_id;
    rollback_pin(
        c,
        pending.chat,
        folder_id,
        pending.prev_pinned,
        pending.previous_order,
    );
    let banner = if error.message.contains("PINNED_DIALOGS_TOO_MUCH") {
        let count = c
            .dialogs
            .values()
            .filter(|d| d.folder_id == folder_id && d.pinned && !d.id.is_secret())
            .count();
        if folder_id == 1 {
            c.archived_pin_limit = Some(count.max(1));
        } else {
            c.main_pin_limit = Some(count.max(1));
        }
        format!(
            "Telegram pin limit reached ({} pinned chats). Unpin a chat first.",
            count.max(1)
        )
    } else {
        format_rpc_error(error)
    };
    c.status_banner = Some(banner);
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}

pub(crate) fn handle_reorder_pinned_dialogs(
    c: &mut TelegramClient,
    folder_id: i32,
    requested_order: Vec<ChatId>,
) {
    if folder_id != 0 && folder_id != 1 {
        c.status_banner = Some("Reorder pins inside All Chats or Archived Chats".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect to reorder pinned chats".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }

    let mut seen = HashSet::new();
    let mut normalized = Vec::new();
    for chat in requested_order {
        if !chat.is_secret()
            && seen.insert(chat)
            && c.dialogs
                .get(&chat.stable_key())
                .is_some_and(|d| d.pinned && d.folder_id == folder_id)
        {
            normalized.push(chat);
        }
    }
    // Append any remaining pinned cloud dialogs in this folder so none are accidentally unpinned.
    let existing = current_pinned_order(c, folder_id);
    for chat in &existing {
        if !chat.is_secret() && seen.insert(*chat) {
            normalized.push(*chat);
        }
    }
    if normalized.len() < 2 || normalized == existing {
        return;
    }

    let mut peers = Vec::with_capacity(normalized.len());
    for &chat in &normalized {
        let Some(peer) = c.input_peer_for(chat) else {
            c.status_banner = Some("Cannot reorder pinned chats while a peer is unresolved".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        };
        peers.push(enums::InputDialogPeer::InputDialogPeer(
            types::InputDialogPeer { peer },
        ));
    }

    let previous_order = existing;
    c.pinned_order.insert(folder_id, normalized);
    c.mark_dirty_slices(DirtySlices::DIALOGS);

    let req = functions::messages::ReorderPinnedDialogs {
        force: true,
        folder_id,
        order: peers,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ReorderPinnedDialogs {
            folder_id,
            previous_order: previous_order.clone(),
        },
    ) {
        c.pinned_order.insert(folder_id, previous_order);
        c.status_banner = Some(err);
        c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
    }
}

pub(crate) fn on_reorder_pinned_result(
    c: &mut TelegramClient,
    folder_id: i32,
    previous_order: Vec<ChatId>,
    body: &[u8],
) {
    if matches!(bool::from_bytes(body), Ok(true)) {
        return;
    }
    c.pinned_order.insert(folder_id, previous_order);
    c.status_banner = Some("Telegram rejected the pinned chat order".into());
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}

pub(crate) fn on_reorder_pinned_error(
    c: &mut TelegramClient,
    folder_id: i32,
    previous_order: Vec<ChatId>,
    error: &RpcErrorInfo,
) {
    c.pinned_order.insert(folder_id, previous_order);
    c.status_banner = Some(format_rpc_error(error));
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}

pub(crate) fn handle_batch_dialogs(
    c: &mut TelegramClient,
    action: DialogBatchAction,
    chats: Vec<ChatId>,
) {
    let mut seen = HashSet::with_capacity(chats.len());
    let targets: Vec<ChatId> = chats
        .into_iter()
        .filter(|chat| seen.insert(*chat))
        .collect();
    if targets.is_empty() {
        return;
    }

    c.dialog_batch_seq = c.dialog_batch_seq.wrapping_add(1).max(1);
    let batch_id = c.dialog_batch_seq;
    let mut batch = ActiveDialogBatch {
        id: batch_id,
        action,
        total: targets.len(),
        succeeded: 0,
        pending: 0,
        failed: Vec::new(),
    };

    let needs_network = targets.iter().any(|chat| !chat.is_secret());
    if needs_network && !c.link.is_ready() {
        for chat in targets {
            batch.failed.push(DialogBatchFailure {
                chat_id: chat,
                title: chat_title(c, chat),
                reason: "Reconnect to Telegram before running batch actions".into(),
            });
        }
        c.dialog_batch = Some(batch);
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }

    match action {
        DialogBatchAction::Archive | DialogBatchAction::Unarchive => {
            let folder_id = i32::from(action == DialogBatchAction::Archive);
            let mut eligible = Vec::new();
            for chat in targets {
                if chat.is_secret() {
                    batch.failed.push(DialogBatchFailure {
                        chat_id: chat,
                        title: chat_title(c, chat),
                        reason: "Secret chats cannot be archived on Telegram".into(),
                    });
                    continue;
                }
                let Some(peer) = c.input_peer_for(chat) else {
                    batch.failed.push(DialogBatchFailure {
                        chat_id: chat,
                        title: chat_title(c, chat),
                        reason: "Chat peer is unavailable".into(),
                    });
                    continue;
                };
                eligible.push((chat, peer));
            }
            for chunk in eligible.chunks(MAX_ARCHIVE_BATCH_CHUNK) {
                let folder_peers: Vec<types::InputFolderPeer> = chunk
                    .iter()
                    .map(|(_, peer)| types::InputFolderPeer {
                        peer: peer.clone(),
                        folder_id,
                    })
                    .collect();
                let chunk_chats: Vec<ChatId> = chunk.iter().map(|(chat, _)| *chat).collect();
                let req = functions::folders::EditPeerFolders { folder_peers };
                match tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &req,
                    PendingRpc::BatchArchiveChunk(Box::new(BatchArchivePending {
                        batch_id,
                        folder_id,
                        chats: chunk_chats.clone(),
                        can_split: chunk_chats.len() > 1,
                    })),
                ) {
                    Ok(_) => batch.pending += chunk_chats.len(),
                    Err(reason) => {
                        for chat in chunk_chats {
                            batch.failed.push(DialogBatchFailure {
                                chat_id: chat,
                                title: chat_title(c, chat),
                                reason: reason.clone(),
                            });
                        }
                    }
                }
            }
        }
        DialogBatchAction::Mute | DialogBatchAction::Unmute => {
            let muted = action == DialogBatchAction::Mute;
            let until = if muted { i32::MAX } else { 0 };
            for chat in targets {
                if chat.is_secret() {
                    apply_local_mute(c, chat, muted, until);
                    batch.succeeded += 1;
                    continue;
                }
                let Some(peer) = c.input_peer_for(chat) else {
                    batch.failed.push(DialogBatchFailure {
                        chat_id: chat,
                        title: chat_title(c, chat),
                        reason: "Chat peer is unavailable".into(),
                    });
                    continue;
                };
                let target =
                    enums::InputNotifyPeer::InputNotifyPeer(types::InputNotifyPeer { peer });
                let req = super::mutes::request(target, until);
                match tracked_rpc(
                    &mut c.link,
                    &mut c.pending_rpcs,
                    &req,
                    PendingRpc::BatchDialogItem {
                        batch_id,
                        chat,
                        action,
                    },
                ) {
                    Ok(_) => batch.pending += 1,
                    Err(reason) => batch.failed.push(DialogBatchFailure {
                        chat_id: chat,
                        title: chat_title(c, chat),
                        reason,
                    }),
                }
            }
        }
        DialogBatchAction::MarkRead => {
            for chat in targets {
                if chat.is_secret() {
                    apply_local_mark_read(c, chat);
                    batch.succeeded += 1;
                    continue;
                }
                dispatch_batch_mark_read(c, batch_id, chat, &mut batch);
            }
        }
        DialogBatchAction::ClearHistory => {
            for chat in targets {
                if chat.is_secret() {
                    apply_local_clear_history(c, chat, None, None);
                    batch.succeeded += 1;
                    continue;
                }
                dispatch_batch_clear_history(c, batch_id, chat, &mut batch);
            }
        }
    }

    sync::recompute_folder_unreads(c);
    c.dialog_batch = Some(batch);
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::MESSAGES));
}

pub(crate) fn on_batch_archive_result(
    c: &mut TelegramClient,
    batch_id: u64,
    folder_id: i32,
    chats: &[ChatId],
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    for &chat in chats {
        if let Some(dialog) = c.dialogs.get_mut(&chat.stable_key()) {
            dialog.folder_id = folder_id;
        }
    }
    sync::recompute_folder_unreads(c);
    if let Some(batch) = c.dialog_batch.as_mut()
        && batch.id == batch_id
    {
        batch.pending = batch.pending.saturating_sub(chats.len());
        batch.succeeded += chats.len();
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_batch_archive_error(
    c: &mut TelegramClient,
    pending: BatchArchivePending,
    error: &RpcErrorInfo,
) {
    let BatchArchivePending {
        batch_id,
        folder_id,
        chats,
        can_split,
    } = pending;
    if can_split && chats.len() > 1 && c.link.is_ready() {
        let mut newly_failed = Vec::new();
        for &chat in &chats {
            let Some(peer) = c.input_peer_for(chat) else {
                newly_failed.push(DialogBatchFailure {
                    chat_id: chat,
                    title: chat_title(c, chat),
                    reason: "Chat peer is unavailable".into(),
                });
                continue;
            };
            let req = functions::folders::EditPeerFolders {
                folder_peers: vec![types::InputFolderPeer { peer, folder_id }],
            };
            if let Err(reason) = tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &req,
                PendingRpc::BatchArchiveChunk(Box::new(BatchArchivePending {
                    batch_id,
                    folder_id,
                    chats: vec![chat],
                    can_split: false,
                })),
            ) {
                newly_failed.push(DialogBatchFailure {
                    chat_id: chat,
                    title: chat_title(c, chat),
                    reason,
                });
            }
        }
        if !newly_failed.is_empty()
            && let Some(batch) = c.dialog_batch.as_mut()
            && batch.id == batch_id
        {
            batch.pending = batch.pending.saturating_sub(newly_failed.len());
            batch.failed.extend(newly_failed);
            c.mark_dirty_slices(DirtySlices::DIALOGS);
        }
        return;
    }

    let reason = format_rpc_error(error);
    let failures: Vec<DialogBatchFailure> = chats
        .iter()
        .map(|&chat| DialogBatchFailure {
            chat_id: chat,
            title: chat_title(c, chat),
            reason: reason.clone(),
        })
        .collect();
    if let Some(batch) = c.dialog_batch.as_mut()
        && batch.id == batch_id
    {
        batch.pending = batch.pending.saturating_sub(chats.len());
        batch.failed.extend(failures);
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_batch_item_result(
    c: &mut TelegramClient,
    batch_id: u64,
    chat: ChatId,
    action: DialogBatchAction,
    body: &[u8],
) {
    let ok = match action {
        DialogBatchAction::Mute | DialogBatchAction::Unmute => {
            matches!(bool::from_bytes(body), Ok(true))
        }
        DialogBatchAction::MarkRead => {
            matches!(bool::from_bytes(body), Ok(true))
                || types::messages::AffectedMessages::from_bytes(body).is_ok()
        }
        DialogBatchAction::ClearHistory => {
            types::messages::AffectedHistory::from_bytes(body).is_ok()
                || enums::Updates::from_bytes(body).is_ok()
        }
        DialogBatchAction::Archive | DialogBatchAction::Unarchive => true,
    };

    if !ok {
        record_item_failure(c, batch_id, chat, "Telegram rejected the action".into());
        return;
    }

    match action {
        DialogBatchAction::Mute => apply_local_mute(c, chat, true, i32::MAX),
        DialogBatchAction::Unmute => apply_local_mute(c, chat, false, 0),
        DialogBatchAction::MarkRead => {
            let had_mark = c
                .dialogs
                .get(&chat.stable_key())
                .is_some_and(|d| d.unread_mark);
            apply_local_mark_read(c, chat);
            if had_mark
                && !chat.is_secret()
                && let Some(peer) = c.input_peer_for(chat)
            {
                let clear_mark = functions::messages::MarkDialogUnread {
                    unread: false,
                    parent_peer: None,
                    peer: enums::InputDialogPeer::InputDialogPeer(types::InputDialogPeer { peer }),
                };
                let _ = c.link.send_rpc(&clear_mark);
            }
        }
        DialogBatchAction::ClearHistory => apply_local_clear_history(c, chat, None, None),
        DialogBatchAction::Archive | DialogBatchAction::Unarchive => {}
    }

    sync::recompute_folder_unreads(c);
    if let Some(batch) = c.dialog_batch.as_mut()
        && batch.id == batch_id
    {
        batch.pending = batch.pending.saturating_sub(1);
        batch.succeeded += 1;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::MESSAGES));
}

pub(crate) fn on_batch_item_error(
    c: &mut TelegramClient,
    batch_id: u64,
    chat: ChatId,
    error: &RpcErrorInfo,
) {
    record_item_failure(c, batch_id, chat, format_rpc_error(error));
}

pub(crate) fn on_batch_clear_result(
    c: &mut TelegramClient,
    pending: BatchClearPending,
    body: &[u8],
    now_ms: u64,
) {
    if let Ok(hist) = types::messages::AffectedHistory::from_bytes(body) {
        match pending.chat {
            ChatId::Channel(channel_id) => sync::record_channel_pts(c, channel_id, hist.pts),
            _ => c.sync.apply_pts(hist.pts),
        }
        if hist.offset > 0 {
            if pending.step.saturating_add(1) >= MAX_CLEAR_HISTORY_CHUNKS {
                record_item_failure(
                    c,
                    pending.batch_id,
                    pending.chat,
                    "Clear history exceeded server chunk limit; retry to finish".into(),
                );
                return;
            }
            let next = BatchClearPending {
                step: pending.step.saturating_add(1),
                ..pending
            };
            if let Err(reason) = send_clear_chunk(c, next.clone()) {
                record_item_failure(c, next.batch_id, next.chat, reason);
            }
            return;
        }
        finish_batch_clear(c, pending);
        return;
    }

    if enums::Updates::from_bytes(body).is_ok() {
        sync::handle_updates_bytes(c, body, now_ms);
        finish_batch_clear(c, pending);
        return;
    }

    record_item_failure(
        c,
        pending.batch_id,
        pending.chat,
        "Telegram rejected the clear history request".into(),
    );
}

fn finish_batch_clear(c: &mut TelegramClient, pending: BatchClearPending) {
    let max_id_bound = (pending.max_id > 0).then_some(i64::from(pending.max_id));
    apply_local_clear_history(c, pending.chat, max_id_bound, pending.max_date);
    sync::recompute_folder_unreads(c);
    if let Some(batch) = c.dialog_batch.as_mut()
        && batch.id == pending.batch_id
    {
        batch.pending = batch.pending.saturating_sub(1);
        batch.succeeded += 1;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::MESSAGES));
}

pub(crate) fn handle_dismiss_summary(c: &mut TelegramClient) {
    if c.dialog_batch.take().is_some() {
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut dirty = false;
    let mut pin_rollbacks = Vec::new();
    let mut reorder_rollbacks = Vec::new();
    let mut batch_failures: Vec<(u64, ChatId)> = Vec::new();
    for pending in c.pending_rpcs.values() {
        match pending {
            PendingRpc::ToggleDialogPin(pending) => {
                pin_rollbacks.push((
                    pending.chat,
                    pending.folder_id,
                    pending.prev_pinned,
                    pending.previous_order.clone(),
                ));
            }
            PendingRpc::ReorderPinnedDialogs {
                folder_id,
                previous_order,
            } => {
                reorder_rollbacks.push((*folder_id, previous_order.clone()));
            }
            PendingRpc::BatchArchiveChunk(pending) => {
                for &chat in &pending.chats {
                    batch_failures.push((pending.batch_id, chat));
                }
            }
            PendingRpc::BatchDialogItem { batch_id, chat, .. } => {
                batch_failures.push((*batch_id, *chat));
            }
            PendingRpc::BatchClearChunk(pending) => {
                batch_failures.push((pending.batch_id, pending.chat));
            }
            _ => {}
        }
    }
    for (chat, folder_id, prev_pinned, previous_order) in pin_rollbacks {
        rollback_pin(c, chat, folder_id, prev_pinned, previous_order);
        dirty = true;
    }
    for (folder_id, previous_order) in reorder_rollbacks {
        c.pinned_order.insert(folder_id, previous_order);
        dirty = true;
    }
    for (batch_id, chat) in batch_failures {
        let title = chat_title(c, chat);
        if let Some(batch) = c.dialog_batch.as_mut()
            && batch.id == batch_id
        {
            batch.pending = batch.pending.saturating_sub(1);
            batch.failed.push(DialogBatchFailure {
                chat_id: chat,
                title,
                reason: "Disconnected from Telegram".into(),
            });
            dirty = true;
        }
    }
    if dirty {
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.pinned_order.clear();
    c.main_pin_limit = None;
    c.archived_pin_limit = None;
    c.dialog_batch = None;
}

fn dispatch_batch_mark_read(
    c: &mut TelegramClient,
    batch_id: u64,
    chat: ChatId,
    batch: &mut ActiveDialogBatch,
) {
    let key = chat.stable_key();
    let (unread_count, unread_mark) = c
        .dialogs
        .get(&key)
        .map_or((0, false), |d| (d.unread_count, d.unread_mark));
    let max_id = c
        .messages
        .get(&key)
        .and_then(|list| list.last())
        .map_or(0, |m| m.id as i32);

    if unread_count == 0 && unread_mark {
        let Some(peer) = c.input_peer_for(chat) else {
            batch.failed.push(DialogBatchFailure {
                chat_id: chat,
                title: chat_title(c, chat),
                reason: "Chat peer is unavailable".into(),
            });
            return;
        };
        let req = functions::messages::MarkDialogUnread {
            unread: false,
            parent_peer: None,
            peer: enums::InputDialogPeer::InputDialogPeer(types::InputDialogPeer { peer }),
        };
        send_batch_item(c, batch_id, chat, DialogBatchAction::MarkRead, &req, batch);
        return;
    }

    match chat {
        ChatId::Channel(cid) => {
            let Some(access_hash) = c.chats.get(&cid).map(|r| r.access_hash) else {
                batch.failed.push(DialogBatchFailure {
                    chat_id: chat,
                    title: chat_title(c, chat),
                    reason: "Channel peer is unavailable".into(),
                });
                return;
            };
            let req = functions::channels::ReadHistory {
                channel: enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id: cid,
                    access_hash,
                }),
                max_id,
            };
            send_batch_item(c, batch_id, chat, DialogBatchAction::MarkRead, &req, batch);
        }
        ChatId::User(_) | ChatId::Group(_) => {
            let Some(peer) = c.input_peer_for(chat) else {
                batch.failed.push(DialogBatchFailure {
                    chat_id: chat,
                    title: chat_title(c, chat),
                    reason: "Chat peer is unavailable".into(),
                });
                return;
            };
            let req = functions::messages::ReadHistory { peer, max_id };
            send_batch_item(c, batch_id, chat, DialogBatchAction::MarkRead, &req, batch);
        }
        ChatId::Secret(_) => {}
    }
}

fn dispatch_batch_clear_history(
    c: &mut TelegramClient,
    batch_id: u64,
    chat: ChatId,
    batch: &mut ActiveDialogBatch,
) {
    let key = chat.stable_key();
    if matches!(chat, ChatId::Channel(_))
        && c.dialogs
            .get(&key)
            .is_some_and(|d| d.is_channel && !d.can_post)
    {
        batch.failed.push(DialogBatchFailure {
            chat_id: chat,
            title: chat_title(c, chat),
            reason: "Broadcast channel history cannot be cleared".into(),
        });
        return;
    }

    let max_msg_id = c
        .messages
        .get(&key)
        .and_then(|list| list.iter().filter_map(|m| i32::try_from(m.id).ok()).max())
        .unwrap_or(0)
        .max(c.dialog_read_inbox_max_id.get(&key).copied().unwrap_or(0));
    let max_date = (max_msg_id == 0).then(|| {
        let now_secs = cranpose_services::unix_time_secs() as i32;
        c.dialogs
            .get(&key)
            .map_or(now_secs, |d| d.last_date.max(now_secs))
    });

    let pending = BatchClearPending {
        batch_id,
        chat,
        max_id: max_msg_id,
        max_date,
        step: 0,
    };
    match send_clear_chunk(c, pending) {
        Ok(()) => batch.pending += 1,
        Err(reason) => batch.failed.push(DialogBatchFailure {
            chat_id: chat,
            title: chat_title(c, chat),
            reason,
        }),
    }
}

fn send_clear_chunk(c: &mut TelegramClient, pending: BatchClearPending) -> Result<(), String> {
    match pending.chat {
        ChatId::Channel(cid) => {
            let Some(access_hash) = c.chats.get(&cid).map(|r| r.access_hash) else {
                return Err("Channel peer is unavailable".into());
            };
            let req = functions::channels::DeleteHistory {
                for_everyone: false,
                channel: enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id: cid,
                    access_hash,
                }),
                max_id: pending.max_id,
            };
            tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &req,
                PendingRpc::BatchClearChunk(Box::new(pending)),
            )
            .map(|_| ())
        }
        ChatId::User(_) | ChatId::Group(_) => {
            let Some(peer) = c.input_peer_for(pending.chat) else {
                return Err("Chat peer is unavailable".into());
            };
            let req = functions::messages::DeleteHistory {
                just_clear: true,
                revoke: false,
                peer,
                max_id: pending.max_id,
                min_date: None,
                max_date: pending.max_date,
            };
            tracked_rpc(
                &mut c.link,
                &mut c.pending_rpcs,
                &req,
                PendingRpc::BatchClearChunk(Box::new(pending)),
            )
            .map(|_| ())
        }
        ChatId::Secret(_) => Ok(()),
    }
}

fn send_batch_item<F: crangram_tl::TlFunction>(
    c: &mut TelegramClient,
    batch_id: u64,
    chat: ChatId,
    action: DialogBatchAction,
    req: &F,
    batch: &mut ActiveDialogBatch,
) {
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        req,
        PendingRpc::BatchDialogItem {
            batch_id,
            chat,
            action,
        },
    ) {
        Ok(_) => batch.pending += 1,
        Err(reason) => batch.failed.push(DialogBatchFailure {
            chat_id: chat,
            title: chat_title(c, chat),
            reason,
        }),
    }
}

fn record_item_failure(c: &mut TelegramClient, batch_id: u64, chat: ChatId, reason: String) {
    let title = chat_title(c, chat);
    if let Some(batch) = c.dialog_batch.as_mut()
        && batch.id == batch_id
    {
        batch.pending = batch.pending.saturating_sub(1);
        batch.failed.push(DialogBatchFailure {
            chat_id: chat,
            title,
            reason,
        });
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

fn apply_local_mute(c: &mut TelegramClient, chat: ChatId, muted: bool, until: i32) {
    c.mutes.set(chat, None, Some(until));
    if let Some(dialog) = c.dialogs.get_mut(&chat.stable_key()) {
        dialog.muted = muted;
    }
}

fn apply_local_mark_read(c: &mut TelegramClient, chat: ChatId) {
    let key = chat.stable_key();
    if let Some(dialog) = c.dialogs.get_mut(&key) {
        dialog.unread_count = 0;
        dialog.unread_mark = false;
    }
    if let Some(list) = c.messages.get(&key)
        && let Some(last) = list.last()
        && let Ok(max_id) = i32::try_from(last.id)
    {
        c.dialog_read_inbox_max_id.insert(key, max_id);
    }
}

fn apply_local_clear_history(
    c: &mut TelegramClient,
    chat: ChatId,
    max_id_bound: Option<i64>,
    max_date_bound: Option<i32>,
) {
    let key = chat.stable_key();
    let retained_preview: Option<(String, i32)> = match (max_id_bound, max_date_bound) {
        (Some(max_id), _) => {
            let list = c.messages.entry(key).or_default();
            list.retain(|msg| msg.id > max_id);
            list.last().map(|m| (m.text.clone(), m.date))
        }
        (None, Some(max_date)) => {
            let list = c.messages.entry(key).or_default();
            list.retain(|msg| msg.date > max_date);
            list.last().map(|m| (m.text.clone(), m.date))
        }
        (None, None) => {
            c.messages.insert(key, Vec::new());
            None
        }
    };
    if retained_preview.is_none() {
        super::pinned::clear_chat(c, key);
    }
    if let Some(dialog) = c.dialogs.get_mut(&key) {
        if let Some((preview, date)) = retained_preview {
            dialog.preview = preview;
            dialog.last_date = date;
        } else {
            dialog.preview.clear();
            dialog.unread_count = 0;
            dialog.unread_mark = false;
        }
    }
}

fn apply_pin_in_order(c: &mut TelegramClient, folder_id: i32, chat: ChatId, pinned: bool) {
    let order = c.pinned_order.entry(folder_id).or_default();
    order.retain(|&id| id != chat);
    if pinned {
        order.insert(0, chat);
    }
}

fn rollback_pin(
    c: &mut TelegramClient,
    chat: ChatId,
    folder_id: i32,
    prev_pinned: bool,
    previous_order: Vec<ChatId>,
) {
    if let Some(dialog) = c.dialogs.get_mut(&chat.stable_key()) {
        dialog.pinned = prev_pinned;
    }
    c.pinned_order.insert(folder_id, previous_order);
}

fn current_pinned_order(c: &TelegramClient, folder_id: i32) -> Vec<ChatId> {
    let mut order = Vec::new();
    if let Some(stored) = c.pinned_order.get(&folder_id) {
        for &chat in stored {
            if c.dialogs
                .get(&chat.stable_key())
                .is_some_and(|d| d.pinned && d.folder_id == folder_id)
            {
                order.push(chat);
            }
        }
    }
    let mut extras: Vec<&crate::DialogSummary> = c
        .dialogs
        .values()
        .filter(|d| d.pinned && d.folder_id == folder_id && !order.contains(&d.id))
        .collect();
    extras.sort_by_key(|a| std::cmp::Reverse(a.last_date));
    order.extend(extras.into_iter().map(|d| d.id));
    order
}

fn pin_limit_for_folder(c: &TelegramClient, folder_id: i32) -> Option<usize> {
    if folder_id == 1 {
        c.archived_pin_limit
    } else if folder_id == 0 {
        c.main_pin_limit
    } else {
        None
    }
}

fn chat_title(c: &TelegramClient, chat: ChatId) -> String {
    c.dialogs.get(&chat.stable_key()).map_or_else(
        || format!("Chat {}", chat.stable_key()),
        |d| d.title.clone(),
    )
}
