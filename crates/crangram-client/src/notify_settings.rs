//! Notification category defaults (private chats, groups, channels, stories),
//! per-chat notification overrides, sounds, preview choices, and exceptions (`C09`).

use crate::ChatId;

/// Account-wide notification category (`InputNotifyUsers`, `InputNotifyChats`, `InputNotifyBroadcasts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotifyCategory {
    /// Direct messages / private chats (`InputNotifyUsers`).
    Users,
    /// Basic groups and supergroups (`InputNotifyChats`).
    Chats,
    /// Broadcast channels (`InputNotifyBroadcasts`).
    Broadcasts,
}

impl NotifyCategory {
    /// All three notification categories in display order.
    pub const ALL: [Self; 3] = [Self::Users, Self::Chats, Self::Broadcasts];

    /// Human-readable label for Settings UI.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Users => "Private Chats",
            Self::Chats => "Groups",
            Self::Broadcasts => "Channels",
        }
    }

    /// Stable kebab-case identifier for test tags and diagnostics.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Users => "users",
            Self::Chats => "chats",
            Self::Broadcasts => "broadcasts",
        }
    }
}

/// Target of a notification settings read or write operation (`C09`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotifyTarget {
    /// Account-wide category default.
    Category(NotifyCategory),
    /// Per-chat notification override.
    Peer(ChatId),
}

/// Notification sound choice (`NotificationSound`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NotifySound {
    /// Platform/Telegram default sound (`notificationSoundDefault`).
    #[default]
    Default,
    /// No alert sound (`notificationSoundNone`).
    None,
    /// Platform-local named alert sound (`notificationSoundLocal`).
    Local {
        /// Sound display title.
        title: String,
        /// Sound identifier payload.
        data: String,
    },
    /// Uploaded Telegram ringtone document ID (`notificationSoundRingtone`).
    Ringtone(i64),
}

impl NotifySound {
    /// Human-readable label for UI summaries.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Default => "Default".to_owned(),
            Self::None => "Silent".to_owned(),
            Self::Local { title, .. } if !title.trim().is_empty() => title.clone(),
            Self::Local { .. } => "Local tone".to_owned(),
            Self::Ringtone(_) => "Custom tone".to_owned(),
        }
    }
}

/// Timed mute preset for notification category defaults or per-chat overrides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyMutePreset {
    /// Unmute immediately (`mute_until = 0`).
    Unmuted,
    /// Mute for 1 hour.
    OneHour,
    /// Mute for 8 hours.
    EightHours,
    /// Mute for 2 days.
    TwoDays,
    /// Mute indefinitely (`mute_until = i32::MAX`).
    Forever,
}

impl NotifyMutePreset {
    /// Converts this preset into Telegram's `mute_until` Unix timestamp.
    #[must_use]
    pub const fn mute_until(self, now_secs: i32) -> i32 {
        match self {
            Self::Unmuted => 0,
            Self::OneHour => now_secs.saturating_add(3_600),
            Self::EightHours => now_secs.saturating_add(28_800),
            Self::TwoDays => now_secs.saturating_add(172_800),
            Self::Forever => i32::MAX,
        }
    }
}

/// Resolved notification configuration for a category default or specific chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerNotifyConfig {
    /// Show message text previews inside notifications.
    pub show_previews: bool,
    /// Deliver notifications silently (no sound/vibration).
    pub silent: bool,
    /// Unix timestamp until which notifications are muted (`0` = unmuted, `i32::MAX` = forever).
    pub mute_until: i32,
    /// Selected alert sound for messages.
    pub sound: NotifySound,
    /// Mute story notifications for this category/peer.
    pub stories_muted: bool,
    /// Hide sender names in story notifications.
    pub stories_hide_sender: bool,
    /// Selected alert sound for stories.
    pub stories_sound: NotifySound,
}

impl Default for PeerNotifyConfig {
    fn default() -> Self {
        Self {
            show_previews: true,
            silent: false,
            mute_until: 0,
            sound: NotifySound::Default,
            stories_muted: false,
            stories_hide_sender: false,
            stories_sound: NotifySound::Default,
        }
    }
}

impl PeerNotifyConfig {
    /// Whether notifications are muted at `now_secs`.
    #[must_use]
    pub const fn is_muted(&self, now_secs: i32) -> bool {
        self.mute_until > now_secs
    }
}

/// Partial update patch applied onto a loaded [`PeerNotifyConfig`] while preserving untouched server fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotifySettingsPatch {
    /// Optional message preview visibility override.
    pub show_previews: Option<bool>,
    /// Optional silent delivery override.
    pub silent: Option<bool>,
    /// Optional timed mute preset override.
    pub mute_preset: Option<NotifyMutePreset>,
    /// Optional message sound override.
    pub sound: Option<NotifySound>,
    /// Optional story mute override.
    pub stories_muted: Option<bool>,
    /// Optional story hide-sender override.
    pub stories_hide_sender: Option<bool>,
    /// Optional story sound override.
    pub stories_sound: Option<NotifySound>,
}

/// Load/save state for one notification settings target (category or open chat).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotifySettingsSlot {
    /// Whether Telegram has returned authoritative settings for this target.
    pub loaded: bool,
    /// Whether `account.getNotifySettings` is currently in flight.
    pub loading: bool,
    /// Whether `account.updateNotifySettings` is awaiting server confirmation.
    pub busy: bool,
    /// Authoritative configuration values once `loaded == true`.
    pub config: PeerNotifyConfig,
}

/// One per-chat notification exception returned by `account.getNotifyExceptions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotifyExceptionEntry {
    /// Chat with custom notification settings.
    pub chat: ChatId,
    /// Resolved chat display title.
    pub title: String,
    /// Custom notification configuration for this chat.
    pub config: PeerNotifyConfig,
}

/// Complete notification defaults, per-chat override, and exception state (`C09`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotifySettingsState {
    /// Default settings for private chats (`InputNotifyUsers`).
    pub users: NotifySettingsSlot,
    /// Default settings for groups (`InputNotifyChats`).
    pub chats: NotifySettingsSlot,
    /// Default settings for broadcast channels (`InputNotifyBroadcasts`).
    pub broadcasts: NotifySettingsSlot,
    /// Currently open per-chat notification settings target, if any.
    pub peer_target: Option<ChatId>,
    /// Per-chat notification settings slot for `peer_target`.
    pub peer: NotifySettingsSlot,
    /// Whether `account.resetNotifySettings` is awaiting confirmation.
    pub resetting: bool,
    /// Active category whose custom exceptions are shown, if loaded/loading.
    pub exceptions_category: Option<NotifyCategory>,
    /// Whether `account.getNotifyExceptions` is in flight.
    pub exceptions_loading: bool,
    /// Custom per-chat notification exceptions for `exceptions_category`.
    pub exceptions: Vec<NotifyExceptionEntry>,
    /// Latest validation or RPC error message.
    pub error: Option<String>,
    /// Latest confirmed status message.
    pub status_message: Option<String>,
}

impl NotifySettingsState {
    /// Returns the slot for a category default.
    #[must_use]
    pub const fn category(&self, category: NotifyCategory) -> &NotifySettingsSlot {
        match category {
            NotifyCategory::Users => &self.users,
            NotifyCategory::Chats => &self.chats,
            NotifyCategory::Broadcasts => &self.broadcasts,
        }
    }

    /// Returns a mutable reference to the slot for a category default.
    pub const fn category_mut(&mut self, category: NotifyCategory) -> &mut NotifySettingsSlot {
        match category {
            NotifyCategory::Users => &mut self.users,
            NotifyCategory::Chats => &mut self.chats,
            NotifyCategory::Broadcasts => &mut self.broadcasts,
        }
    }
}
