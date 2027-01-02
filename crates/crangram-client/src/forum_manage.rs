//! Forum topic management types, icon color palette, and draft validation (`G01`).

use crate::{ChatId, TopicHistory};

/// Standard Telegram forum topic icon palette colors (`0xRRGGBB`).
pub const TOPIC_ICON_COLORS: &[i32] = &[
    0x6FB9F0, // Blue
    0xFFD67E, // Yellow
    0xCB86DB, // Violet
    0x8EEE98, // Green
    0xFF93B2, // Rose
    0xFB6F5F, // Coral Red
];

/// Maximum UTF-8 character count accepted for a forum topic title.
pub const MAX_TOPIC_TITLE_CHARS: usize = 128;

/// Visibility toggle for the forum's General topic (`id = 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeneralTopicVisibility {
    /// Hide the General topic from the forum list (`hidden = true`).
    Hide,
    /// Restore a hidden General topic (`hidden = false`).
    Restore,
}

/// Open/closed posting state toggle for a forum topic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopicClosedState {
    /// Prevent new posts in the topic (`closed = true`).
    Close,
    /// Allow new posts in the topic (`closed = false`).
    Reopen,
}

/// Pin/unpin action for a forum topic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopicPinAction {
    /// Pin the topic to the top of the forum list.
    Pin,
    /// Unpin the topic.
    Unpin,
}

/// Direction to move a pinned topic inside the pinned section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinnedTopicMove {
    /// Move earlier (towards index 0).
    Up,
    /// Move later (towards the end of pinned topics).
    Down,
}

/// Draft payload for creating a new forum topic (`messages.createForumTopic`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateTopicDraft {
    /// Target forum supergroup chat.
    pub chat: ChatId,
    /// Topic title (`1..=128` trimmed characters).
    pub title: String,
    /// Optional icon color from [`TOPIC_ICON_COLORS`].
    pub icon_color: Option<i32>,
    /// Optional custom emoji document ID for the topic icon.
    pub icon_emoji_id: Option<i64>,
}

/// Draft payload for editing an existing forum topic (`messages.editForumTopic`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditTopicDraft {
    /// Target forum supergroup chat.
    pub chat: ChatId,
    /// Topic root message ID.
    pub topic_id: i32,
    /// Optional replacement title.
    pub title: Option<String>,
    /// Optional replacement custom emoji ID (`Some(0)` clears the custom emoji icon).
    pub icon_emoji_id: Option<i64>,
    /// Optional closed/open state change.
    pub closed: Option<TopicClosedState>,
    /// Optional General topic hide/restore change (valid only for `topic_id == 1`).
    pub hidden: Option<GeneralTopicVisibility>,
}

/// Public snapshot slice for forum management state in the active forum (`G01`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForumManageState {
    /// Whether a create/edit/delete/pin/reorder mutation is currently in flight.
    pub busy: bool,
    /// Whether the active forum's General topic (`id == 1`) is currently hidden.
    pub general_hidden: bool,
    /// Why the current destination cannot accept a new message.
    pub posting_restriction: Option<&'static str>,
    /// Transient confirmation banner for the most recent topic mutation.
    pub status_message: Option<String>,
    /// Inline error from the most recent topic mutation failure.
    pub error: Option<String>,
}

/// Validates and trims a forum topic title.
pub fn validate_topic_title(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a topic title.");
    }
    if trimmed.chars().count() > MAX_TOPIC_TITLE_CHARS {
        return Err("Topic title must be 128 characters or fewer.");
    }
    Ok(trimmed.to_owned())
}

/// Computes the new pinned topic ID order after moving `topic_id` by one slot.
#[must_use]
pub fn move_pinned_topic_order(
    pinned_ids: &[i32],
    topic_id: i32,
    direction: PinnedTopicMove,
) -> Option<Vec<i32>> {
    let pos = pinned_ids.iter().position(|&id| id == topic_id)?;
    let target = match direction {
        PinnedTopicMove::Up => pos.checked_sub(1)?,
        PinnedTopicMove::Down => {
            let next = pos + 1;
            (next < pinned_ids.len()).then_some(next)?
        }
    };
    let mut reordered = pinned_ids.to_vec();
    reordered.swap(pos, target);
    Some(reordered)
}

/// Whether `topic_id` refers to the forum's built-in General topic (`id == 1`).
#[must_use]
pub const fn is_general_topic(topic_id: i32) -> bool {
    topic_id == TopicHistory::GENERAL
}
