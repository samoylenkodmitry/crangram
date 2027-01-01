//! Configurable archive behavior (`GlobalPrivacySettings`), timed mute snooze durations,
//! and exceptional unread mention surfacing in archived chats (`D04`).

use crate::ChatId;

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
    /// Mute notifications indefinitely (`mute_until = i32::MAX`).
    Forever,
}

impl From<crate::NotifyMutePreset> for SnoozeDuration {
    fn from(preset: crate::NotifyMutePreset) -> Self {
        use crate::NotifyMutePreset;
        match preset {
            NotifyMutePreset::Unmuted => Self::Off,
            NotifyMutePreset::OneHour => Self::OneHour,
            NotifyMutePreset::EightHours => Self::EightHours,
            NotifyMutePreset::TwoDays => Self::TwoDays,
            NotifyMutePreset::Forever => Self::Forever,
        }
    }
}

impl SnoozeDuration {
    /// Computes the Telegram `mute_until` Unix timestamp for this duration.
    #[must_use]
    pub const fn mute_until(self, now_secs: i32) -> i32 {
        match self {
            Self::Off => 0,
            Self::OneHour => now_secs.saturating_add(3_600),
            Self::EightHours => now_secs.saturating_add(28_800),
            Self::TwoDays => now_secs.saturating_add(172_800),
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
    let remaining = i64::from(mute_until) - i64::from(now_secs);
    if mute_until == i32::MAX || remaining >= 30 * 86_400 {
        return Some("Muted".into());
    }
    if remaining >= 86_400 {
        let days = (remaining + 43_200) / 86_400;
        return Some(format!("Snoozed {days}d"));
    }
    if remaining >= 3_600 {
        let hours = (remaining + 1_800) / 3_600;
        return Some(format!("Snoozed {hours}h"));
    }
    let mins = (remaining + 59) / 60;
    Some(format!("Snoozed {mins}m"))
}

/// Formats a compact snooze badge relative to the current platform clock (`cranpose_services`).
#[must_use]
pub fn format_snooze_label_now(mute_until: i32) -> Option<String> {
    format_snooze_label(mute_until, cranpose_services::unix_time_secs() as i32)
}
