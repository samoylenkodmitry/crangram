//! Calendar days use the same UTC boundaries as the chat timeline.

const DAY: i64 = 24 * 60 * 60;

/// A UTC day that Telegram can address with an exclusive upper timestamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryDay(i32);

impl HistoryDay {
    /// Finds the history day of a UTC timestamp.
    #[must_use]
    pub fn from_unix_seconds(seconds: i64) -> Option<Self> {
        Self::from_unix_days(seconds.div_euclid(DAY))
    }

    /// Builds a day from a calendar selection. The upper bound must fit a TL date.
    #[must_use]
    pub fn from_unix_days(days: i64) -> Option<Self> {
        let end = days.checked_add(1)?.checked_mul(DAY)?;
        let end = i32::try_from(end).ok()?;
        (end > 0).then_some(Self(end))
    }

    /// Number of days since the Unix epoch.
    #[must_use]
    pub const fn unix_days(self) -> i64 {
        self.0 as i64 / DAY - 1
    }

    pub(crate) fn after(self) -> i32 {
        // Telegram treats min_date as exclusive. Include midnight itself.
        (self.0 - DAY as i32 - 1).max(0)
    }

    pub(crate) const fn before(self) -> i32 {
        self.0
    }

    pub(crate) const fn contains(self, date: i32) -> bool {
        (date as i64).div_euclid(DAY) == self.unix_days()
    }
}
