//! Keep uncertain edits local until the author reviews the corresponding message.
use std::sync::Arc;

use super::{PendingRpc, TelegramClient, downloads};
use crate::{
    ChatId, ChatMessage, DeliveryState, DirtySlices, InterruptedEdit, LinkPreview,
    MessageAttachment, RichText,
    storage::outbox::{
        edits::{self, Edit},
        fingerprint,
    },
    updates::chat_protected,
};

fn eligible(c: &TelegramClient, chat: ChatId, row: &ChatMessage) -> bool {
    row.outgoing
        && !row.is_service
        && !row.protected
        && !chat.is_secret()
        && row.ttl_seconds == 0
        && row.ttl_remaining_secs.is_none()
        && matches!(row.delivery, DeliveryState::Sent | DeliveryState::Read)
        && matches!(
            row.attachment,
            None | Some(MessageAttachment::WebPage { .. })
        )
        && !chat_protected(chat, &c.chats)
}

fn submitting(c: &TelegramClient, chat: ChatId, id: i64) -> bool {
    c.pending_rpcs.values().any(|rpc| {
        matches!(rpc, PendingRpc::EditMessage { chat: owner, message_id, .. }
            if *owner == chat && *message_id == id)
    })
}

fn changed(row: &ChatMessage, edit: &Edit) -> bool {
    edit.original != edits::original(row)
}

pub(super) fn prepare(
    c: &TelegramClient,
    chat: ChatId,
    id: i64,
    text: String,
    parsed: &RichText,
    preview: &LinkPreview,
) -> Result<Option<Edit>, &'static str> {
    if c.interrupted_edits.contains_key(&(chat, id)) && submitting(c, chat, id) {
        return Err("An edit is already in progress.");
    }
    let row = downloads::cloud_message(c, chat, id);
    if let Some(edit) = c.interrupted_edits.get(&(chat, id))
        && (row.is_none_or(|m| !eligible(c, chat, m) || changed(m, edit))
            || c.dialogs
                .get(&chat.stable_key())
                .is_some_and(|d| !d.can_post))
    {
        return Err("The original changed. Review the message before editing again.");
    }
    // The recovery controls live on ordinary sent bubbles, outside media and comment editors.
    let Some(original) = row.filter(|m| c.active_chat == Some(chat) && eligible(c, chat, m)) else {
        return Ok(None);
    };
    Ok(Some(Edit {
        date: original.date,
        original: edits::original(original),
        submitted: fingerprint(&parsed.text, &parsed.entities),
        text: text.into(),
        preview: preview.clone(),
    }))
}

fn persist(c: &mut TelegramClient) {
    if let Err(err) = edits::save(&c.session, &c.interrupted_edits) {
        log::warn!("interrupted edit storage: {err}");
        c.status_banner = Some("Could not update the local edit copy.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn submitted(c: &mut TelegramClient, chat: ChatId, id: i64, edit: Edit) {
    c.interrupted_edits.insert((chat, id), edit);
    persist(c);
}

pub(super) fn forget(c: &mut TelegramClient, mut remove: impl FnMut(ChatId, i64, i32) -> bool) {
    let count = c.interrupted_edits.len();
    c.interrupted_edits
        .retain(|&(chat, id), edit| !remove(chat, id, edit.date));
    if count != c.interrupted_edits.len() {
        persist(c);
    }
}

pub(super) fn finish(c: &mut TelegramClient, chat: ChatId, id: i64) {
    if c.interrupted_edits.remove(&(chat, id)).is_some() {
        persist(c);
    }
}

pub(super) fn discard(c: &mut TelegramClient, chat: ChatId, id: i64) {
    if c.active_chat == Some(chat) && !submitting(c, chat, id) {
        finish(c, chat, id);
    }
}

pub(super) fn reconcile(c: &mut TelegramClient, chat: ChatId, row: &ChatMessage) {
    let Some(edit) = c.interrupted_edits.get(&(chat, row.id)) else {
        return;
    };
    let card_matches = match &edit.preview {
        LinkPreview::Automatic => true,
        LinkPreview::Hidden => row.attachment.is_none(),
        LinkPreview::Selected { url, layout } => {
            matches!(&row.attachment,
                Some(MessageAttachment::WebPage { url: actual, layout: style, .. })
                if url == actual && layout == style)
        }
    };
    if !eligible(c, chat, row)
        || (card_matches && fingerprint(&row.text, &row.entities) == edit.submitted)
    {
        finish(c, chat, row.id);
    }
}

pub(super) fn visible(c: &TelegramClient, rows: &[ChatMessage]) -> Arc<[InterruptedEdit]> {
    let Some(chat) = c.active_chat.filter(|_| !c.interrupted_edits.is_empty()) else {
        return Arc::default();
    };
    rows.iter()
        .filter_map(|row| {
            let edit = c.interrupted_edits.get(&(chat, row.id))?;
            if submitting(c, chat, row.id) || !eligible(c, chat, row) {
                return None;
            }
            Some(InterruptedEdit {
                message_id: row.id,
                text: Arc::clone(&edit.text),
                preview: edit.preview.clone(),
                original_changed: changed(row, edit),
            })
        })
        .collect()
}
