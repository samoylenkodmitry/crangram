//! Manual unread reminders are independent of message read receipts.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, sync, tracked_rpc};
use crate::{ChatId, DirtySlices, updates::peer_to_chat_id};

#[derive(Clone, Copy)]
pub(crate) struct Request {
    chat: ChatId,
    unread: bool,
}

impl Request {
    pub(super) fn on_result(self, c: &mut TelegramClient, body: &[u8]) {
        if !matches!(bool::from_bytes(body), Ok(true)) {
            self.fail(c);
        } else if let Some(dialog) = c.dialogs.get(&self.chat.stable_key())
            && dialog.unread_mark != self.unread
        {
            send(c, self.chat, dialog.unread_mark);
        }
    }

    pub(super) fn fail(self, c: &mut TelegramClient) {
        if c.dialogs
            .get(&self.chat.stable_key())
            .is_some_and(|d| d.unread_mark == self.unread)
        {
            apply(c, self.chat, !self.unread);
            c.status_banner = Some("Could not update the unread mark. Try again.".into());
            c.mark_dirty();
        }
    }
}

pub(super) fn pending(c: &TelegramClient, chat: ChatId) -> bool {
    c.pending_rpcs
        .values()
        .any(|p| matches!(p, PendingRpc::DialogMark(req) if req.chat == chat))
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    let mut changed = false;
    for rpc in c.pending_rpcs.values() {
        if let PendingRpc::DialogMark(Request { chat, unread }) = rpc
            && let Some(row) = c.dialogs.get_mut(&chat.stable_key())
            && row.unread_mark == *unread
        {
            row.unread_mark = !unread;
            changed = true;
        }
    }
    if changed {
        sync::recompute_folder_unreads(c);
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

fn apply(c: &mut TelegramClient, chat: ChatId, unread: bool) {
    if let Some(dialog) = c.dialogs.get_mut(&chat.stable_key())
        && dialog.unread_mark != unread
    {
        dialog.unread_mark = unread;
        sync::recompute_folder_unreads(c);
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(super) fn mark(c: &mut TelegramClient, chat: ChatId) {
    set(c, chat, true);
}

pub(super) fn clear(c: &mut TelegramClient, chat: ChatId) {
    set(c, chat, false);
}

fn set(c: &mut TelegramClient, chat: ChatId, unread: bool) {
    if chat.is_secret()
        || c.dialogs
            .get(&chat.stable_key())
            .is_none_or(|d| d.unread_mark == unread)
    {
        return;
    }
    apply(c, chat, unread);
    // Opening the chat may clear a mark before Telegram acknowledges it.
    // Send the latest intent once the in-flight request completes.
    if !pending(c, chat) {
        send(c, chat, unread);
    }
}

fn send(c: &mut TelegramClient, chat: ChatId, unread: bool) {
    let pending = Request { chat, unread };
    let Some(peer) = c.input_peer_for(chat) else {
        pending.fail(c);
        return;
    };
    let request = functions::messages::MarkDialogUnread {
        unread,
        parent_peer: None,
        peer: enums::InputDialogPeer::InputDialogPeer(types::InputDialogPeer { peer }),
    };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &request,
        PendingRpc::DialogMark(pending),
    )
    .is_err()
    {
        pending.fail(c);
    }
}

pub(super) fn on_update(c: &mut TelegramClient, update: &types::UpdateDialogUnreadMark) {
    if update.saved_peer_id.is_none()
        && let enums::DialogPeer::DialogPeer(peer) = &update.peer
    {
        let chat = peer_to_chat_id(&peer.peer);
        if !pending(c, chat) {
            apply(c, chat, update.unread);
        }
    }
}
