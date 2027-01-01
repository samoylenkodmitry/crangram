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

/// A destination and its complete maximum amount in the forwarding review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardDestination {
    /// Actual delivery chat.
    pub chat: ChatId,
    /// Display name at the time of review.
    pub name: String,
    /// Maximum per message. A free or exempt chat has no charge.
    pub unit: Option<std::num::NonZeroU64>,
}

impl ForwardDestination {
    /// Cost for a set of messages, checked against Telegram's wire format.
    pub(crate) fn price(&self, count: usize) -> Option<i64> {
        let unit = self.unit.map_or(0, std::num::NonZeroU64::get);
        i64::try_from(unit)
            .ok()?
            .checked_mul(i64::try_from(count).ok()?)
    }

    /// Review label for an individual recipient.
    #[must_use]
    pub fn label(&self) -> String {
        let name = &self.name;
        match self.unit {
            Some(value) => format!(
                "{name} · {} per message",
                crate::invoice::stars_label(value.get())
            ),
            None => format!("{name} · Free"),
        }
    }
}

/// One confirmation for a resolved set of forwarded messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardPayment {
    /// Unique to this review. Closed and submitted reviews expire immediately.
    pub id: i64,
    /// Title of the source chat.
    pub source: String,
    /// Message count after album expansion.
    pub message_count: usize,
    /// Optional additional message, billed once per destination.
    pub comment: String,
    /// Distinct recipients in selection order.
    pub recipients: Vec<ForwardDestination>,
    /// Checked total for all recipients including the optional comment.
    pub total: std::num::NonZeroU64,
}

impl ForwardPayment {
    /// Total displayed in the confirmation.
    #[must_use]
    pub fn amount(&self) -> String {
        crate::invoice::stars_label(self.total.get())
    }
}
