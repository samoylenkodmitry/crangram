//! Saved reaction tags use the account's own peer and preserve custom emoji IDs.
use std::{num::NonZeroI32, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::messages, types},
};

use crate::{SavedReaction, SavedTag, TelegramClient};

pub(super) fn receive(c: &mut TelegramClient, body: &[u8]) -> Option<()> {
    let enums::messages::SavedReactionTags::SavedReactionTags(tags) =
        enums::messages::SavedReactionTags::from_bytes(body).ok()?
    else {
        return None;
    };
    let list = tags
        .tags
        .into_iter()
        .filter_map(|tag| {
            let reaction = match tag.reaction {
                enums::Reaction::Emoji(e) => SavedReaction::Emoji(e.emoticon),
                enums::Reaction::CustomEmoji(e) => SavedReaction::Custom(e.document_id),
                enums::Reaction::Empty(_) | enums::Reaction::Paid(_) => return None,
            };
            Some(SavedTag {
                reaction,
                title: tag.title.filter(|v| !v.trim().is_empty()),
                count: tag.count.max(0) as u32,
            })
        })
        .collect();
    c.saved_browser.as_mut()?.tags = Some(Arc::new(list));
    Some(())
}

pub(super) fn reaction(tag: &SavedReaction) -> enums::Reaction {
    match tag {
        SavedReaction::Emoji(value) => enums::Reaction::Emoji(types::ReactionEmoji {
            emoticon: value.clone(),
        }),
        SavedReaction::Custom(id) => {
            enums::Reaction::CustomEmoji(types::ReactionCustomEmoji { document_id: *id })
        }
    }
}

pub(super) fn search(tag: &SavedReaction, next: Option<NonZeroI32>) -> messages::Search {
    let reaction = reaction(tag);
    messages::Search {
        peer: enums::InputPeer::Self_(types::InputPeerSelf),
        q: String::new(),
        from_id: None,
        saved_peer_id: None,
        saved_reaction: Some(vec![reaction]),
        top_msg_id: None,
        filter: enums::MessagesFilter::InputMessagesFilterEmpty(types::InputMessagesFilterEmpty),
        min_date: 0,
        max_date: 0,
        offset_id: next.map_or(0, NonZeroI32::get),
        add_offset: 0,
        limit: super::PAGE_SIZE,
        max_id: 0,
        min_id: 0,
        hash: 0,
    }
}
