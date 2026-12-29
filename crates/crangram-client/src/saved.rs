//! Source chats in the signed-in user's Saved Messages.
use std::{num::NonZeroI32, sync::Arc};

use crate::{ChatId, ChatSearchHit, SearchPhase};

/// A source in Telegram's saved dialog list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedSource {
    /// Original dialog, or the account itself for personal notes.
    pub peer: ChatId,
    /// Display name supplied by the peer record.
    pub name: String,
    /// Telegram confirmed this pin in the saved list.
    pub pinned: bool,
    /// Reference for Telegram peers known only through this message.
    pub top_message: i32,
    /// Latest available saved message.
    pub latest: Option<ChatSearchHit>,
}

/// Telegram's reaction identity for a Saved Messages tag.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SavedReaction {
    /// Standard emoji.
    Emoji(String),
    /// Custom emoji document ID.
    Custom(i64),
}

/// A reaction tag returned by Telegram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedTag {
    /// Stable identity independent of the displayed title.
    pub reaction: SavedReaction,
    /// User-defined label.
    pub title: Option<String>,
    /// Total number of saved messages with this tag.
    pub count: u32,
}

impl SavedTag {
    /// Telegram accepts at most twelve Unicode characters in a tag label.
    pub const NAME_LIMIT: usize = 12;
}

/// Exactly one filter for a page of saved messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavedFilter {
    /// Messages from an original chat.
    Source(ChatId),
    /// Messages containing a tag across all sources.
    Tag(SavedReaction),
}

/// History for a source or a saved tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedHistory {
    /// Filter shared by every page of these results.
    pub filter: SavedFilter,
    /// Messages in the account's own history, newest first.
    pub rows: Arc<Vec<ChatSearchHit>>,
    /// Exclusive offset for older messages.
    pub next: Option<NonZeroI32>,
}

/// Offset of the last source on a Telegram result page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedOffset {
    /// Source peer.
    pub peer: ChatId,
    /// Top saved message.
    pub id: i32,
    /// Top message date.
    pub date: i32,
}

/// Browser state scoped to the account's own conversation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedBrowser {
    /// Sources remain available while reading one of them.
    pub sources: Arc<Vec<SavedSource>>,
    /// Next page of sources.
    pub next: Option<SavedOffset>,
    /// Tags while browsing the tag list or one of its results.
    pub tags: Option<Arc<Vec<SavedTag>>>,
    /// Selected history, if any.
    pub history: Option<SavedHistory>,
    /// Progress for the visible list.
    pub phase: SearchPhase,
    /// Telegram did not acknowledge a pin change.
    pub pin_failed: bool,
}

/// User actions in the Saved Messages browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavedAction {
    /// Open the list of source chats.
    Browse,
    /// Show messages saved from this source.
    Select(ChatId),
    /// Browse the saved tags returned by Telegram.
    Tags,
    /// Show messages with the chosen tag.
    ViewTag(SavedReaction),
    /// Set a tag name. An empty name removes the label.
    Rename {
        /// Existing tag.
        reaction: SavedReaction,
        /// User-supplied label.
        name: String,
    },
    /// Return to the previous list.
    Back,
    /// Load the next page or retry the failed page.
    More,
    /// Change the saved dialog pin after server confirmation.
    Pin {
        /// Saved source, distinct from its regular chat.
        peer: ChatId,
        /// Requested pin state.
        pinned: bool,
    },
    /// Return to the exact message in the main Saved Messages timeline.
    Jump(i64),
    /// Dismiss the browser.
    Close,
}
