//! Telegram sends an explicit web card via sendMedia. Both paths share the
//! same text delivery options and the same receipt processing.

use crangram_tl::api::functions::messages::{SendMedia, SendMessage};

use super::{PendingRpc, TelegramClient};
use crate::{
    ChatId, DeliveryState, DirtySlices, LinkPreview, PreviewLayout, TextRecovery,
    updates::message_preview,
};

pub(super) struct PendingOutgoing {
    pub(super) chat: ChatId,
    retry: Option<Box<TextRequest>>,
    preview: Option<PreviewLayout>,
}

impl PendingOutgoing {
    pub(super) fn media(chat: ChatId) -> Self {
        Self {
            chat,
            retry: None,
            preview: None,
        }
    }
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

pub(super) fn recover(c: &mut TelegramClient, chat: ChatId, random_id: i64, action: TextRecovery) {
    let key = chat.stable_key();
    if c.active_chat != Some(chat)
        || c.active_topic
            .as_ref()
            .is_some_and(|topic| !topic.contains(random_id))
        || (action == TextRecovery::Retry && c.dialogs.get(&key).is_some_and(|d| !d.can_post))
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
    let Some(request) = &pending.retry else {
        return;
    };
    let Some(rows) = c.messages.get_mut(&key) else {
        return;
    };
    let Some(index) = rows
        .iter()
        .position(|m| m.id == random_id && m.outgoing && m.delivery == DeliveryState::Unconfirmed)
    else {
        return;
    };
    if action == TextRecovery::Dismiss {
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
                dialog.last_date = last.date;
                dialog.time_label.clone_from(&last.time_label);
            } else {
                dialog.preview.clear();
                dialog.last_date = 0;
                dialog.time_label.clear();
            }
        }
        c.mark_dirty();
        return;
    }
    match request.send(&mut c.link) {
        Ok(id) => {
            c.pending_rpcs.insert(
                id,
                PendingRpc::SendText {
                    chat,
                    random_id,
                    preview: pending.preview,
                },
            );
            rows[index].delivery = DeliveryState::Pending;
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        Err(reason) => {
            c.status_banner = Some(reason);
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}

pub(super) enum TextRequest {
    Plain(SendMessage),
    Preview(SendMedia),
}

impl TextRequest {
    fn send(&self, link: &mut super::DcLink) -> Result<i64, String> {
        match self {
            Self::Plain(req) => super::request_id(link, req),
            Self::Preview(req) => super::request_id(link, req),
        }
    }

    pub(super) fn submit(self, link: &mut super::DcLink) -> Result<(i64, String), String> {
        let id = self.send(link)?;
        let body = match self {
            Self::Plain(req) => req.message,
            Self::Preview(req) => req.message,
        };
        Ok((id, body))
    }

    pub(super) fn submit_now(
        mut self,
        c: &mut TelegramClient,
        chat: ChatId,
        random_id: i64,
        preview: Option<PreviewLayout>,
    ) -> Result<String, String> {
        let id = self.send(&mut c.link)?;
        c.pending_rpcs.insert(
            id,
            PendingRpc::SendText {
                chat,
                random_id,
                preview,
            },
        );
        // The bubble and the wire request have independent lifetimes. A retry
        // must never erase a draft composed after the original submission.
        let (clear_draft, body) = match &mut self {
            Self::Plain(req) => (&mut req.clear_draft, &req.message),
            Self::Preview(req) => (&mut req.clear_draft, &req.message),
        };
        *clear_draft = false;
        let text = body.to_owned();
        c.pending_random_ids.insert(
            random_id,
            PendingOutgoing {
                chat,
                retry: Some(Box::new(self)),
                preview,
            },
        );
        Ok(text)
    }

    pub(super) fn new(mut req: SendMessage, preview: LinkPreview) -> Self {
        req.no_webpage = preview == LinkPreview::Hidden;
        req.invert_media = preview.above();
        let Some(media) = preview.into_media() else {
            return Self::Plain(req);
        };
        Self::Preview(SendMedia {
            media,
            silent: req.silent,
            background: req.background,
            clear_draft: req.clear_draft,
            noforwards: req.noforwards,
            update_stickersets_order: req.update_stickersets_order,
            invert_media: req.invert_media,
            allow_paid_floodskip: req.allow_paid_floodskip,
            peer: req.peer,
            reply_to: req.reply_to,
            message: req.message,
            random_id: req.random_id,
            reply_markup: req.reply_markup,
            entities: req.entities,
            schedule_date: req.schedule_date,
            schedule_repeat_period: req.schedule_repeat_period,
            send_as: req.send_as,
            quick_reply_shortcut: req.quick_reply_shortcut,
            effect: req.effect,
            allow_paid_stars: req.allow_paid_stars,
            suggested_post: req.suggested_post,
        })
    }
}
