//! Synchronized recently contacted and frequent peers (`contacts.getTopPeers`,
//! `contacts.resetTopPeerRating`, `contacts.toggleTopPeers`) (`D10`).

use crangram_tl::api::{enums, types};

use crate::model::{ChatId, SharedBytes};

/// Category bucket reported by Telegram for a frequent peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TopPeerCategoryKind {
    /// Frequent private-chat correspondents.
    Correspondents,
    /// Frequently messaged groups and supergroups.
    Groups,
    /// Frequently opened channels.
    Channels,
    /// Frequently used bots in private chats.
    BotsPm,
    /// Frequently called contacts.
    PhoneCalls,
    /// Frequent forward target users.
    ForwardUsers,
    /// Frequent forward target groups/channels.
    ForwardChats,
}

impl TopPeerCategoryKind {
    /// Converts a TL `TopPeerCategory` into a client category when surfaced in the UI.
    #[must_use]
    pub fn from_tl(cat: &enums::TopPeerCategory) -> Option<Self> {
        match cat {
            enums::TopPeerCategory::Correspondents(_) => Some(Self::Correspondents),
            enums::TopPeerCategory::Groups(_) => Some(Self::Groups),
            enums::TopPeerCategory::Channels(_) => Some(Self::Channels),
            enums::TopPeerCategory::BotsPm(_) => Some(Self::BotsPm),
            enums::TopPeerCategory::PhoneCalls(_) => Some(Self::PhoneCalls),
            enums::TopPeerCategory::ForwardUsers(_) => Some(Self::ForwardUsers),
            enums::TopPeerCategory::ForwardChats(_) => Some(Self::ForwardChats),
            enums::TopPeerCategory::BotsInline(_)
            | enums::TopPeerCategory::BotsApp(_)
            | enums::TopPeerCategory::BotsGuestChat(_) => None,
        }
    }

    /// Encodes this category as the TL `TopPeerCategory` passed to `contacts.resetTopPeerRating`.
    #[must_use]
    pub fn to_tl(self) -> enums::TopPeerCategory {
        match self {
            Self::Correspondents => {
                enums::TopPeerCategory::Correspondents(types::TopPeerCategoryCorrespondents)
            }
            Self::Groups => enums::TopPeerCategory::Groups(types::TopPeerCategoryGroups),
            Self::Channels => enums::TopPeerCategory::Channels(types::TopPeerCategoryChannels),
            Self::BotsPm => enums::TopPeerCategory::BotsPm(types::TopPeerCategoryBotsPm),
            Self::PhoneCalls => {
                enums::TopPeerCategory::PhoneCalls(types::TopPeerCategoryPhoneCalls)
            }
            Self::ForwardUsers => {
                enums::TopPeerCategory::ForwardUsers(types::TopPeerCategoryForwardUsers)
            }
            Self::ForwardChats => {
                enums::TopPeerCategory::ForwardChats(types::TopPeerCategoryForwardChats)
            }
        }
    }

    /// Short human-readable badge label for this category.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Correspondents => "People",
            Self::Groups => "Groups",
            Self::Channels => "Channels",
            Self::BotsPm => "Bots",
            Self::PhoneCalls => "Calls",
            Self::ForwardUsers | Self::ForwardChats => "Forwards",
        }
    }
}

/// One synchronized frequent peer returned by `contacts.getTopPeers`.
#[derive(Clone, Debug, PartialEq)]
pub struct TopPeerEntry {
    /// Target chat identifier.
    pub chat_id: ChatId,
    /// Telegram category from which this rating originated.
    pub category: TopPeerCategoryKind,
    /// Display name of the user, group, or channel.
    pub title: String,
    /// Public `@username` without the leading `@`, if known.
    pub username: Option<String>,
    /// Deterministic avatar palette bucket.
    pub avatar_color: u8,
    /// Cached avatar image bytes when already downloaded.
    pub avatar_bytes: Option<SharedBytes>,
    /// Whether the person is online now.
    pub online: bool,
    /// Server-computed recency/frequency score (higher is more frequent).
    pub rating: f64,
}

impl Eq for TopPeerEntry {}

/// Account-wide synchronized frequent peers state, including opt-out and mutation status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopPeersState {
    /// Whether Telegram frequent-peer suggestions are enabled for the account.
    pub enabled: bool,
    /// Whether `contacts.getTopPeers` is currently loading.
    pub loading: bool,
    /// Whether a clear or toggle mutation is currently awaiting Telegram confirmation.
    pub busy: bool,
    /// Latest RPC or connectivity error message, if any.
    pub error: Option<String>,
    /// Deduplicated frequent peers sorted by descending server rating.
    pub peers: Vec<TopPeerEntry>,
}

impl Default for TopPeersState {
    fn default() -> Self {
        Self {
            enabled: true,
            loading: false,
            busy: false,
            error: None,
            peers: Vec::new(),
        }
    }
}
