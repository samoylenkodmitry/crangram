//! A quotation must match the original range, text and formatting at submission.

use std::sync::Arc;

use crangram_tl::api::enums;

use super::{TelegramClient, downloads, messaging};
use crate::{ChatId, QuoteSource, ReplyExcerpt, SelectedQuote};

pub(super) fn peer(c: &TelegramClient, chat: ChatId) -> Option<enums::InputPeer> {
    let peer = c.input_peer_for(chat)?;
    if matches!(&peer, enums::InputPeer::User(user) if user.access_hash == 0) {
        return None;
    }
    Some(peer)
}

pub(super) const CHANGED: &str =
    "The original quote changed or is unavailable. Remove the quote or select the text again.";

pub(super) fn matches(
    message: &crate::ChatMessage,
    source: ChatId,
    id: i64,
    quote: &crate::MessageQuote,
) -> bool {
    message
        .external_quote_id(source)
        .is_some_and(|n| i64::from(n) == id)
        && quote.matches(message)
}

// A restored draft or a captured upload can precede history for its topic.
// Keep a cache miss distinct from an invalid or protected message.
pub(super) fn checked<'a>(
    c: &'a TelegramClient,
    source: ChatId,
    id: i64,
    quote: &crate::MessageQuote,
) -> Result<Option<&'a crate::ChatMessage>, &'static str> {
    let server_id = i32::try_from(id).ok().filter(|n| *n > 0).ok_or(CHANGED)?;
    if !super::sync::available(c, source, server_id)
        || crate::updates::chat_protected(source, &c.chats)
    {
        return Err(CHANGED);
    }
    let row = super::discussion::find_message(c, source, id)
        .or_else(|| downloads::cloud_message(c, source, id));
    if row.is_some_and(|message| !matches(message, source, id, quote)) {
        return Err(CHANGED);
    }
    Ok(row)
}

pub(super) fn validate_local(
    c: &TelegramClient,
    chat: ChatId,
    parent: Option<i64>,
    quote: &crate::MessageQuote,
) -> Result<(), &'static str> {
    checked(c, chat, parent.ok_or(CHANGED)?, quote)?
        .map(|_| ())
        .ok_or("Open the original message to check the quote or remove it before sending.")
}

pub(super) fn validate<'a>(
    c: &'a TelegramClient,
    destination: ChatId,
    selection: &SelectedQuote,
) -> Result<(&'a crate::ChatMessage, enums::InputPeer), &'static str> {
    let source = selection.source;
    if source == destination
        || !c
            .dialogs
            .get(&destination.stable_key())
            .is_some_and(|d| d.id == destination && d.accepts_forwards())
        || peer(c, destination).is_none()
    {
        return Err("Choose a different writable cloud chat.");
    }
    let original = checked(
        c,
        source,
        i64::from(selection.message_id),
        &selection.excerpt,
    )?
    .ok_or(CHANGED)?;
    if !super::quote_jump::accessible(c, source) {
        return Err("The source chat is unavailable.");
    }
    let source_peer = peer(c, source).ok_or("The source chat is unavailable.")?;
    Ok((original, source_peer))
}

// Snapshot refreshes only need the excerpt. Encode the entities at submission.
pub(super) struct VerifiedQuote {
    header: Option<enums::InputReplyTo>,
    quote: crate::MessageQuote,
    pub(super) excerpt: ReplyExcerpt,
}

impl VerifiedQuote {
    pub(super) fn local(header: Option<enums::InputReplyTo>, quote: crate::MessageQuote) -> Self {
        Self {
            header,
            excerpt: (&*quote.preview()).into(),
            quote,
        }
    }

    pub(super) fn into_parts(
        mut self,
        c: &TelegramClient,
    ) -> (Option<enums::InputReplyTo>, ReplyExcerpt) {
        self.quote
            .apply_with_users(&mut self.header, |id| c.input_user_for(id));
        (self.header, self.excerpt)
    }
}

pub(super) fn header(
    target: super::DraftTarget,
    id: i32,
    source_peer: enums::InputPeer,
) -> Option<enums::InputReplyTo> {
    let mut header = messaging::reply_header(Some(id), target.thread_root());
    if let Some(enums::InputReplyTo::Message(reply)) = &mut header {
        reply.reply_to_peer_id = Some(source_peer);
    }
    header
}

pub(super) fn prepare(
    c: &TelegramClient,
    target: super::DraftTarget,
    selection: SelectedQuote,
) -> Result<VerifiedQuote, &'static str> {
    let (original, source_peer) = validate(c, target.chat, &selection)?;
    let header = header(target, selection.message_id, source_peer);
    let author = if original.sender_name.is_empty() {
        messaging::dialog_title_for(c, selection.source)
    } else {
        original.sender_name.clone()
    };
    let preview = ReplyExcerpt {
        text: Arc::from(&*selection.excerpt.preview()),
        source: Some(Arc::new(QuoteSource {
            chat: selection.source,
            message_id: Some(selection.message_id),
            author,
        })),
        todo_item_id: None,
    };
    Ok(VerifiedQuote {
        header,
        quote: selection.excerpt,
        excerpt: preview,
    })
}

// The original may change while a picker, upload or part repair is in flight.
// Rebuild the selection from current history. Compare the encoded header so a
// formatting change at the same offset cannot silently change the quotation.
pub(super) fn validate_header(
    c: &TelegramClient,
    chat: ChatId,
    reply: Option<&enums::InputReplyTo>,
) -> Result<(), &'static str> {
    use crangram_tl::{TlSerialize, api::enums::InputReplyTo};
    let Some(original @ InputReplyTo::Message(header)) = reply else {
        return Ok(());
    };
    let Some(peer) = &header.reply_to_peer_id else {
        return Ok(());
    };
    let changed = "The original quote changed or is unavailable. Select the text again.";
    let source = crate::updates::input_peer_to_chat_id(peer, c.session.user_id).ok_or(changed)?;
    let message_id = header.reply_to_msg_id;
    let message = downloads::cloud_message(c, source, i64::from(message_id)).ok_or(changed)?;
    let text = header.quote_text.as_deref().ok_or(changed)?;
    let excerpt = crate::MessageQuote::at(message, header.quote_offset.ok_or(changed)?, text.len())
        .ok_or(changed)?;
    let selection = SelectedQuote {
        source,
        message_id,
        excerpt,
    };
    let target = super::DraftTarget {
        chat,
        topic_id: header.top_msg_id,
    };
    let (latest, _) = prepare(c, target, selection)?.into_parts(c);
    if latest.ok_or(changed)?.to_bytes() != original.to_bytes() {
        return Err(changed);
    }
    Ok(())
}
