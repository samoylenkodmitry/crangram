//! Telegram's account lifetime, independent of device logout or per-chat timers.

/// A positive number of days encoded in Telegram's accountDaysTTL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InactivityDays(i32);

impl InactivityDays {
    /// Telegram decides which positive periods this account may choose.
    #[must_use]
    pub fn new(days: i32) -> Option<Self> {
        (days > 0).then_some(Self(days))
    }

    /// Whole days without any account activity.
    #[must_use]
    pub const fn days(self) -> i32 {
        self.0
    }
}

/// Server confirmation state of the account inactivity setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountInactivity {
    /// The user has not opened the setting.
    #[default]
    Idle,
    /// A refresh is in progress.
    Loading,
    /// The most recent value returned by Telegram.
    Current(InactivityDays),
    /// A confirmed change is awaiting acknowledgement.
    Saving,
    /// Telegram accepted this new period.
    Updated(InactivityDays),
    /// Telegram rejected the requested number of days. The previous value remains.
    InvalidPeriod(InactivityDays),
    /// The client needs a fresh read before another change.
    Unavailable,
    /// A disconnect or an ambiguous response interrupted a write.
    Unconfirmed,
}

impl AccountInactivity {
    /// Latest confirmed period if a change can be requested.
    #[must_use]
    pub const fn period(self) -> Option<InactivityDays> {
        match self {
            Self::Current(d) | Self::Updated(d) | Self::InvalidPeriod(d) => Some(d),
            _ => None,
        }
    }
}
