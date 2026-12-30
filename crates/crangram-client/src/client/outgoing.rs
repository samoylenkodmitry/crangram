//! Keep the final cloud request until Telegram assigns the server message ID.
//! Incomplete upload parts belong to MediaQueue and resume separately.

mod restore;
use crangram_tl::api::functions::messages::SendMedia;
use restore::restored_request;
pub(super) use restore::{discard, forget, load as restore};

use super::{DraftTarget, PendingRpc, TelegramClient, text_request::TextRequest};
use crate::{
    ChatId, DeliveryState, DirtySlices, MessageRecovery, PreviewLayout, SendDeliveryMode, storage,
    updates::message_preview,
};

enum Submission {
    Text(
        TextRequest,
        Option<PreviewLayout>,
        Option<crate::SelectedQuote>,
    ),
    Restored(storage::outbox::Options),
    Upload(SendMedia),
}

enum OutgoingState {
    Uploading { delivery: SendDeliveryMode },
    Submitted(Box<Submission>),
}

pub(super) struct PendingOutgoing {
    pub(super) chat: ChatId,
    pub(super) topic_id: Option<i32>,
    state: OutgoingState,
}

impl PendingOutgoing {
    pub(super) fn uploading(target: DraftTarget, delivery: SendDeliveryMode) -> Self {
        Self {
            chat: target.chat,
            topic_id: target.topic_id,
            state: OutgoingState::Uploading { delivery },
        }
    }

    pub(super) fn is_scheduled_upload(&self) -> bool {
        matches!(self.state, OutgoingState::Uploading { delivery, .. } if delivery.schedule_date().is_some())
    }

    fn retry(&self) -> Option<&Submission> {
        match &self.state {
            OutgoingState::Uploading { .. } => None,
            OutgoingState::Submitted(request) => Some(request),
        }
    }

    pub(super) fn text(
        target: DraftTarget,
        request: TextRequest,
        preview: Option<PreviewLayout>,
        external: Option<crate::SelectedQuote>,
    ) -> Self {
        Self {
            chat: target.chat,
            topic_id: target.topic_id,
            state: OutgoingState::Submitted(Box::new(Submission::Text(request, preview, external))),
        }
    }
}

pub(super) fn submit_upload(c: &mut TelegramClient, chat: ChatId, mut request: SendMedia) {
    let random_id = request.random_id;
    // The catalog or entitlement may have changed during a multipart upload.
    if let Err(reason) = super::effects_dice_emoji::validate_media_effect(c, chat, request.effect) {
        super::transfers::mark_upload_failed(c, chat, random_id);
        c.status_banner = Some(reason.to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let Some(pending) = c
        .pending_random_ids
        .get_mut(&random_id)
        .filter(|p| p.chat == chat)
    else {
        // The chat was cleared or left while the parts were in transit.
        return;
    };
    let topic_id = pending.topic_id;
    let OutgoingState::Uploading { delivery } = pending.state else {
        return;
    };
    request.clear_draft = false;
    request.silent = delivery == SendDeliveryMode::Silent;
    if delivery.schedule_date().is_some() {
        c.pending_random_ids.remove(&random_id);
        super::scheduled::send_attachment(c, DraftTarget { chat, topic_id }, request, delivery);
        return;
    }
    let result = super::request_id(&mut c.link, &request);
    pending.state = OutgoingState::Submitted(Box::new(Submission::Upload(request)));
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
    let pending = discard(c, random_id)?;
    if let Some(Submission::Upload(request)) = pending.retry() {
        storage::confirm_upload(&mut c.cached_media_keys, pending.chat, random_id, real_id);
        if let Some(id) = request.effect {
            super::effects_dice_emoji::record_message_effect(c, pending.chat, real_id, id);
        }
    }
    Some(pending.chat)
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    for (&id, pending) in &c.pending_random_ids {
        if pending.retry().is_some() {
            mark_unconfirmed(&mut c.messages, pending.chat, id);
        }
    }
}

pub(super) fn missing_receipt(c: &mut TelegramClient, id: i64) {
    if let Some(pending) = c.pending_random_ids.get(&id)
        && pending.retry().is_some()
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
    let Some(request) = pending.retry() else {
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
    let Some(rows) = c.messages.get(&key) else {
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
        discard(c, random_id);
        let Some(rows) = c.messages.get_mut(&key) else {
            return;
        };
        let removed = rows.remove(index);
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
        Submission::Restored(options) => {
            let target = DraftTarget {
                chat,
                topic_id: pending.topic_id,
            };
            let result = restored_request(c, target, &rows[index], options)
                .and_then(|req| req.send(&mut c.link));
            (
                result,
                PendingRpc::SendText {
                    chat,
                    random_id,
                    preview: options.preview.layout(),
                },
            )
        }
        Submission::Upload(req) => (
            super::request_id(&mut c.link, req),
            PendingRpc::SendMedia { chat, random_id },
        ),
    };
    match result {
        Ok(id) => {
            c.pending_rpcs.insert(id, rpc);
            if let Some(rows) = c.messages.get_mut(&key) {
                rows[index].delivery = DeliveryState::Pending;
            }
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        Err(reason) => {
            c.status_banner = Some(reason);
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}
