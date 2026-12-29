//! A reaction write replaces the full selection. Read the server state first because
//! the message preview cache omits custom emoji and pre-tag reaction metadata.
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::messages, types},
};

use super::{DirtySlices, PendingRpc, TelegramClient, account, peer_to_chat_id};

pub(crate) fn toggle_tag(c: &mut TelegramClient, message_id: i64, emoji: String) {
    let Some(me) = account(c) else {
        return;
    };
    let Ok(id) = i32::try_from(message_id) else {
        return;
    };
    if id <= 0
        || emoji.trim().is_empty()
        || !c
            .messages
            .get(&me.stable_key())
            .is_some_and(|list| list.iter().any(|m| m.id == message_id))
    {
        return;
    }
    if c.pending_rpcs.values().any(|rpc|matches!(rpc,PendingRpc::ReadSavedTags{id:pending,..}|PendingRpc::WriteSavedTags(pending) if *pending==id)){
        return;
    }
    let req = messages::GetMessages {
        id: vec![enums::InputMessage::Id(types::InputMessageId { id })],
    };
    c.send_rpc_tracked(&req, PendingRpc::ReadSavedTags { id, emoji });
}

fn fail(c: &mut TelegramClient, text: &str) {
    c.status_banner = Some(text.to_owned());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(crate) fn update_tag(c: &mut TelegramClient, id: i32, emoji: String, body: &[u8]) {
    let Some(me) = account(c) else {
        return;
    };
    let mut rows = match enums::messages::Messages::from_bytes(body) {
        Ok(enums::messages::Messages::Messages(r)) => r.messages,
        Ok(enums::messages::Messages::Slice(r)) => r.messages,
        _ => return fail(c, "Could not read the saved tags."),
    };
    let Some(enums::Message::Message(m)) = rows.pop() else {
        return fail(c, "Saved message unavailable.");
    };
    if !rows.is_empty() || m.id != id || peer_to_chat_id(&m.peer_id) != me {
        return fail(c, "Saved message unavailable.");
    }
    let mut chosen = Vec::new();
    let mut removing = false;
    if let Some(mut reactions) = m.reactions {
        if reactions.min {
            return fail(c, "Could not read all saved tags.");
        }
        reactions.results.sort_by_key(|r| r.chosen_order);
        let legacy = !reactions.reactions_as_tags && !reactions.results.is_empty();
        for item in reactions.results {
            if item.chosen_order.is_none() {
                continue;
            }
            match item.reaction {
                enums::Reaction::Emoji(e) if e.emoticon == emoji => removing = true,
                r @ (enums::Reaction::Emoji(_) | enums::Reaction::CustomEmoji(_)) => chosen.push(r),
                _ => return fail(c, "This message uses an unsupported reaction."),
            }
        }
        if legacy && !removing {
            return fail(
                c,
                "Remove the old reactions on this message before adding tags.",
            );
        }
    }
    if !removing {
        chosen.push(enums::Reaction::Emoji(types::ReactionEmoji {
            emoticon: emoji,
        }));
    }
    let req = messages::SendReaction {
        big: false,
        add_to_recent: !removing,
        peer: enums::InputPeer::Self_(types::InputPeerSelf),
        msg_id: id,
        reaction: Some(chosen),
    };
    c.send_rpc_tracked(&req, PendingRpc::WriteSavedTags(id));
}
