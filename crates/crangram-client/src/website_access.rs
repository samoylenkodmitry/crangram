//! Websites connected through Telegram Login are independent of device sessions.

/// Identifies a single authorization, even when multiple logins share a domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WebsiteId(pub i64);

/// A login made with Telegram on an external website.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Website {
    /// Opaque identifier returned by Telegram.
    pub id: WebsiteId,
    /// Website where the user granted access.
    pub domain: String,
    /// Display name of the bot associated with this login, when available.
    pub bot: Option<String>,
    /// Browser used at sign-in.
    pub browser: String,
    /// Operating system used at sign-in.
    pub platform: String,
    /// Last region reported by Telegram.
    pub region: String,
    /// Last address reported by Telegram.
    pub ip: String,
    /// Time when this access was granted, in Unix seconds.
    pub created: i32,
    /// Last activity in Unix seconds.
    pub active: i32,
}

/// Scope of an explicit request to disconnect websites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebsiteRevocation {
    /// Disconnect a single login.
    One(WebsiteId),
    /// Disconnect all websites on this account.
    All,
}

/// Telegram request state for connected websites.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WebsiteStatus {
    /// No list has been requested.
    #[default]
    Idle,
    /// Retrieving the authorized websites.
    Loading,
    /// Telegram returned the latest list.
    Ready,
    /// Waiting for Telegram to confirm disconnection.
    Revoking(WebsiteRevocation),
    /// The last refresh failed. Previously loaded websites remain visible.
    LoadFailed,
    /// Telegram did not confirm disconnection.
    RevokeFailed,
}

impl WebsiteStatus {
    /// A request is awaiting a reply.
    #[must_use]
    pub fn busy(self) -> bool {
        matches!(self, Self::Loading | Self::Revoking(_))
    }
}

/// Most recent confirmed list of website logins for this account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebsiteAccess {
    /// Authorizations ordered by last activity.
    pub sites: Vec<Website>,
    /// Progress or outcome of the last request.
    pub status: WebsiteStatus,
}
