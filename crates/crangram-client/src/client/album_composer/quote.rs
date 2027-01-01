//! Recheck the selected passage after the last upload, before committing
//! any message IDs or authorizing payment. Do not open or mark a chat read.
use crangram_tl::api::enums;
use cranpose_services::unix_time_secs;

use super::{AlbumRoute, PendingRpc, TelegramClient, dispatch_send_multi_media, fail_batch};
use crate::{
    ChatId, ChatMessage, DraftReply, MessageQuote,
    client::{downloads::cloud_message, message_lookup, quoted_reply, sync},
    updates::chat_protected,
};

const CHANGED: &str =
    "The original quote changed or is unavailable. Remove the quote or select the text again.";

#[derive(Clone, Copy)]
pub(crate) struct Request {
    batch: u64,
    source: ChatId,
    id: i64,
    cached: bool,
}

fn matches(message: &ChatMessage, source: ChatId, id: i64, quote: &MessageQuote) -> bool {
    message
        .external_quote_id(source)
        .is_some_and(|n| i64::from(n) == id)
        && quote.matches(message)
}

// A restored album can precede the history page for its original topic.
// Reject known changes now. A missing cache entry still needs the server check.
pub(super) fn check_local(c: &TelegramClient, chat: ChatId) -> Result<(), &'static str> {
    let Some(DraftReply::Local(reply)) = &c.album_store.state.reply else {
        return Ok(());
    };
    let Some(quote) = &reply.quote else {
        return Ok(());
    };
    if reply.message_id <= 0
        || chat_protected(chat, &c.chats)
        || cloud_message(c, chat, reply.message_id)
            .is_some_and(|row| !matches(row, chat, reply.message_id, quote))
    {
        return Err(CHANGED);
    }
    Ok(())
}

pub(super) fn submit(c: &mut TelegramClient, batch: u64) {
    let Some(flight) = c
        .album_store
        .in_flight
        .as_ref()
        .filter(|flight| flight.batch_id == batch)
    else {
        return;
    };
    let Some(reply) = c
        .album_store
        .state
        .reply
        .as_ref()
        .filter(|reply| reply.quote().is_some())
    else {
        dispatch_send_multi_media(c, batch);
        return;
    };
    let route = flight.route;
    let chat = route.chat();
    if let Err(reason) = check_local(c, chat)
        .and_then(|()| quoted_reply::validate_header(c, chat, flight.reply_to.as_ref()))
    {
        fail_batch(c, batch, reason.to_owned());
        return;
    }
    let source = reply.source().unwrap_or(chat);
    let id = reply.id();
    let request = Request {
        batch,
        source,
        id,
        cached: cloud_message(c, source, id).is_some(),
    };
    let pending = PendingRpc::CheckAlbumQuote(request);
    let sent = match route {
        AlbumRoute::Chat(_) => message_lookup::send(c, source, id, pending),
        AlbumRoute::Discussion(thread) => {
            message_lookup::request(c, Some(thread.input_channel()), id, pending)
        }
    };
    if sent.is_err() {
        unavailable(c, request);
    }
}

fn in_thread(route: AlbumRoute, original: &enums::Message) -> bool {
    let enums::Message::Message(row) = original else {
        return false;
    };
    match route {
        AlbumRoute::Chat(target) => target.topic_id.is_none_or(|topic| {
            row.id == topic
                || crate::topic_history::belongs(target.chat, topic, row.reply_to.as_ref())
        }),
        AlbumRoute::Discussion(thread) => thread.root == Some(row.id) || thread.contains(original),
    }
}

pub(in crate::client) fn unavailable(c: &mut TelegramClient, request: Request) {
    fail_batch(
        c,
        request.batch,
        "Could not check the original quote. Retry or remove the quote.".into(),
    );
}

pub(in crate::client) fn received(c: &mut TelegramClient, request: Request, body: &[u8]) {
    let Request {
        batch,
        source,
        id,
        cached,
    } = request;
    let Some(flight) = c
        .album_store
        .in_flight
        .as_ref()
        .filter(|flight| flight.batch_id == batch)
    else {
        return;
    };
    let Some(page) = message_lookup::Page::decode(body) else {
        unavailable(c, request);
        return;
    };
    let Some(reply) = c
        .album_store
        .state
        .reply
        .as_ref()
        .filter(|r| r.id() == id && r.source().unwrap_or(flight.route.chat()) == source)
    else {
        fail_batch(c, batch, CHANGED.into());
        return;
    };
    let now = unix_time_secs() as i32;
    let valid = !chat_protected(source, &c.chats)
        && !page.protects(source)
        && (!cached || cloud_message(c, source, id).is_some())
        && check_local(c, flight.route.chat()).is_ok()
        && reply.quote().is_some_and(|quote| {
            page.messages.iter().any(|raw| {
                (reply.source().is_some() || in_thread(flight.route, raw))
                    && sync::visible_message(c, raw, now).is_some_and(|row| {
                        row.chat == source && matches(&row.message, source, id, quote)
                    })
            })
        });
    if valid {
        dispatch_send_multi_media(c, batch);
    } else {
        fail_batch(c, batch, CHANGED.into());
    }
}
