//! Personalized Telegram channel feed (`feed.*`, `L836`).

use crate::ChatId;

/// Active tab inside the personalized channel feed (`feed.setSelectedTab`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelFeedTab {
    /// Posts aggregated from the user's subscribed channels (`feed.getFeed`, `open_added: true`).
    #[default]
    Subscribed,
    /// Personalized recommendations (`feed.getForYou`, `open_added: false`).
    ForYou,
}

impl ChannelFeedTab {
    /// Human-readable tab title.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Subscribed => "My Channels",
            Self::ForYou => "For You",
        }
    }

    /// Returns whether `open_added` should be `true` on `feed.setSelectedTab`.
    #[must_use]
    pub const fn open_added(self) -> bool {
        matches!(self, Self::Subscribed)
    }
}

/// Card density preference (`feed.setExpandedView`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelFeedDensity {
    /// Compact preview cards showing channel name and short excerpt.
    Compact,
    /// Expanded full-post cards (`expanded_view: true`).
    #[default]
    Expanded,
}

impl ChannelFeedDensity {
    /// Returns whether `expanded_view` should be `true` on `feed.setExpandedView`.
    #[must_use]
    pub const fn is_expanded(self) -> bool {
        matches!(self, Self::Expanded)
    }
}

/// User feedback sent for one feed post (`feed.likePost` / `feed.dislikePost`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FeedPostFeedback {
    /// No local like/dislike recorded.
    #[default]
    None,
    /// Positive signal (`feed.likePost`).
    Liked,
    /// Negative signal (`feed.dislikePost`).
    Disliked,
}

/// Server availability status for Telegram's personalized channel feed (`L836`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ChannelFeedAvailability {
    /// Server feed endpoints responded normally.
    #[default]
    Available,
    /// Server reported the feed unavailable for this account/region; local fallback shown.
    Unavailable(String),
}

/// Action toggling whether a channel is hidden from the feed (`feed.setChannelHidden`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedChannelVisibility {
    /// Hide this channel from the personalized feed.
    Hidden,
    /// Restore this channel to the personalized feed.
    Visible,
}

impl FeedChannelVisibility {
    /// Returns whether `hidden` should be `true` on `feed.setChannelHidden`.
    #[must_use]
    pub const fn is_hidden(self) -> bool {
        matches!(self, Self::Hidden)
    }
}

/// One post row displayed inside the personalized channel feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedPostEntry {
    /// Source broadcast channel.
    pub chat: ChatId,
    /// Resolved channel display title.
    pub channel_title: String,
    /// Telegram message ID inside the channel.
    pub msg_id: i32,
    /// Unix publish timestamp in seconds.
    pub date: i32,
    /// Post text excerpt.
    pub text: String,
    /// View counter, when reported.
    pub views: i32,
    /// Local like/dislike state.
    pub feedback: FeedPostFeedback,
}

/// One selectable topic category (`feed.interestCategory`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedInterestCategory {
    /// Telegram interest category ID.
    pub id: i32,
    /// Category title.
    pub title: String,
    /// Optional leading emoji.
    pub emoji: Option<String>,
    /// Whether this category is selected for the personalized feed.
    pub selected: bool,
}

/// One channel excluded from the feed (`feed.hiddenChannel`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HiddenFeedChannel {
    /// Hidden channel peer ID.
    pub chat: ChatId,
    /// Resolved channel display title.
    pub title: String,
    /// Unix timestamp when hidden.
    pub hidden_at: i32,
}

/// Complete client & UI snapshot slice for the personalized channel feed (`L836`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelFeedState {
    /// Whether the Channel Feed sheet is open.
    pub open: bool,
    /// True while feed items or settings are loading.
    pub loading: bool,
    /// Selected feed tab (`My Channels` vs `For You`).
    pub tab: ChannelFeedTab,
    /// Card density preference (`Compact` vs `Expanded`).
    pub density: ChannelFeedDensity,
    /// Whether archived channels are excluded from the feed.
    pub exclude_archive: bool,
    /// Server availability status (explicitly distinguishes unavailable servers).
    pub availability: ChannelFeedAvailability,
    /// Loaded feed posts.
    pub posts: Vec<FeedPostEntry>,
    /// Interest categories for tuning personalized recommendations.
    pub categories: Vec<FeedInterestCategory>,
    /// Channels hidden from the feed.
    pub hidden_channels: Vec<HiddenFeedChannel>,
    /// Transient status banner inside the feed modal.
    pub status_message: Option<String>,
    /// Last RPC error message, if any.
    pub error: Option<String>,
}
