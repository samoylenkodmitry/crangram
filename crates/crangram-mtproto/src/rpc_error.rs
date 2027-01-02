//! Typed Telegram TL `rpc_error` wrapper and classification helpers.

use core::fmt;

use crate::dc::DcId;

const MIGRATE_PREFIXES: &[&str] = &[
    "PHONE_MIGRATE_",
    "USER_MIGRATE_",
    "NETWORK_MIGRATE_",
    "FILE_MIGRATE_",
    "STATS_MIGRATE_",
];

/// Decoded Telegram `rpc_error` payload with typed inspection helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcErrorInfo {
    /// Numeric error code (for example `303`, `400`, `401`, `420`).
    pub code: i32,
    /// Telegram uppercase error identifier (for example `FLOOD_WAIT_42` or `PHONE_MIGRATE_2`).
    pub message: String,
}

impl RpcErrorInfo {
    /// Extracts the wait duration in seconds from `FLOOD_WAIT_<N>` or `FLOOD_PREMIUM_WAIT_<N>`.
    #[must_use]
    pub fn flood_wait_secs(&self) -> Option<u32> {
        let suffix = self
            .message
            .strip_prefix("FLOOD_WAIT_")
            .or_else(|| self.message.strip_prefix("FLOOD_PREMIUM_WAIT_"))?;
        suffix.parse::<u32>().ok()
    }

    /// A personal send delay for the target group. This is independent of account flood limits.
    #[must_use]
    pub fn slow_mode_wait_secs(&self) -> Option<u32> {
        self.message
            .strip_prefix("SLOWMODE_WAIT_")?
            .parse::<u32>()
            .ok()
            .filter(|&n| n > 0)
    }

    /// Extracts the target data center from `*_MIGRATE_<N>` redirection errors.
    #[must_use]
    pub fn migrate_dc(&self) -> Option<DcId> {
        MIGRATE_PREFIXES.iter().find_map(|prefix| {
            let suffix = self.message.strip_prefix(prefix)?;
            let raw = suffix.parse::<i16>().ok()?;
            DcId::new(raw)
        })
    }

    /// Returns `true` when the error indicates the authorization key or session is no longer valid.
    #[must_use]
    pub fn is_auth_key_invalid(&self) -> bool {
        matches!(
            self.message.as_str(),
            "AUTH_KEY_UNREGISTERED"
                | "AUTH_KEY_INVALID"
                | "SESSION_REVOKED"
                | "SESSION_EXPIRED"
                | "USER_DEACTIVATED"
        )
    }

    /// Returns `true` when two-factor SRP password verification is required.
    #[must_use]
    pub fn is_password_needed(&self) -> bool {
        self.message == "SESSION_PASSWORD_NEEDED"
    }
}

impl fmt::Display for RpcErrorInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RPC error {}: {}", self.code, self.message)
    }
}
