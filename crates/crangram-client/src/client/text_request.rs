//! Telegram sends an explicit web card via sendMedia. Both paths share the
//! same text delivery options and the same receipt processing.

use crangram_tl::api::functions::messages::{SendMedia, SendMessage};

use crate::LinkPreview;

pub(super) enum TextRequest {
    Plain(SendMessage),
    Preview(SendMedia),
}

impl TextRequest {
    /// Keeps the submitted body for the pending bubble or scheduled receipt.
    pub(super) fn submit(self, link: &mut super::DcLink) -> Result<(i64, String), String> {
        match self {
            Self::Plain(req) => Ok((super::request_id(link, &req)?, req.message)),
            Self::Preview(req) => Ok((super::request_id(link, &req)?, req.message)),
        }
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
