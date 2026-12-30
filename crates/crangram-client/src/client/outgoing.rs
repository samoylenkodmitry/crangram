//! Keep the final cloud request until Telegram assigns the server message ID.
//! Incomplete upload parts belong to MediaQueue and resume separately.

use crangram_tl::api::functions::messages::SendMedia;

use super::{PendingRpc, TelegramClient, text_request::TextRequest};
use crate::{
    ChatId, DeliveryState, DirtySlices, MessageRecovery, PreviewLayout, storage,
    updates::message_preview,
};

enum Submission {
    Text(
        TextRequest,
        Option<PreviewLayout>,
        Option<crate::SelectedQuote>,
    ),
    Upload(SendMedia),
}

pub(super) struct PendingOutgoing {
    pub(super) chat: ChatId,
    retry: Option<Box<Submission>>,
}

impl PendingOutgoing {
    pub(super) fn uploading(chat: ChatId) -> Self {
        Self { chat, retry: None }
    }

    pub(super) fn text(
        chat: ChatId,
        request: TextRequest,
        preview: Option<PreviewLayout>,
        external: Option<crate::SelectedQuote>,
    ) -> Self {
        Self {
            chat,
            retry: Some(Box::new(Submission::Text(request, preview, external))),
        }
    }
}

pub(super) fn submit_upload(c: &mut TelegramClient, chat: ChatId, mut request: SendMedia) {
    let random_id = request.random_id;
    let Some(pending) = c
        .pending_random_ids
        .get_mut(&random_id)
        .filter(|p| p.chat == chat && p.retry.is_none())
    else {
        // The chat was cleared or left while the parts were in transit.
        return;
    };
    let result = super::request_id(&mut c.link, &request);
    request.clear_draft = false;
    pending.retry = Some(Box::new(Submission::Upload(request)));
    match result {
        Ok(id) => {
            c.pending_rpcs
                .insert(id, PendingRpc::SendMedia { chat, random_id });
        }
        Err(reason) => {
            mark_unconfirmed(&mut c.messages, chat, random_id);
            c.status_banner = Some(reason);
            c.mark_dirty();
        }
    }
}

pub(super) fn confirm(c: &mut TelegramClient, random_id: i64, real_id: i64) -> Option<ChatId> {
    let pending = c.pending_random_ids.remove(&random_id)?;
    if matches!(pending.retry.as_deref(), Some(Submission::Upload(_))) {
        storage::confirm_upload(&mut c.cached_media_keys, pending.chat, random_id, real_id);
    }
    Some(pending.chat)
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    for (&id, pending) in &c.pending_random_ids {
        if pending.retry.is_some() {
            mark_unconfirmed(&mut c.messages, pending.chat, id);
        }
    }
}

pub(super) fn missing_receipt(c: &mut TelegramClient, id: i64) {
    if let Some(pending) = c.pending_random_ids.get(&id)
        && pending.retry.is_some()
    {
        mark_unconfirmed(&mut c.messages, pending.chat, id);
    } else {
        c.pending_random_ids.remove(&id);
    }
}

fn mark_unconfirmed(
    messages: &mut std::collections::HashMap<i64, Vec<crate::ChatMessage>>,
    chat: ChatId,
    id: i64,
) {
    if let Some(row) = messages.get_mut(&chat.stable_key()).and_then(|rows| {
        rows.iter_mut()
            .find(|m| m.id == id && m.outgoing && m.delivery == DeliveryState::Pending)
    }) {
        row.delivery = DeliveryState::Unconfirmed;
    }
}

pub(super) fn recover(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    action: MessageRecovery,
) {
    let key = chat.stable_key();
    if c.active_chat != Some(chat)
        || c.active_topic
            .as_ref()
            .is_some_and(|topic| !topic.contains(random_id))
        || (action == MessageRecovery::Retry && c.dialogs.get(&key).is_some_and(|d| !d.can_post))
    {
        return;
    }
    let Some(pending) = c
        .pending_random_ids
        .get(&random_id)
        .filter(|p| p.chat == chat)
    else {
        return;
    };
    let Some(request) = pending.retry.as_deref() else {
        return;
    };
    if action == MessageRecovery::Retry
        && let Submission::Text(_, _, Some(selection)) = request
        && let Err(reason) = super::quoted_reply::validate(c, chat, selection)
    {
        c.status_banner = Some(reason.into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let Some(rows) = c.messages.get_mut(&key) else {
        return;
    };
    let Some(index) = rows
        .iter()
        .position(|m| m.id == random_id && m.outgoing && m.delivery == DeliveryState::Unconfirmed)
    else {
        return;
    };
    if action == MessageRecovery::Dismiss {
        if matches!(request, Submission::Upload(_)) {
            storage::discard_upload(&mut c.cached_media_keys, chat, random_id);
        }
        let removed = rows.remove(index);
        c.pending_random_ids.remove(&random_id);
        if let Some(topic) = &mut c.active_topic {
            topic.dismiss(random_id);
        }
        if let Some(dialog) = c.dialogs.get_mut(&key)
            && dialog.last_date == removed.date
            && dialog.preview == message_preview(&removed)
        {
            if let Some(last) = rows.last() {
                dialog.preview = message_preview(last);
                dialog.preview_thumb_bytes = crate::updates::message_preview_thumb(last);
                dialog.last_date = last.date;
                dialog.time_label.clone_from(&last.time_label);
            } else {
                dialog.preview.clear();
                dialog.preview_thumb_bytes = None;
                dialog.last_date = 0;
                dialog.time_label.clear();
            }
        }
        c.mark_dirty();
        return;
    }
    let (result, rpc) = match request {
        Submission::Text(req, preview, _) => (
            req.send(&mut c.link),
            PendingRpc::SendText {
                chat,
                random_id,
                preview: *preview,
            },
        ),
        Submission::Upload(req) => (
            super::request_id(&mut c.link, req),
            PendingRpc::SendMedia { chat, random_id },
        ),
    };
    match result {
        Ok(id) => {
            c.pending_rpcs.insert(id, rpc);
            rows[index].delivery = DeliveryState::Pending;
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        Err(reason) => {
            c.status_banner = Some(reason);
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}
