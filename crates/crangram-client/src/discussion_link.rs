//! Administrator controls for the group that hosts a broadcast channel's comments.

use std::sync::Arc;

use crate::ChatId;

/// A peer returned by Telegram for the current discussion link or group picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussionPeerSummary {
    /// A basic group, supergroup or broadcast channel.
    pub chat: ChatId,
    /// Telegram's title for the peer.
    pub title: String,
    /// Public handle, if available.
    pub username: Option<String>,
}

/// Changes that require a distinct confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscussionChange {
    /// Convert the chosen basic group, then review the new supergroup separately.
    Upgrade,
    /// Connect a supergroup with visible history.
    Link,
    /// Make previous messages visible to new members before connecting.
    RevealHistoryAndLink,
    /// Remove the existing connection from either side.
    Unlink,
}

/// One operation and the exact peer shown in its confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussionReview {
    /// Peer affected by the change.
    pub peer: DiscussionPeerSummary,
    /// Change requested by the administrator.
    pub change: DiscussionChange,
}

/// Modal shown over chat settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DiscussionPanel {
    /// No modal is visible.
    #[default]
    Closed,
    /// Telegram is loading the groups or checking a group's history setting.
    Loading,
    /// Eligible groups, without private access hashes.
    Groups(Arc<[DiscussionPeerSummary]>),
    /// No mutation runs until the administrator confirms this review.
    Review(DiscussionReview),
    /// A confirmed edit is awaiting Telegram's response.
    Saving,
    /// An operation failed. Reopening retrieves current group eligibility.
    Failed(String),
}

/// Discussion settings available to an administrator.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscussionSettings {
    /// The linked peer confirmed by Telegram, if any.
    pub linked: Option<DiscussionPeerSummary>,
    /// The state of the picker or confirmation.
    pub panel: DiscussionPanel,
}

/// An administrator's intent in the discussion section of chat settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscussionSettingAction {
    /// Fetch groups or review the existing connection.
    Open,
    /// Inspect a group in the last list returned by Telegram.
    Choose(ChatId),
    /// Confirm the operation displayed for this peer.
    Confirm(DiscussionReview),
    /// Cancel a lookup or dismiss an unconfirmed change.
    Cancel,
}
