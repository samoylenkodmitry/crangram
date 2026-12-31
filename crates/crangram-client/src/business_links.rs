//! Chat links published by the signed-in business account.
use std::sync::Arc;

/// An existing business link returned by Telegram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusinessLink {
    /// Address supplied by Telegram for sharing.
    pub url: String,
    /// Account owner's private title.
    pub title: Option<String>,
    /// Message suggested to the visitor.
    pub message: String,
    /// Number of resolutions reported by Telegram.
    pub views: u32,
}

/// A confirmed change to a selected business chat link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BusinessLinkChange {
    /// Replace the private label and suggested message.
    Edit {
        /// Owner's private name for this link.
        title: String,
        /// Formatted prefill for visitors.
        message: String,
    },
    /// Revoke the selected link after confirmation.
    Delete,
}

/// State of an explicit request in the business links settings page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BusinessLinkStatus {
    /// No list request yet for this account.
    #[default]
    Unloaded,
    /// Requesting current links and view counts.
    Loading,
    /// The list is ready.
    Ready,
    /// Waiting for a new server-generated URL.
    Creating,
    /// Waiting for the server to change an existing link.
    Updating,
    /// Telegram confirmed the new link.
    Created,
    /// The account needs a subscription to use this feature.
    SubscriptionRequired,
    /// No current response. Refresh before submitting any new link.
    RefreshRequired,
}

/// The account-scoped list and its current operation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusinessLinks {
    /// Telegram supplies the complete list.
    pub entries: Arc<[BusinessLink]>,
    /// Current operation or last result.
    pub status: BusinessLinkStatus,
}
