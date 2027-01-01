//! Encrypted conference text never goes through the public comment or history paths.
use crangram_tl::api::{functions, types};
use crangram_voip::conference::ConferenceError;
use cranpose_services::unix_time_secs;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::{
    ConferenceMessage, DirtySlices, Operation, TelegramClient, abort, extract_input_group_call,
    input_group_call, now, request, set_error,
};
use crate::{
    ChatId, ReactionKind, ReactionOption, RichText, TextSpan, TextStyleKind,
    client::{group_call_stream::MAX_LIVE_COMMENTS, group_calls::resolve_chat_title, random_i64},
    rich_text::{entity_ranges, parse_conference_text},
    updates::peer_to_chat_id,
};

const TEXT_CHANNEL: u32 = 0;

fn spans(text: &str, entities: &[Value]) -> Option<Vec<TextSpan>> {
    if entities.is_empty() {
        return Some(Vec::new());
    }
    let mut offsets = Vec::with_capacity(text.len() + 1);
    for (index, ch) in text.char_indices() {
        offsets.push(Some(index));
        if ch.len_utf16() == 2 {
            offsets.push(None);
        }
    }
    offsets.push(Some(text.len()));
    let mut ranges = Vec::new();
    for entity in entities {
        let offset = usize::try_from(entity.get("offset")?.as_u64()?).ok()?;
        let length = usize::try_from(entity.get("length")?.as_u64()?).ok()?;
        if length == 0 {
            return None;
        }
        let start = (*offsets.get(offset)?)?;
        let end = (*offsets.get(offset.checked_add(length)?)?)?;
        let kind = match entity.get("_")?.as_str()? {
            "messageEntityBold" => TextStyleKind::Bold,
            "messageEntityItalic" => TextStyleKind::Italic,
            "messageEntityStrike" => TextStyleKind::Strike,
            "messageEntityUnderline" => TextStyleKind::Underline,
            "messageEntitySpoiler" => TextStyleKind::Spoiler,
            "messageEntityCustomEmoji" => {
                let document_id = entity.get("document_id")?.as_str()?.parse::<i64>().ok()?;
                if document_id == 0 {
                    return None;
                }
                TextStyleKind::CustomEmoji { document_id }
            }
            _ => continue,
        };
        ranges.push(TextSpan { start, end, kind });
    }
    Some(ranges)
}

fn decode(c: &TelegramClient, sender: i64, packet: &[u8]) -> Option<ConferenceMessage> {
    let raw: Value = serde_json::from_slice(packet).ok()?;
    if raw.get("_")?.as_str()? != "groupCallMessage" {
        return None;
    }
    let random_id = raw.get("random_id")?.as_str()?.parse::<i64>().ok()?;
    let content = raw.get("message")?;
    if random_id == 0 || content.get("_")?.as_str()? != "textWithEntities" {
        return None;
    }
    let text = content.get("text")?.as_str()?;
    if text.trim().is_empty() || text.contains('\0') {
        return None;
    }
    let entities = spans(text, content.get("entities")?.as_array()?)?;
    Some(ConferenceMessage {
        sender,
        random_id,
        name: resolve_chat_title(c, ChatId::User(sender)),
        text: text.to_owned(),
        entities,
        received_at: unix_time_secs() as i64,
    })
}

fn append(c: &mut TelegramClient, message: ConferenceMessage) {
    let Some(active) = c.conference.as_mut().and_then(|v| v.active.as_mut()) else {
        return;
    };
    let Some(chat) = &mut c.group_call.conference else {
        return;
    };
    if !active.delivered.insert((message.sender, message.random_id)) {
        return;
    }
    let list = std::sync::Arc::make_mut(&mut chat.messages);
    if list.len() >= MAX_LIVE_COMMENTS {
        list.remove(0);
    }
    list.push(message);
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(in crate::client) fn incoming(
    c: &mut TelegramClient,
    update: &types::UpdateGroupCallEncryptedMessage,
) {
    let Some(visit) = &mut c.conference else {
        return;
    };
    if extract_input_group_call(&update.call) != Some(visit.call) {
        return;
    }
    let ChatId::User(sender) = peer_to_chat_id(&update.from_id) else {
        return;
    };
    let Some(active) = &mut visit.active else {
        return;
    };
    let Ok((plaintext, 0)) =
        active
            .crypto
            .open(sender, TEXT_CHANNEL, &update.encrypted_message, now())
    else {
        return;
    };
    if let Some(message) = decode(c, sender, &Zeroizing::new(plaintext)) {
        append(c, message);
    }
}

// Do not fetch documents identified by incoming encrypted text. The picker uses
// Telegram's public catalogue and the account's already resolved recent emoji.
pub(in crate::client) fn refresh_reactions(c: &mut TelegramClient) {
    let Some(chat) = &mut c.group_call.conference else {
        return;
    };
    let mut options = Vec::new();
    for reaction in &c.recent_reactions {
        if let ReactionKind::CustomEmoji(id) = reaction
            && let Some(alt) = c.custom_emoji_alts.get(id)
            && !alt.trim().is_empty()
        {
            options.push(ReactionOption {
                reaction: reaction.clone(),
                label: alt.clone(),
                title: alt.clone(),
                available_free: false,
            });
        }
    }
    options.extend_from_slice(&c.available_reactions);
    if *chat.reactions != options {
        chat.reactions = std::sync::Arc::new(options);
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    Draft,
    Reaction,
}

pub(in crate::client) fn react(c: &mut TelegramClient, id: u64, reaction: ReactionKind) {
    let Some(chat) = c
        .group_call
        .conference
        .as_ref()
        .filter(|chat| chat.visit == id)
    else {
        return;
    };
    let Some(choice) = chat
        .reactions
        .iter()
        .find(|item| item.reaction == reaction && (item.available_free || c.is_premium()))
    else {
        set_error(c, "This reaction is no longer available.");
        return;
    };
    let text = choice.label.clone();
    let entities = reaction
        .custom_emoji_id()
        .map(|document_id| TextSpan {
            start: 0,
            end: text.len(),
            kind: TextStyleKind::CustomEmoji { document_id },
        })
        .into_iter()
        .collect();
    publish(c, id, RichText { text, entities }, Origin::Reaction);
}

pub(in crate::client) fn send(c: &mut TelegramClient, id: u64, text: String) {
    publish(c, id, parse_conference_text(&text), Origin::Draft);
}

// Telegram accepts only this subset of textWithEntities in a conference.
// Keep document IDs as decimal strings and reuse the ordinary UTF-16 mapping.
fn inline_entities(text: &str, spans: &[TextSpan]) -> Vec<Value> {
    if spans.is_empty() {
        return Vec::new();
    }
    entity_ranges(text, spans).map(|(span, offset, length)| {
        let name = match span.kind {
            TextStyleKind::Bold => "messageEntityBold",
            TextStyleKind::Italic => "messageEntityItalic",
            TextStyleKind::Underline => "messageEntityUnderline",
            TextStyleKind::Strike => "messageEntityStrike",
            TextStyleKind::Spoiler => "messageEntitySpoiler",
            TextStyleKind::CustomEmoji { document_id } => {
                return json!({"_":"messageEntityCustomEmoji", "document_id":document_id.to_string(), "offset":offset,"length":length});
            }
            _ => "messageEntityUnknown",
        };
        json!({"_":name, "offset":offset, "length":length})
    }).collect()
}

fn publish(c: &mut TelegramClient, id: u64, body: RichText, origin: Origin) {
    let RichText { text, entities } = body;
    let Some(chat) = c
        .group_call
        .conference
        .as_ref()
        .filter(|chat| chat.visit == id && !chat.sending)
    else {
        return;
    };
    if c.group_call.busy || !c.group_call.open || text.is_empty() || text.contains('\0') {
        return;
    }
    if chat.emojis.is_none() {
        set_error(
            c,
            "Wait for all conference participants to verify their keys",
        );
        return;
    }
    let Some(sender) = c.session.user_id else {
        return;
    };
    let Some(visit) = c.conference.as_mut().filter(|v| v.id == id) else {
        return;
    };
    let Some(active) = &mut visit.active else {
        return;
    };
    let random_id = random_i64();
    if random_id == 0 || active.delivered.contains(&(sender, random_id)) {
        set_error(c, "Could not generate a message identifier. Try again.");
        return;
    }
    let json = Zeroizing::new(
        json!({
            "_":"groupCallMessage","random_id":random_id.to_string(),
            "message":{"_":"textWithEntities","text":text,"entities":inline_entities(&text,&entities)}
        })
        .to_string(),
    );
    let encrypted_message = match active
        .crypto
        .seal(TEXT_CHANNEL, json.as_bytes(), &[], now())
    {
        Ok(bytes) => bytes,
        Err(ConferenceError::Exhausted) => {
            abort(c, "The conference needs a new identity. Join again.");
            return;
        }
        Err(_) => {
            set_error(c, "Could not encrypt the message");
            return;
        }
    };
    let method = functions::phone::SendGroupCallEncryptedMessage {
        call: input_group_call(visit.call),
        encrypted_message,
    };
    let message = ConferenceMessage {
        sender,
        random_id,
        name: "You".into(),
        text,
        entities,
        received_at: unix_time_secs() as i64,
    };
    if let Err(reason) = request(c, id, &method, Operation::Send(message, origin)) {
        set_error(c, &reason);
        return;
    }
    if let Some(chat) = &mut c.group_call.conference {
        chat.sending = true;
    }
    c.group_call.error = None;
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(super) fn confirmed(
    c: &mut TelegramClient,
    message: Option<ConferenceMessage>,
    origin: Origin,
) {
    if let Some(chat) = &mut c.group_call.conference {
        chat.sending = false;
        if origin == Origin::Draft
            && let Some(message) = &message
        {
            chat.sent = Some(message.random_id);
        }
    }
    if let Some(message) = message {
        append(c, message);
    } else {
        set_error(
            c,
            match origin {
                Origin::Draft => "Telegram did not confirm this message. Your draft is still here.",
                Origin::Reaction => "Telegram did not confirm this reaction.",
            },
        );
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}
