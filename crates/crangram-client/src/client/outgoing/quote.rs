//! Verify the selection against current chat history before displaying or resending it.

use std::sync::Arc;

use crangram_tl::{TlSerialize, api::enums::InputReplyTo};

use super::{PendingOutgoing, Submission, TelegramClient};
use crate::{
    ChatId, ChatMessage, DeliveryState, QuoteSource, ReplyExcerpt, SelectedQuote,
    client::{DraftTarget, downloads, quoted_reply},
    storage::outbox::{ExternalPost, QuoteAnchor},
    updates::chat_protected,
};

// Only retain an upload if the same header can be recreated. Keep the
// fingerprint across part acknowledgements without storing the selected text.
#[derive(Clone, Copy)]
pub(super) struct Checkpoint {
    pub(super) quote: Option<QuoteAnchor>,
}

pub(super) fn checkpoint(
    c: &TelegramClient,
    target: DraftTarget,
    parent: Option<i64>,
    reply: Option<&InputReplyTo>,
) -> Option<Checkpoint> {
    let mut expected = target.reply_header(parent);
    let mut anchor = None;
    if let Some(InputReplyTo::Message(header)) = reply
        && let Some(text) = &header.quote_text
    {
        let id = header.reply_to_msg_id;
        let source = match &header.reply_to_peer_id {
            Some(peer) => crate::updates::input_peer_to_chat_id(peer, c.session.user_id)?,
            None => target.chat,
        };
        let original = crate::client::discussion::find_message(c, source, i64::from(id))
            .or_else(|| downloads::cloud_message(c, source, i64::from(id)))?;
        if original.external_quote_id(source) != Some(id)
            || chat_protected(source, &c.chats)
            || !crate::client::sync::available(c, source, id)
        {
            return None;
        }
        let quote = crate::MessageQuote::at(original, header.quote_offset?, text.len())?;
        let mut saved = QuoteAnchor::capture(&quote);
        if source != target.chat {
            if parent.is_some() {
                return None;
            }
            saved.external = Some(ExternalPost { chat: source, id });
            expected = quoted_reply::header(target, id, quoted_reply::peer(c, source)?);
        } else if parent != Some(i64::from(id)) {
            return None;
        }
        quote.apply_with_users(&mut expected, |uid| c.input_user_for(uid));
        anchor = Some(saved);
    }
    (reply.map(TlSerialize::to_bytes) == expected.as_ref().map(TlSerialize::to_bytes))
        .then_some(Checkpoint { quote: anchor })
}

pub(super) fn validate_media(
    c: &TelegramClient,
    chat: ChatId,
    request: &super::SendMedia,
) -> Result<(), &'static str> {
    crate::client::effects_dice_emoji::validate_media_effect(c, chat, request.effect)?;
    let reply = request.reply_to.as_ref();
    if let Some(InputReplyTo::Message(header)) = reply
        && header.reply_to_peer_id.is_none()
        && header.quote_text.is_some()
    {
        let target = DraftTarget {
            chat,
            topic_id: header.top_msg_id,
        };
        let parent = Some(i64::from(header.reply_to_msg_id));
        // Fresh uploads can come from outside the cached topic. Recheck every
        // known source, including uploads without a resumable checkpoint.
        let saved = c
            .pending_random_ids
            .get(&request.random_id)
            .is_some_and(|pending| {
                !matches!(
                    pending.state,
                    super::OutgoingState::Uploading {
                        checkpoint: None,
                        cached_quote: false,
                        ..
                    }
                )
            });
        if chat_protected(chat, &c.chats)
            || !crate::client::sync::available(c, chat, header.reply_to_msg_id)
            || ((saved
                || downloads::cloud_message(c, chat, i64::from(header.reply_to_msg_id)).is_some())
                && checkpoint(c, target, parent, reply).is_none())
        {
            return Err(quoted_reply::CHANGED);
        }
    }
    quoted_reply::validate_header(c, chat, reply)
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
            Self::Text(_, _, anchor, _) => *anchor,
            Self::Restored(options) => options.quote,
            Self::RestoredDocument(file) => file.quote,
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
    for row in rows.iter_mut().filter(|row| {
        row.outgoing
            && matches!(
                row.delivery,
                DeliveryState::Unconfirmed | DeliveryState::UploadPaused
            )
    }) {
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
