//! Telegram sends an explicit web card via sendMedia. Both paths share the
//! same text delivery options and the same receipt processing.

use crangram_tl::api::functions::messages::{SendMedia, SendMessage};

use super::{PendingRpc, TelegramClient, outgoing::PendingOutgoing};
use crate::{LinkPreview, PreviewLayout};

pub(super) enum TextRequest {
    Plain(SendMessage),
    Preview(SendMedia),
}

impl TextRequest {
    pub(super) fn send(&self, link: &mut super::DcLink) -> Result<i64, String> {
        match self {
            Self::Plain(req) => super::request_id(link, req),
            Self::Preview(req) => super::request_id(link, req),
        }
    }

    pub(super) fn random_id(&self) -> i64 {
        match self {
            Self::Plain(req) => req.random_id,
            Self::Preview(req) => req.random_id,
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
        target: super::DraftTarget,
        random_id: i64,
        preview: Option<PreviewLayout>,
        options: Option<&crate::storage::outbox::Options>,
    ) -> Result<String, String> {
        let chat = target.chat;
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
            PendingOutgoing::text(target, self, preview, options),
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
