//! Configurable archive behavior (`GlobalPrivacySettings`), timed mute snooze durations,
//! and exceptional unread mention surfacing in archived chats (`D04`).

use crate::ChatId;

/// A whole-minute mute that fits in Telegram's finite timestamp range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MuteInterval(i32);

impl MuteInterval {
    /// Accepts only positive intervals that can end before the permanent mute marker.
    #[must_use]
    pub fn from_minutes(minutes: u32) -> Option<Self> {
        let seconds = i32::try_from(minutes.checked_mul(60)?).ok()?;
        let interval = Self(seconds);
        interval.deadline(cranpose_services::unix_time_secs() as i32)?;
        Some(interval)
    }

    /// Duration in whole minutes.
    #[must_use]
    pub const fn minutes(self) -> u32 {
        (self.0 / 60) as u32
    }

    fn deadline(self, now: i32) -> Option<i32> {
        now.checked_add(self.0)
            .filter(|&until| until > now && until < i32::MAX)
    }
}

/// Timed mute / snooze preset for a chat (`account.updateNotifySettings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnoozeDuration {
    /// Unmute notifications immediately (`mute_until = 0`).
    Off,
    /// Snooze notifications for 1 hour.
    OneHour,
    /// Snooze notifications for 8 hours.
    EightHours,
    /// Snooze notifications for 2 days.
    TwoDays,
    /// Mute for the interval chosen in the duration editor.
    Custom(MuteInterval),
    /// Mute notifications indefinitely (`mute_until = i32::MAX`).
    Forever,
}

impl From<crate::NotifyMutePreset> for SnoozeDuration {
    fn from(preset: crate::NotifyMutePreset) -> Self {
        Self::from_preset(preset)
    }
}

impl SnoozeDuration {
    pub(crate) const fn from_preset(preset: crate::NotifyMutePreset) -> Self {
        use crate::NotifyMutePreset;
        match preset {
            NotifyMutePreset::Unmuted => Self::Off,
            NotifyMutePreset::OneHour => Self::OneHour,
            NotifyMutePreset::EightHours => Self::EightHours,
            NotifyMutePreset::TwoDays => Self::TwoDays,
            NotifyMutePreset::Custom(interval) => Self::Custom(interval),
            NotifyMutePreset::Forever => Self::Forever,
        }
    }

    // The last representable end time can move out of range before dispatch.
    pub(crate) fn checked_until(self, now_secs: i32) -> Option<i32> {
        match self {
            Self::Custom(interval) => interval.deadline(now_secs),
            Self::Forever => Some(i32::MAX),
            _ => Some(self.mute_until(now_secs)).filter(|&until| until < i32::MAX),
        }
    }

    /// Computes the Telegram `mute_until` Unix timestamp for this duration.
    #[must_use]
    pub const fn mute_until(self, now_secs: i32) -> i32 {
        match self {
            Self::Off => 0,
            Self::OneHour => now_secs.saturating_add(3_600),
            Self::EightHours => now_secs.saturating_add(28_800),
            Self::TwoDays => now_secs.saturating_add(172_800),
            Self::Custom(interval) => now_secs.saturating_add(interval.0),
            Self::Forever => i32::MAX,
        }
    }

    /// Short human-readable label for menus and status confirmations.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Unmute",
            Self::OneHour => "Mute 1h",
            Self::EightHours => "Mute 8h",
            Self::TwoDays => "Mute 2d",
            Self::Custom(_) => "Custom duration",
            Self::Forever => "Mute Forever",
        }
    }
}

/// Configurable archive and read-receipt privacy toggles stored in Telegram `GlobalPrivacySettings`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArchiveBehaviorPatch {
    /// Automatically archive and mute incoming chats from non-contacts.
    pub archive_and_mute_new_noncontact_peers: bool,
    /// Keep unmuted chats in the Archive folder when new messages arrive.
    pub keep_archived_unmuted: bool,
    /// Keep archived chats inside custom chat folders.
    pub keep_archived_folders: bool,
    /// When `Some`, updates `GlobalPrivacySettings.hide_read_marks` to hide exact read timestamps
    /// in private chats independently of Last Seen visibility.
    pub hide_read_marks: Option<bool>,
}

/// Server-backed archive and global privacy settings state exposed to Settings UI (`D04`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArchiveSettingsState {
    /// Whether Telegram has returned authoritative `GlobalPrivacySettings`.
    /// Updates are blocked until `loaded` is true so untouched privacy fields are never overwritten.
    pub loaded: bool,
    /// Whether `account.getGlobalPrivacySettings` is currently in flight.
    pub loading: bool,
    /// Whether `account.setGlobalPrivacySettings` is currently awaiting confirmation.
    pub busy: bool,
    /// Latest validation or RPC error message, if any.
    pub error: Option<String>,
    /// Latest confirmed status message, if any.
    pub status_message: Option<String>,
    /// Automatically archive and mute new chats from non-contacts.
    pub archive_and_mute_new_noncontact_peers: bool,
    /// Keep unmuted chats in Archive when new messages arrive.
    pub keep_archived_unmuted: bool,
    /// Keep archived chats in custom folders.
    pub keep_archived_folders: bool,
    /// Hide exact message read times in private chats (`GlobalPrivacySettings.hide_read_marks`).
    pub hide_read_marks: bool,
}

/// Exceptional unread mention summary surfaced from an archived chat (`D04`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivedMentionSummary {
    /// Archived chat containing unread mentions.
    pub chat: ChatId,
    /// Chat display title.
    pub title: String,
    /// Number of unread mentions in this archived chat.
    pub unread_mentions_count: u32,
    /// Timestamp of latest message for descending display order.
    pub last_date: i32,
}

/// Active mute/snooze deadline entry for a chat (`mute_until > now`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogSnoozeDeadline {
    /// Target chat.
    pub chat: ChatId,
    /// Unix timestamp in seconds when mute expires (`i32::MAX` = forever).
    pub mute_until: i32,
}

/// Formats a compact human-readable snooze badge for a chat deadline.
#[must_use]
pub fn format_snooze_label(mute_until: i32, now_secs: i32) -> Option<String> {
    if mute_until <= now_secs {
        return None;
    }
    if mute_until == i32::MAX {
        return Some("Muted".into());
    }
    use std::fmt::Write;
    let minutes = (i64::from(mute_until) - i64::from(now_secs) + 59) / 60;
    let mut label = String::from("Snoozed");
    for (value, unit) in [
        (minutes / 1440, 'd'),
        (minutes / 60 % 24, 'h'),
        (minutes % 60, 'm'),
    ] {
        if value > 0 {
            let _ = write!(label, " {value}{unit}");
        }
    }
    Some(label)
}

/// Formats a compact snooze badge relative to the current platform clock (`cranpose_services`).
#[must_use]
pub fn format_snooze_label_now(mute_until: i32) -> Option<String> {
    format_snooze_label(mute_until, cranpose_services::unix_time_secs() as i32)
}
