//! Verify the selection against current chat history before displaying or resending it.

use super::{PendingOutgoing, Submission, TelegramClient};
use crate::{
    ChatId, ChatMessage, DeliveryState, MessageQuote, SelectedQuote,
    client::{downloads, quoted_reply},
    storage::outbox::QuoteAnchor,
    updates::chat_protected,
};

pub(in crate::client) enum QuoteCheck {
    Local(QuoteAnchor),
    External(SelectedQuote),
}

impl Submission {
    pub(super) fn validate_quote(
        &self,
        c: &TelegramClient,
        chat: ChatId,
        row: &ChatMessage,
    ) -> Result<Option<MessageQuote>, &'static str> {
        let anchor = match self {
            Self::Text(_, _, Some(QuoteCheck::External(selection))) => {
                quoted_reply::validate(c, chat, selection)?;
                return Ok(None);
            }
            Self::Text(_, _, Some(QuoteCheck::Local(anchor))) => Some(anchor),
            Self::Restored(options) => options.quote.as_ref(),
            _ => None,
        };
        let Some(anchor) = anchor else {
            return Ok(None);
        };
        let original = row
            .reply_to_id
            .and_then(|id| downloads::cloud_message(c, chat, id))
            .ok_or("Open the original message to verify this quote before retrying.")?;
        if original.external_quote_id(chat).is_none() || chat_protected(chat, &c.chats) {
            return Err("The original message is unavailable for this quote.");
        }
        anchor
            .resolve(original)
            .map(Some)
            .ok_or("The original quote changed. Select the text again.")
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
        match request.validate_quote(c, chat, row) {
            Ok(Some(quote)) => row.reply_preview = Some(quote.text().into()),
            Err(_) => row.reply_preview = Some("Quote unavailable".into()),
            Ok(None) => {}
        }
    }
}
