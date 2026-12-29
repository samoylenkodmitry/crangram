//! Similar channel recommendations, community membership, and linked community navigation (`G11`).

use crate::ChatId;

/// Active tab inside the Similar Channels & Communities discovery modal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommunityDiscoveryTab {
    /// Similar channels for the inspected channel or global recommended channels.
    #[default]
    SimilarChannels,
    /// Joined Telegram communities and their linked channels/groups.
    Communities,
}

/// Desired dialog-list collapse state for a joined community.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommunityCollapseState {
    /// Show the community's chats expanded in the dialog list.
    Expanded,
    /// Collapse the community into a single folder-like row in the dialog list.
    Collapsed,
}

impl CommunityCollapseState {
    /// Returns whether this state represents a collapsed community row.
    #[must_use]
    pub const fn is_collapsed(self) -> bool {
        matches!(self, Self::Collapsed)
    }
}

/// One recommended public channel returned by `channels.getChannelRecommendations`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecommendedChannelSummary {
    /// Telegram channel ID.
    pub channel_id: i64,
    /// Cached access hash authorizing preview, open, and join calls.
    pub access_hash: i64,
    /// Public channel title.
    pub title: String,
    /// Optional public username without `@`.
    pub username: Option<String>,
    /// Subscriber count, when reported by Telegram.
    pub subscribers_count: Option<i32>,
    /// Whether Telegram verified this channel.
    pub verified: bool,
    /// Whether the logged-in user is currently a member (`!channel.left`).
    pub joined: bool,
    /// Linked community ID, when this channel belongs to a community.
    pub linked_community_id: Option<i64>,
}

/// Metadata summary for a Telegram community (`Chat::Community`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommunitySummary {
    /// Telegram community ID.
    pub community_id: i64,
    /// Access hash authorizing `channels.getFullChannel` and `communities.*` RPCs.
    pub access_hash: i64,
    /// Display title of the community.
    pub title: String,
    /// Whether the logged-in user created this community.
    pub creator: bool,
    /// Whether the logged-in user is currently a member (`!community.left`).
    pub joined: bool,
    /// Whether the community is collapsed in the main dialog list.
    pub collapsed_in_dialogs: bool,
    /// Whether the logged-in user holds creator or admin rights.
    pub can_manage: bool,
}

/// One channel, group, or bot linked inside a `CommunityFull`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommunityLinkedPeer {
    /// Target chat ID (`Channel`, `Group`, or `User`).
    pub chat_id: ChatId,
    /// Resolved title of the linked channel/group/bot.
    pub title: String,
    /// Optional public username without `@`.
    pub username: Option<String>,
    /// Subscriber or member count, when reported.
    pub subscribers_count: Option<i32>,
    /// Whether the linked peer is a broadcast channel.
    pub is_broadcast: bool,
    /// Whether non-members can preview message history (`CommunityPeer.can_view_history`).
    pub can_view_history: bool,
    /// Whether the peer is publicly visible in the community directory.
    pub visible: bool,
    /// Whether the logged-in user has already joined this linked peer.
    pub joined: bool,
}

/// Full detail view for an inspected community (`ChatFull::CommunityFull`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommunityDetailView {
    /// Base community metadata.
    pub community: CommunitySummary,
    /// Community description (`CommunityFull.about`).
    pub about: String,
    /// Administrator count, when reported.
    pub admins_count: Option<i32>,
    /// Kicked/banned member count, when reported.
    pub kicked_count: Option<i32>,
    /// Number of pending peer link requests for admins.
    pub pending_link_requests: i32,
    /// Linked channels, groups, and bots belonging to this community.
    pub linked_peers: Vec<CommunityLinkedPeer>,
    /// True while `channels.getFullChannel` is in flight.
    pub loading: bool,
    /// Optional load or membership error.
    pub error: Option<String>,
}

/// Pointer from an open Chat Info peer to its linked community (`Channel.linked_community_id` /
/// `User.linked_community_id`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedCommunityRef {
    /// Chat whose info drawer owns this link.
    pub for_chat: ChatId,
    /// Linked community ID.
    pub community_id: i64,
    /// Resolved community title when cached locally.
    pub title: Option<String>,
}

/// Complete snapshot slice for `G11` similar channels, joined communities, and linked community
/// navigation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommunityDiscoveryState {
    /// Whether the discovery & communities modal is open.
    pub open: bool,
    /// Currently selected tab (`SimilarChannels` or `Communities`).
    pub active_tab: CommunityDiscoveryTab,
    /// Source channel for similar-channel recommendations, or `None` for global discovery.
    pub source_channel: Option<ChatId>,
    /// Human-readable title of `source_channel` (or `"Recommended Channels"`).
    pub source_title: String,
    /// True while `channels.getChannelRecommendations` is in flight.
    pub recommendations_loading: bool,
    /// Optional error returned while loading recommendations.
    pub recommendations_error: Option<String>,
    /// Total recommendation count reported by Telegram (`messages.chatsSlice.count`).
    pub recommendations_total: Option<i32>,
    /// Decoded similar or recommended channels.
    pub recommendations: Vec<RecommendedChannelSummary>,
    /// True while `communities.getJoinedCommunities` is in flight.
    pub communities_loading: bool,
    /// Optional error returned while loading joined communities.
    pub communities_error: Option<String>,
    /// Communities the user has joined.
    pub joined_communities: Vec<CommunitySummary>,
    /// Currently inspected community detail panel, if open.
    pub active_community: Option<CommunityDetailView>,
    /// Channel or community ID whose join/leave/collapse mutation is currently in flight.
    pub busy_target_id: Option<i64>,
    /// Transient confirmation banner inside the modal.
    pub status_message: Option<String>,
    /// Linked community for the currently open Chat Info sheet, if that peer belongs to one.
    pub linked_community: Option<LinkedCommunityRef>,
}
