//! Query scope and page state for Telegram message search across chats.
use std::sync::Arc;

use crate::{ChatId, DialogSummary, SearchDates, SearchKind, SearchPhase};

/// Telegram peer categories. Supergroups belong to Groups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchPeers {
    /// No peer restriction.
    #[default]
    All,
    /// Private conversations.
    People,
    /// Basic groups and supergroups.
    Groups,
    /// Broadcast channels.
    Channels,
    /// Posts from public channels, including channels outside the user's chats.
    PublicPosts,
}

/// Telegram storage folders. Custom dialog filters do not have server folder IDs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchFolder {
    /// Both archive and main list.
    #[default]
    All,
    /// Unarchived chats.
    Main,
    /// Archived chats.
    Archive,
}

/// Restrictions shared by each page of a global search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlobalFilters {
    /// Which conversations to include.
    pub peers: SearchPeers,
    /// The server folder.
    pub folder: SearchFolder,
    /// Message content type.
    pub kind: SearchKind,
    /// UTC date bounds.
    pub dates: SearchDates,
}

impl GlobalFilters {
    /// The public posts endpoint accepts no chat, calendar or media restrictions.
    #[must_use]
    pub fn public_posts() -> Self {
        Self {
            peers: SearchPeers::PublicPosts,
            ..Self::default()
        }
    }

    /// Only chat-level restrictions apply to local chat names.
    #[must_use]
    pub fn includes_dialog(self, dialog: &DialogSummary) -> bool {
        if self.kind != SearchKind::All || !self.dates.is_empty() {
            return false;
        }
        if self.folder_id().is_some_and(|id| id != dialog.folder_id) {
            return false;
        }
        match self.peers {
            SearchPeers::All => true,
            SearchPeers::People => matches!(dialog.id, ChatId::User(_) | ChatId::Secret(_)),
            SearchPeers::Groups => {
                matches!(dialog.id, ChatId::Group(_) | ChatId::Channel(_)) && !dialog.is_channel
            }
            SearchPeers::Channels => dialog.is_channel,
            SearchPeers::PublicPosts => false,
        }
    }

    pub(crate) const fn folder_id(self) -> Option<i32> {
        match self.folder {
            SearchFolder::All => None,
            SearchFolder::Main => Some(0),
            SearchFolder::Archive => Some(1),
        }
    }
}

/// Telegram uses all three fields to continue the same result set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlobalCursor {
    /// Server rank or the last message timestamp when Telegram omits the rank.
    pub rate: i32,
    /// Peer of the last result.
    pub chat: ChatId,
    /// Message number within this peer.
    pub message_id: i32,
}

/// A result points to a message, even when the same peer also matches by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalHit {
    /// Preview and peer metadata.
    pub dialog: DialogSummary,
    /// Identity within this peer.
    pub message_id: i64,
}

/// User decision or restriction reported by Telegram before a full text search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublicPostPrompt {
    /// This search would use a daily free slot.
    UseSlot {
        /// Free searches still available.
        remaining: i32,
        /// Maximum daily free searches.
        total: i32,
    },
    /// The client does not authorize any paid search.
    Limit {
        /// Telegram's reset time in Unix seconds, when available.
        wait_till: Option<i32>,
    },
    /// Telegram requires a different account tier.
    PremiumRequired,
}

/// Current global message search, independent of the local chat-name results.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalSearch {
    /// Normalized text sent to Telegram.
    pub query: String,
    /// Scope of this result set.
    pub filters: GlobalFilters,
    /// Public post searches pause here until the user acts.
    pub public_prompt: Option<PublicPostPrompt>,
    /// Status of peer lookup, absent when the query only searches messages.
    pub directory: Option<SearchPhase>,
    /// Disclosures for promoted results in this query only.
    pub placements: Arc<Vec<crate::SponsoredPeer>>,
    /// Status of the last page request.
    pub phase: SearchPhase,
    /// Unique matches in server order.
    pub hits: Arc<Vec<GlobalHit>>,
    /// Next page or retry position.
    pub next: Option<GlobalCursor>,
}
