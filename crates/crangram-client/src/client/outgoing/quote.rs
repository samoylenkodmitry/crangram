//! Verify the selection against current chat history before displaying or resending it.

use std::sync::Arc;

use super::{PendingOutgoing, Submission, TelegramClient};
use crate::{
    ChatId, ChatMessage, DeliveryState, QuoteSource, ReplyExcerpt, SelectedQuote,
    client::{DraftTarget, downloads, quoted_reply},
    storage::outbox::{ExternalPost, QuoteAnchor},
    updates::chat_protected,
};

pub(super) fn validate_media(
    c: &TelegramClient,
    chat: ChatId,
    request: &super::SendMedia,
) -> Result<(), &'static str> {
    crate::client::effects_dice_emoji::validate_media_effect(c, chat, request.effect)?;
    quoted_reply::validate_header(c, chat, request.reply_to.as_ref())
}

fn unavailable(c: &TelegramClient, post: ExternalPost) -> ReplyExcerpt {
    // A tap can fetch the original after a restart. Do not store the author's
    // name or the quoted text in the outbox.
    ReplyExcerpt {
        text: "Open original".into(),
        source: Some(Arc::new(QuoteSource {
            chat: post.chat,
            message_id: Some(post.id),
            author: c
                .dialogs
                .get(&post.chat.stable_key())
                .filter(|d| !d.title.is_empty())
                .map_or_else(|| "Original chat".into(), |d| d.title.clone()),
        })),
        todo_item_id: None,
    }
}

pub(super) fn restored_link(
    c: &TelegramClient,
    anchor: Option<QuoteAnchor>,
) -> Option<ReplyExcerpt> {
    anchor?.external.map(|post| unavailable(c, post))
}

impl Submission {
    fn anchor(&self) -> Option<QuoteAnchor> {
        match self {
            Self::Text(_, _, anchor) => *anchor,
            Self::Restored(options) => options.quote,
            _ => None,
        }
    }

    pub(super) fn validate_quote(
        &self,
        c: &TelegramClient,
        target: DraftTarget,
        row: &ChatMessage,
    ) -> Result<Option<quoted_reply::VerifiedQuote>, &'static str> {
        let Some(anchor) = self.anchor() else {
            return Ok(None);
        };
        let (source, id) = match anchor.external {
            Some(post) => (post.chat, i64::from(post.id)),
            None => (
                target.chat,
                row.reply_to_id.ok_or("Missing original for this quote.")?,
            ),
        };
        let original = downloads::cloud_message(c, source, id)
            .ok_or("Open the original message to verify this quote before retrying.")?;
        if original.external_quote_id(source).is_none() || chat_protected(source, &c.chats) {
            return Err("The original message is unavailable for this quote.");
        }
        let quote = anchor
            .resolve(original)
            .ok_or("The original quote changed. Select the text again.")?;
        let verified = if let Some(post) = anchor.external {
            let selection = SelectedQuote {
                source,
                message_id: post.id,
                excerpt: quote,
            };
            quoted_reply::prepare(c, target, selection)?
        } else {
            quoted_reply::VerifiedQuote::local(target.reply_header(row.reply_to_id), quote)
        };
        Ok(Some(verified))
    }
}

// The original often arrives in a history page after the outbox has loaded.
pub(in crate::client) fn refresh_quotes(
    c: &TelegramClient,
    chat: ChatId,
    rows: &mut [ChatMessage],
) {
    for row in rows
        .iter_mut()
        .filter(|row| row.outgoing && row.delivery == DeliveryState::Unconfirmed)
    {
        let Some(request) = c
            .pending_random_ids
            .get(&row.id)
            .filter(|pending| pending.chat == chat)
            .and_then(PendingOutgoing::retry)
        else {
            continue;
        };
        match request.validate_quote(c, DraftTarget::active(c, chat), row) {
            Ok(Some(quote)) => row.reply_preview = Some(quote.excerpt),
            Err(_) => {
                row.reply_preview =
                    restored_link(c, request.anchor()).or_else(|| Some("Quote unavailable".into()));
            }
            Ok(None) => {}
        }
    }
}
