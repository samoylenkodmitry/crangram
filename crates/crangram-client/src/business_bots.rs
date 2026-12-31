//! Business bot permissions shown to the account owner.
use std::sync::Arc;

/// One business connection. Access hashes stay in the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusinessBot {
    /// Telegram bot user ID.
    pub id: i64,
    /// Display name or public username.
    pub name: String,
    /// Recipient rule with named inclusions and exceptions.
    pub audience: String,
    /// Additional actions allowed by the account owner.
    pub permissions: Vec<&'static str>,
    /// Whether the bot can be addressed for revocation.
    pub can_disconnect: bool,
}

/// Outcome of an account connection request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BusinessBotsStatus {
    /// Settings has not requested the list yet.
    #[default]
    Unloaded,
    /// Telegram is checking current connections.
    Loading,
    /// The owner can inspect or revoke an existing connection.
    Ready,
    /// Telegram has not confirmed the revocation.
    Disconnecting,
    /// The last response was missing or invalid. Fetch a new list before any change.
    RefreshRequired,
}

/// Snapshot of bot access to this account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusinessBots {
    /// Revision of the list on which a confirmation depends.
    pub revision: u64,
    /// Current list or removal operation.
    pub status: BusinessBotsStatus,
    /// Last complete list returned by Telegram.
    pub entries: Arc<Vec<BusinessBot>>,
}
