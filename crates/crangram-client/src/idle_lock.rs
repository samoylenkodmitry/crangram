//! The inactivity preference is local to this installation, like the passcode.
use std::time::Duration;

/// How long the owner may leave an unlocked app idle in the foreground.
/// Losing focus still locks the app immediately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IdleLock {
    /// Keep manual and background locking only.
    #[default]
    Off,
    /// Lock after one minute.
    Minute,
    /// Lock after five minutes.
    FiveMinutes,
    /// Lock after one hour.
    Hour,
    /// Lock after five hours.
    FiveHours,
}

impl IdleLock {
    /// The delay from the last interaction or unlock, if enabled.
    pub const fn timeout(self) -> Option<Duration> {
        let minutes = match self {
            Self::Off => return None,
            Self::Minute => 1,
            Self::FiveMinutes => 5,
            Self::Hour => 60,
            Self::FiveHours => 5 * 60,
        };
        Some(Duration::from_secs(minutes * 60))
    }
}
