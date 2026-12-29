//! Message reaction identifiers, chat-level reaction policies, catalog options, and reactor lists.

use std::collections::{HashMap, HashSet};

use crangram_tl::api::{enums, types};

use crate::ChatId;

/// Fallback quick reactions used before Telegram's catalog has finished loading.
pub const DEFAULT_QUICK_REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "🔥", "🎉", "🙏"];

/// Fallback glyph displayed while a custom emoji document's alt emoji is still loading.
pub const CUSTOM_EMOJI_FALLBACK: &str = "✦";

/// Identifies a standard Unicode emoji or Telegram custom emoji reaction.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReactionKind {
    /// Standard Unicode emoji reaction (`reactionEmoji`).
    Emoji(String),
    /// Telegram custom emoji document reaction (`reactionCustomEmoji`).
    CustomEmoji(i64),
}

impl Default for ReactionKind {
    fn default() -> Self {
        Self::Emoji("👍".to_owned())
    }
}

impl ReactionKind {
    /// Creates a standard Unicode emoji reaction.
    #[must_use]
    pub fn emoji(value: impl Into<String>) -> Self {
        Self::Emoji(value.into())
    }

    /// Returns the Unicode emoji string when this is a standard emoji reaction.
    #[must_use]
    pub fn as_emoji(&self) -> Option<&str> {
        match self {
            Self::Emoji(e) => Some(e.as_str()),
            Self::CustomEmoji(_) => None,
        }
    }

    /// Returns the custom emoji document identifier when this is a custom emoji reaction.
    #[must_use]
    pub const fn custom_emoji_id(&self) -> Option<i64> {
        match self {
            Self::Emoji(_) => None,
            Self::CustomEmoji(id) => Some(*id),
        }
    }

    /// Returns a stable string key suitable for UI widget keys and tags.
    #[must_use]
    pub fn stable_key(&self) -> String {
        match self {
            Self::Emoji(e) => format!("e:{e}"),
            Self::CustomEmoji(id) => format!("c:{id}"),
        }
    }

    /// Returns a human-visible glyph, using a resolved custom emoji alt when known.
    #[must_use]
    pub fn display_label(&self, custom_alts: &HashMap<i64, String>) -> String {
        match self {
            Self::Emoji(e) => e.clone(),
            Self::CustomEmoji(id) => custom_alts
                .get(id)
                .filter(|alt| !alt.is_empty())
                .cloned()
                .unwrap_or_else(|| CUSTOM_EMOJI_FALLBACK.to_owned()),
        }
    }

    pub(crate) fn from_tl(reaction: &enums::Reaction) -> Option<Self> {
        match reaction {
            enums::Reaction::Emoji(e) if !e.emoticon.is_empty() => {
                Some(Self::Emoji(e.emoticon.clone()))
            }
            enums::Reaction::CustomEmoji(c) if c.document_id != 0 => {
                Some(Self::CustomEmoji(c.document_id))
            }
            enums::Reaction::Empty(_)
            | enums::Reaction::Emoji(_)
            | enums::Reaction::CustomEmoji(_)
            | enums::Reaction::Paid(_) => None,
        }
    }

    pub(crate) fn to_tl(&self) -> enums::Reaction {
        match self {
            Self::Emoji(emoticon) => enums::Reaction::Emoji(types::ReactionEmoji {
                emoticon: emoticon.clone(),
            }),
            Self::CustomEmoji(document_id) => {
                enums::Reaction::CustomEmoji(types::ReactionCustomEmoji {
                    document_id: *document_id,
                })
            }
        }
    }
}

/// Reactions permitted by a chat or channel (`ChatReactions`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllowedReactions {
    /// All standard reactions are allowed, optionally including custom emoji.
    All {
        /// Whether Telegram custom emoji reactions are enabled in this chat.
        allow_custom: bool,
    },
    /// Only an explicit chat-selected set of reactions is allowed.
    Some(Vec<ReactionKind>),
    /// Reactions are disabled in this chat.
    None,
}

impl Default for AllowedReactions {
    fn default() -> Self {
        Self::All {
            allow_custom: false,
        }
    }
}

impl AllowedReactions {
    /// Returns `true` when reactions are completely disabled in the chat.
    #[must_use]
    pub const fn is_disabled(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Returns `true` when `reaction` is permitted by this chat's reaction policy.
    #[must_use]
    pub fn allows(&self, reaction: &ReactionKind) -> bool {
        match self {
            Self::All { allow_custom } => match reaction {
                ReactionKind::Emoji(_) => true,
                ReactionKind::CustomEmoji(_) => *allow_custom,
            },
            Self::Some(list) => list.iter().any(|item| item == reaction),
            Self::None => false,
        }
    }

    pub(crate) fn from_tl(reactions: Option<&enums::ChatReactions>) -> Self {
        match reactions {
            Some(enums::ChatReactions::None(_)) => Self::None,
            Some(enums::ChatReactions::All(all)) => Self::All {
                allow_custom: all.allow_custom,
            },
            Some(enums::ChatReactions::Some(some)) => {
                let mut list = Vec::with_capacity(some.reactions.len());
                for item in &some.reactions {
                    if let Some(kind) = ReactionKind::from_tl(item)
                        && !list.contains(&kind)
                    {
                        list.push(kind);
                    }
                }
                if list.is_empty() {
                    Self::None
                } else {
                    Self::Some(list)
                }
            }
            None => Self::default(),
        }
    }
}

/// One selectable reaction entry in quick bars, expanded pickers, and Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionOption {
    /// Wire reaction identity (standard emoji or custom emoji document ID).
    pub reaction: ReactionKind,
    /// Display glyph shown in chips and pickers.
    pub label: String,
    /// Human-readable label for accessibility and tooltips.
    pub title: String,
    /// Whether this reaction is usable on free accounts without Telegram Premium.
    pub available_free: bool,
}

/// One participant who reacted to a message (`messages.getMessageReactionsList`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionPeerView {
    /// Peer who placed the reaction.
    pub peer_id: ChatId,
    /// Display name of the reacting peer.
    pub display_name: String,
    /// Reaction placed by this peer.
    pub reaction: ReactionKind,
    /// Visible glyph for the reaction.
    pub reaction_label: String,
    /// Unix timestamp in seconds when the reaction was placed.
    pub date: i32,
    /// Formatted timestamp shown beside the participant row.
    pub time_label: String,
    /// Whether this entry belongs to the signed-in account.
    pub is_self: bool,
}

/// Paginated list of participants who reacted to one message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageReactionsListView {
    /// Chat containing the message.
    pub chat: ChatId,
    /// Message identifier inside `chat`.
    pub message_id: i64,
    /// Active per-reaction filter, or `None` for all reactions.
    pub filter: Option<ReactionKind>,
    /// Server-reported total count for the active filter.
    pub total_count: u32,
    /// Loaded participant rows in server order.
    pub entries: Vec<ReactionPeerView>,
    /// Opaque pagination token for loading the next page.
    pub next_offset: Option<String>,
    /// Whether a request for this message's reactions list is in flight.
    pub loading: bool,
    /// Error surfaced if the list request failed.
    pub error: Option<String>,
}

/// Synchronized reaction catalog: default quick reaction, recent choices, and available emojis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionCatalogView {
    /// Account default quick reaction (`messages.setDefaultReaction`).
    pub default_reaction: ReactionKind,
    /// Visible glyph for `default_reaction`.
    pub default_label: String,
    /// Recently used reactions (`messages.getRecentReactions`).
    pub recent: Vec<ReactionOption>,
    /// Standard available reactions (`messages.getAvailableReactions`).
    pub available: Vec<ReactionOption>,
    /// Whether catalog requests are currently in flight.
    pub loading: bool,
    /// Whether a default-reaction update is awaiting Telegram confirmation.
    pub saving_default: bool,
    /// Latest catalog or default-reaction error message.
    pub error: Option<String>,
}

impl Default for ReactionCatalogView {
    fn default() -> Self {
        let default_reaction = ReactionKind::default();
        let default_label = default_reaction.as_emoji().unwrap_or("👍").to_owned();
        Self {
            default_reaction,
            default_label,
            recent: Vec::new(),
            available: fallback_options(),
            loading: false,
            saving_default: false,
            error: None,
        }
    }
}

impl ReactionCatalogView {
    /// Returns the ordered quick-reaction choices permitted in a chat, capped at `limit`.
    #[must_use]
    pub fn quick_bar_for(&self, allowed: &AllowedReactions, limit: usize) -> Vec<ReactionOption> {
        let mut all = self.all_options_for(allowed);
        all.truncate(limit);
        all
    }

    /// Returns all selectable reaction choices permitted in a chat, ordered by default, recent,
    /// then available/chat-allowed entries without duplicates.
    #[must_use]
    pub fn all_options_for(&self, allowed: &AllowedReactions) -> Vec<ReactionOption> {
        if allowed.is_disabled() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();

        let mut push_unique = |opt: ReactionOption| {
            if allowed.allows(&opt.reaction) && seen.insert(opt.reaction.clone()) {
                out.push(opt);
            }
        };

        // 1. Account default quick reaction comes first when permitted by the chat.
        if allowed.allows(&self.default_reaction) {
            push_unique(self.option_for_kind(&self.default_reaction));
        }

        // 2. Recently used reactions that the chat allows.
        for opt in &self.recent {
            push_unique(opt.clone());
        }

        // 3. Chat-restricted explicit list or standard available catalog.
        match allowed {
            AllowedReactions::None => {}
            AllowedReactions::Some(explicit) => {
                for kind in explicit {
                    push_unique(self.option_for_kind(kind));
                }
            }
            AllowedReactions::All { .. } => {
                let source = if self.available.is_empty() {
                    fallback_options()
                } else {
                    self.available.clone()
                };
                for opt in source {
                    push_unique(opt);
                }
            }
        }
        out
    }

    /// Returns the free standard reactions selectable as the account's default quick reaction.
    #[must_use]
    pub fn default_choices(&self) -> Vec<ReactionOption> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let source = if self.available.is_empty() {
            fallback_options()
        } else {
            self.available.clone()
        };
        for opt in source {
            if opt.available_free
                && matches!(opt.reaction, ReactionKind::Emoji(_))
                && seen.insert(opt.reaction.clone())
            {
                out.push(opt);
            }
        }
        out
    }

    fn option_for_kind(&self, kind: &ReactionKind) -> ReactionOption {
        if let Some(found) = self
            .recent
            .iter()
            .chain(self.available.iter())
            .find(|o| &o.reaction == kind)
        {
            return found.clone();
        }
        let label = match kind {
            ReactionKind::Emoji(e) => e.clone(),
            ReactionKind::CustomEmoji(_) => {
                if &self.default_reaction == kind && !self.default_label.is_empty() {
                    self.default_label.clone()
                } else {
                    CUSTOM_EMOJI_FALLBACK.to_owned()
                }
            }
        };
        let title = match kind {
            ReactionKind::Emoji(e) => e.clone(),
            ReactionKind::CustomEmoji(id) => format!("Custom emoji {id}"),
        };
        ReactionOption {
            reaction: kind.clone(),
            label,
            title,
            available_free: matches!(kind, ReactionKind::Emoji(_)),
        }
    }
}

pub(crate) fn fallback_options() -> Vec<ReactionOption> {
    DEFAULT_QUICK_REACTIONS
        .into_iter()
        .map(|emoji| ReactionOption {
            reaction: ReactionKind::emoji(emoji),
            label: emoji.to_owned(),
            title: emoji.to_owned(),
            available_free: true,
        })
        .collect()
}
