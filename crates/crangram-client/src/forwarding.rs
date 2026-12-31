//! Multi-destination message forwarding options, album grouping, and capability helpers.

use std::collections::BTreeSet;

use crate::model::{ChatId, ChatMessage, MessageAttachment};

/// Options controlling attribution, media captions, and album grouping during forwarding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForwardOptions {
    /// Forward without showing the original sender header (`drop_author`).
    pub drop_author: bool,
    /// Strip captions from forwarded media (`drop_media_captions`; implies `drop_author`).
    pub drop_media_captions: bool,
    /// Include sibling items of any selected album (`grouped_id`) so albums stay grouped.
    pub preserve_albums: bool,
}

impl Default for ForwardOptions {
    fn default() -> Self {
        Self {
            drop_author: false,
            drop_media_captions: false,
            preserve_albums: true,
        }
    }
}

impl ForwardOptions {
    /// Enforces Telegram's wire invariant that `drop_media_captions` requires `drop_author`.
    #[must_use]
    pub const fn normalized(self) -> Self {
        Self {
            drop_author: self.drop_author || self.drop_media_captions,
            drop_media_captions: self.drop_media_captions,
            preserve_albums: self.preserve_albums,
        }
    }
}

/// Request to forward one or more messages to one or more destinations with optional comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardBatch {
    /// Chat containing the original messages.
    pub source: ChatId,
    /// Server message IDs selected in the source chat.
    pub message_ids: Vec<i32>,
    /// Writable cloud destination chats (deduplicated preserving selection order).
    pub destinations: Vec<ChatId>,
    /// Optional comment message sent to each destination alongside the forward.
    pub comment: String,
    /// Attribution, caption, and album preservation options.
    pub options: ForwardOptions,
}

/// Returns whether a message has a media attachment carrying a strippable caption.
#[must_use]
pub fn message_has_media_caption(msg: &ChatMessage) -> bool {
    match &msg.attachment {
        Some(
            MessageAttachment::Photo { caption, .. } | MessageAttachment::LivePhoto { caption, .. },
        ) => !caption.trim().is_empty() || !msg.text.trim().is_empty(),
        Some(
            MessageAttachment::Video { .. }
            | MessageAttachment::Audio { .. }
            | MessageAttachment::Document { .. }
            | MessageAttachment::VoiceNote { .. },
        ) => !msg.text.trim().is_empty(),
        _ => false,
    }
}

/// Returns whether hiding the original sender name is permitted for all selected messages.
#[must_use]
pub fn can_hide_author(messages: &[&ChatMessage]) -> bool {
    !messages.is_empty()
        && !messages
            .iter()
            .any(|msg| matches!(msg.attachment, Some(MessageAttachment::Poll { .. })))
}

/// Expands selected message IDs to include every forwardable sibling sharing an album `grouped_id`.
#[must_use]
pub fn expand_album_ids(
    messages: &[ChatMessage],
    source: ChatId,
    selected_ids: &[i32],
) -> Vec<i32> {
    let mut selected_set: BTreeSet<i32> = BTreeSet::new();
    let mut album_groups: BTreeSet<i64> = BTreeSet::new();
    for id in selected_ids {
        if let Some(msg) = messages.iter().find(|m| m.forward_id(source) == Some(*id)) {
            selected_set.insert(*id);
            if let Some(gid) = msg.grouped_id {
                album_groups.insert(gid);
            }
        }
    }
    if !album_groups.is_empty() {
        for msg in messages {
            if let Some(gid) = msg.grouped_id
                && album_groups.contains(&gid)
                && let Some(fwd_id) = msg.forward_id(source)
            {
                selected_set.insert(fwd_id);
            }
        }
    }
    selected_set.into_iter().collect()
}
