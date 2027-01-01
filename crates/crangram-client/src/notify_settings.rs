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

/// Device state for one account's saved alert sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingtoneDevice {
    /// Looking up a previously installed clip.
    Checking,
    /// Available from Telegram.
    Available,
    /// Receiving the original audio.
    Downloading,
    /// Converting and publishing the received audio.
    Installing,
    /// The host can play the clip across restarts.
    Ready(cranpose_services::NotificationClip),
    /// The transfer or conversion failed. The user can retry.
    Failed,
    /// This notification host lacks custom sound storage.
    Unsupported,
}

/// Disk operation executed off the Telegram and composition threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingtoneOperation {
    /// Find an existing file.
    Check,
    /// Decode a downloaded recording.
    Install(crate::SharedBytes),
    /// Remove the local copy of an unsaved recording.
    Remove,
}

/// The client publishes one job at a time and checks the returned job identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RingtoneJob {
    pub(crate) id: i64,
    pub(crate) serial: u64,
    /// Persistent account-specific handle.
    pub clip: cranpose_services::NotificationClip,
    /// Device operation for this version of the saved sounds.
    pub operation: RingtoneOperation,
}

/// Result of a host operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingtoneResult {
    /// The sound exists on this device.
    Ready,
    /// No local file exists.
    Absent,
    /// The notification host lacks custom sounds.
    Unsupported,
    /// A filesystem or decoder error occurred.
    Failed,
}

/// Uploaded Telegram custom notification sound / ringtone (`C10`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedRingtone {
    /// Telegram document ID used inside [`NotifySound::Ringtone`].
    pub id: i64,
    /// Telegram document access hash needed for `account.saveRingtone`.
    pub access_hash: i64,
    /// Current Telegram file reference bytes needed for `account.saveRingtone`.
    pub file_reference: Vec<u8>,
    /// Display title (audio metadata title or filename).
    pub title: String,
    /// Audio MIME type (e.g. `audio/mpeg`, `audio/ogg`).
    pub mime_type: String,
    /// Encoded file size in bytes.
    pub size: i64,
    /// Audio duration in milliseconds when provided by Telegram attributes.
    pub duration_ms: Option<u32>,
}

/// Whether to save or remove a custom notification sound (`account.saveRingtone`, `C10`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingtoneSaveAction {
    /// Keep or convert the document in the user's saved ringtones list (`unsave = false`).
    Save,
    /// Remove the ringtone from the user's saved ringtones list (`unsave = true`).
    Remove,
}

/// Action triggered directly from a delivered OS notification surface (`C10`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationQuickAction {
    /// Send a direct reply to the alerted message without switching chats or touching drafts.
    InlineReply(String),
    /// Mark the alerted message or topic as read and dismiss the notification.
    MarkRead,
    /// Mute the alerted chat or forum topic using a timed preset and dismiss the notification.
    Mute(NotifyMutePreset),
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

    /// Human-readable label resolving [`NotifySound::Ringtone`] against loaded saved ringtones.
    #[must_use]
    pub fn label_with_ringtones(&self, ringtones: &[SavedRingtone]) -> String {
        match self {
            Self::Ringtone(id) => ringtones
                .iter()
                .find(|r| r.id == *id)
                .map_or_else(|| "Custom tone".to_owned(), |r| r.title.clone()),
            _ => self.label(),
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
    /// Mute for the selected number of whole minutes.
    Custom(crate::MuteInterval),
    /// Mute indefinitely (`mute_until = i32::MAX`).
    Forever,
}

impl NotifyMutePreset {
    /// Converts this preset into Telegram's `mute_until` Unix timestamp.
    #[must_use]
    pub const fn mute_until(self, now_secs: i32) -> i32 {
        crate::SnoozeDuration::from_preset(self).mute_until(now_secs)
    }

    pub(crate) fn checked_until(self, now_secs: i32) -> Option<i32> {
        crate::SnoozeDuration::from(self).checked_until(now_secs)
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

/// Who triggers reaction or visible poll-vote notifications (`ReactionNotificationsFrom`, `L966`, `L462`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReactionAlertAudience {
    /// No alerts for this category (`None` in TL).
    Off,
    /// Only alerts from users in the account's contacts (`reactionNotificationsFromContacts`).
    Contacts,
    /// Alerts from any sender (`reactionNotificationsFromAll`).
    #[default]
    Everyone,
}

impl ReactionAlertAudience {
    /// All choices in display order.
    pub const ALL: [Self; 3] = [Self::Off, Self::Contacts, Self::Everyone];

    /// Human-readable label for Settings UI.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Contacts => "Contacts",
            Self::Everyone => "Everyone",
        }
    }

    /// Stable kebab-case slug for test tags.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Contacts => "contacts",
            Self::Everyone => "everyone",
        }
    }
}

/// Account-wide reaction and visible poll-vote notification preferences (`ReactionsNotifySettings`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionsNotifyConfig {
    /// Sender filter for message reaction alerts (`messages_notify_from`).
    pub messages: ReactionAlertAudience,
    /// Sender filter for story reaction alerts (`stories_notify_from`).
    pub stories: ReactionAlertAudience,
    /// Sender filter for visible (non-anonymous) poll vote creator alerts (`poll_votes_notify_from`).
    pub poll_votes: ReactionAlertAudience,
    /// Notification sound used for reaction & poll-vote alerts.
    pub sound: NotifySound,
    /// Whether alert previews are shown.
    pub show_previews: bool,
}

impl Default for ReactionsNotifyConfig {
    fn default() -> Self {
        Self {
            messages: ReactionAlertAudience::Everyone,
            stories: ReactionAlertAudience::Everyone,
            poll_votes: ReactionAlertAudience::Everyone,
            sound: NotifySound::Default,
            show_previews: true,
        }
    }
}

/// Telegram's optional ringtone limits for the current session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingtoneLimits {
    /// File size after Telegram converts an uploaded sound.
    pub bytes: Option<u32>,
    /// Maximum clip duration in seconds.
    pub seconds: Option<u32>,
    /// Number of saved sounds allowed.
    pub count: Option<u32>,
}

/// Explicit topic preferences. An absent field inherits the group preference.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TopicAlerts {
    /// Preview text on this topic's notifications.
    pub show_previews: Option<bool>,
    /// The topic sound, including an explicit silent selection.
    pub sound: Option<NotifySound>,
    pub(crate) silent: Option<bool>,
    pub(crate) stories_muted: Option<bool>,
    pub(crate) stories_hide_sender: Option<bool>,
    pub(crate) stories_sound: Option<NotifySound>,
}

/// Complete notification defaults, per-chat override, and exception state (`C09`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotifySettingsState {
    /// Non-default forum preferences, separate from timed mute deadlines.
    pub topic_alerts: std::sync::Arc<std::collections::HashMap<(ChatId, i32), TopicAlerts>>,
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
    /// Chat whose per-chat notification exception reset is currently in flight, if any.
    pub exception_reset_busy: Option<ChatId>,
    /// Whether `account.getSavedRingtones` has completed at least once.
    pub ringtones_loaded: bool,
    /// Whether `account.getSavedRingtones` is currently in flight.
    pub ringtones_loading: bool,
    /// Whether a custom notification sound upload (`account.uploadRingtone`) is in flight.
    pub ringtones_uploading: bool,
    /// Ringtone document ID whose `account.saveRingtone` mutation is in flight, if any.
    pub ringtone_busy_id: Option<i64>,
    /// Saved custom notification sounds returned by Telegram (`C10`).
    pub ringtones: Vec<SavedRingtone>,
    /// Server-provided limits for saved sounds.
    pub ringtone_limits: Option<RingtoneLimits>,
    /// Local availability by Telegram document ID.
    pub device_ringtones: std::collections::BTreeMap<i64, RingtoneDevice>,
    /// The next operation for the repository IO dispatcher.
    pub ringtone_job: Option<RingtoneJob>,
    /// Whether `account.getReactionsNotifySettings` has completed at least once (`L966`, `L462`).
    pub reactions_loaded: bool,
    /// Whether `account.getReactionsNotifySettings` is currently in flight.
    pub reactions_loading: bool,
    /// Whether `account.setReactionsNotifySettings` is awaiting confirmation.
    pub reactions_busy: bool,
    /// Authoritative reaction and visible poll-vote notification preferences.
    pub reactions: ReactionsNotifyConfig,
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
