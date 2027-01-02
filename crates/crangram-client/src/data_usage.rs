//! Automatic media download rules per network profile (Wi-Fi, Cellular, Roaming)
//! and persisted local data usage totals with explicit reset (`M13`).

use std::collections::BTreeMap;

use crate::ChatId;

/// Network class selecting which automatic download rules apply.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum NetworkKind {
    /// Wi-Fi or wired desktop connection (maps to Telegram's `high` preset).
    #[default]
    WiFi,
    /// Cellular / mobile data connection (maps to Telegram's `medium` preset).
    Cellular,
    /// Roaming / low-data connection (maps to Telegram's `low` preset).
    Roaming,
}

impl NetworkKind {
    /// Display label shown in Settings.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WiFi => "Wi-Fi",
            Self::Cellular => "Cellular",
            Self::Roaming => "Roaming",
        }
    }
}

/// State of a local profile that Telegram has yet to confirm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadRuleSync {
    /// Send when the connection is ready.
    Queued,
    /// Telegram rejected the update. Wait for explicit user action.
    Retry,
}

/// Media category for automatic download gating and data usage accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaUsageKind {
    /// Photos and profile avatars.
    Photos,
    /// Videos, GIFs, and video notes.
    Videos,
    /// Audio files and voice messages.
    AudioVoice,
    /// General files and documents.
    Files,
    /// Other media and metadata traffic.
    Other,
}

/// Transfer direction recorded in [`DataUsageTotals`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferDirection {
    /// Bytes downloaded from Telegram servers.
    Received,
    /// Bytes uploaded to Telegram servers.
    Sent,
}

/// Preset photo auto-download size limits in bytes (`0` = disabled).
pub const PHOTO_LIMIT_PRESETS: &[(i32, &str)] = &[
    (0, "Off"),
    (1_048_576, "1 MB"),
    (5_242_880, "5 MB"),
    (10_485_760, "10 MB"),
];

/// Preset video auto-download size limits in bytes (`0` = disabled).
pub const VIDEO_LIMIT_PRESETS: &[(i64, &str)] = &[
    (0, "Off"),
    (2_621_440, "2.5 MB"),
    (15_728_640, "15 MB"),
    (52_428_800, "50 MB"),
];

/// Preset file auto-download size limits in bytes (`0` = disabled).
pub const FILE_LIMIT_PRESETS: &[(i64, &str)] = &[
    (0, "Off"),
    (1_048_576, "1 MB"),
    (10_485_760, "10 MB"),
    (20_971_520, "20 MB"),
];

/// Automatic download limits and preload toggles for one [`NetworkKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoDownloadRuleSet {
    /// Master switch disabling all automatic downloads on this network when `true`.
    pub disabled: bool,
    /// Maximum photo size in bytes (`0` disables photo auto-download).
    pub photo_size_max: i32,
    /// Maximum video size in bytes (`0` disables video auto-download).
    pub video_size_max: i64,
    /// Maximum general file size in bytes (`0` disables file auto-download).
    pub file_size_max: i64,
    /// Preload header chunks of large videos for faster playback start.
    pub video_preload_large: bool,
    /// Preload the next audio/voice message in sequence.
    pub audio_preload_next: bool,
    /// Preload Telegram Stories media.
    pub stories_preload: bool,
    /// Reduce VoIP call bitrate on this network.
    pub phonecalls_less_data: bool,
}

impl AutoDownloadRuleSet {
    /// Default rules for Wi-Fi / wired desktop connections.
    #[must_use]
    pub const fn default_wifi() -> Self {
        Self {
            disabled: false,
            photo_size_max: 10_485_760,
            video_size_max: 52_428_800,
            file_size_max: 20_971_520,
            video_preload_large: true,
            audio_preload_next: true,
            stories_preload: true,
            phonecalls_less_data: false,
        }
    }

    /// Default rules for cellular connections.
    #[must_use]
    pub const fn default_cellular() -> Self {
        Self {
            disabled: false,
            photo_size_max: 5_242_880,
            video_size_max: 15_728_640,
            file_size_max: 1_048_576,
            video_preload_large: false,
            audio_preload_next: true,
            stories_preload: false,
            phonecalls_less_data: false,
        }
    }

    /// Default rules for roaming / low-data connections.
    #[must_use]
    pub const fn default_roaming() -> Self {
        Self {
            disabled: false,
            photo_size_max: 1_048_576,
            video_size_max: 0,
            file_size_max: 0,
            video_preload_large: false,
            audio_preload_next: false,
            stories_preload: false,
            phonecalls_less_data: true,
        }
    }

    /// Returns whether media of `kind` and `size_bytes` is allowed to auto-download.
    #[must_use]
    pub fn allows_auto_download(&self, kind: MediaUsageKind, size_bytes: u64) -> bool {
        if self.disabled {
            return false;
        }
        let max_bytes: u64 = match kind {
            MediaUsageKind::Photos => u64::try_from(self.photo_size_max).unwrap_or(0),
            MediaUsageKind::Videos => u64::try_from(self.video_size_max).unwrap_or(0),
            MediaUsageKind::AudioVoice => {
                if self.audio_preload_next {
                    u64::try_from(self.file_size_max.max(2_097_152)).unwrap_or(0)
                } else {
                    0
                }
            }
            MediaUsageKind::Files => u64::try_from(self.file_size_max).unwrap_or(0),
            MediaUsageKind::Other => u64::try_from(self.file_size_max).unwrap_or(0),
        };
        max_bytes > 0 && size_bytes <= max_bytes
    }
}

/// Cumulative received, sent, and item counters for one media category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DataUsageCounters {
    /// Total bytes downloaded in this category.
    pub bytes_received: u64,
    /// Total bytes uploaded in this category.
    pub bytes_sent: u64,
    /// Total completed media transfers in this category.
    pub items_count: u64,
}

impl DataUsageCounters {
    /// Combined received + sent bytes.
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        self.bytes_received.saturating_add(self.bytes_sent)
    }

    fn record(&mut self, direction: TransferDirection, bytes: u64) {
        match direction {
            TransferDirection::Received => {
                self.bytes_received = self.bytes_received.saturating_add(bytes);
            }
            TransferDirection::Sent => {
                self.bytes_sent = self.bytes_sent.saturating_add(bytes);
            }
        }
        self.items_count = self.items_count.saturating_add(1);
    }
}

/// Local cumulative data usage totals broken down by media kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DataUsageTotals {
    /// Photo and avatar traffic.
    pub photos: DataUsageCounters,
    /// Video, animation, and round-video traffic.
    pub videos: DataUsageCounters,
    /// Audio and voice-note traffic.
    pub audio_voice: DataUsageCounters,
    /// Document and file traffic.
    pub files: DataUsageCounters,
    /// Other media traffic.
    pub other: DataUsageCounters,
    /// Total bytes downloaded across all categories.
    pub total_received: u64,
    /// Total bytes uploaded across all categories.
    pub total_sent: u64,
    /// Unix timestamp in seconds when counters were last reset.
    pub since_unix_secs: u64,
}

impl DataUsageTotals {
    /// Combined received + sent bytes across all categories.
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        self.total_received.saturating_add(self.total_sent)
    }

    /// Records a completed media transfer of `bytes`.
    pub fn record(&mut self, kind: MediaUsageKind, direction: TransferDirection, bytes: u64) {
        if bytes == 0 {
            return;
        }
        let bucket = match kind {
            MediaUsageKind::Photos => &mut self.photos,
            MediaUsageKind::Videos => &mut self.videos,
            MediaUsageKind::AudioVoice => &mut self.audio_voice,
            MediaUsageKind::Files => &mut self.files,
            MediaUsageKind::Other => &mut self.other,
        };
        bucket.record(direction, bytes);
        match direction {
            TransferDirection::Received => {
                self.total_received = self.total_received.saturating_add(bytes);
            }
            TransferDirection::Sent => {
                self.total_sent = self.total_sent.saturating_add(bytes);
            }
        }
    }

    /// Resets all usage counters to zero and stamps `now_secs`.
    pub fn reset(&mut self, now_secs: u64) {
        *self = Self {
            since_unix_secs: now_secs,
            ..Self::default()
        };
    }

    /// Encodes totals into a fixed-size little-endian binary record (`CGDU` v1).
    #[must_use]
    pub fn encode_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(5 + 18 * 8);
        out.extend_from_slice(b"CGDU");
        out.push(1);
        for bucket in [
            self.photos,
            self.videos,
            self.audio_voice,
            self.files,
            self.other,
        ] {
            out.extend_from_slice(&bucket.bytes_received.to_le_bytes());
            out.extend_from_slice(&bucket.bytes_sent.to_le_bytes());
            out.extend_from_slice(&bucket.items_count.to_le_bytes());
        }
        out.extend_from_slice(&self.total_received.to_le_bytes());
        out.extend_from_slice(&self.total_sent.to_le_bytes());
        out.extend_from_slice(&self.since_unix_secs.to_le_bytes());
        out
    }

    /// Decodes a persisted binary record (`CGDU` v1), returning `None` if malformed.
    #[must_use]
    pub fn decode_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != 5 + 18 * 8 || &bytes[..4] != b"CGDU" || bytes[4] != 1 {
            return None;
        }
        let read_u64 = |idx: usize| -> Option<u64> {
            let start = 5 + idx * 8;
            let chunk: [u8; 8] = bytes.get(start..start + 8)?.try_into().ok()?;
            Some(u64::from_le_bytes(chunk))
        };
        let read_bucket = |base: usize| -> Option<DataUsageCounters> {
            Some(DataUsageCounters {
                bytes_received: read_u64(base)?,
                bytes_sent: read_u64(base + 1)?,
                items_count: read_u64(base + 2)?,
            })
        };
        Some(Self {
            photos: read_bucket(0)?,
            videos: read_bucket(3)?,
            audio_voice: read_bucket(6)?,
            files: read_bucket(9)?,
            other: read_bucket(12)?,
            total_received: read_u64(15)?,
            total_sent: read_u64(16)?,
            since_unix_secs: read_u64(17)?,
        })
    }
}

/// Formats a byte count into a compact human-readable string (`B`, `KB`, `MB`, `GB`).
#[must_use]
pub fn format_byte_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * 1024 * 1024;
    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < MB {
        let tenths = (bytes * 10) / KB;
        format!("{}.{} KB", tenths / 10, tenths % 10)
    } else if bytes < GB {
        let tenths = (bytes * 10) / MB;
        format!("{}.{} MB", tenths / 10, tenths % 10)
    } else {
        let hundredths = (bytes * 100) / GB;
        format!("{}.{:02} GB", hundredths / 100, hundredths % 100)
    }
}

/// Retention rules apply to a class of conversations or to a specific cloud peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CacheScope {
    /// Cloud conversations with individual users.
    Private,
    /// Basic groups and supergroups.
    Groups,
    /// Broadcast channels.
    Channels,
    /// An override for one cloud chat.
    Chat(ChatId),
}

impl CacheScope {
    /// Classifies a known peer. Telegram uses the channel constructor for supergroups too.
    #[must_use]
    pub const fn for_dialog(dialog: &crate::model::DialogSummary) -> Option<Self> {
        match dialog.id {
            ChatId::User(_) => Some(Self::Private),
            ChatId::Channel(_) if dialog.is_channel => Some(Self::Channels),
            ChatId::Channel(_) | ChatId::Group(_) => Some(Self::Groups),
            ChatId::Secret(_) => None,
        }
    }

    /// Name used when editing the interval in Storage settings.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Private => "Private chats",
            Self::Groups => "Groups",
            Self::Channels => "Channels",
            Self::Chat(_) => "This chat",
        }
    }
}

/// Automatic eviction policy for locally cached media blobs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CacheRetention {
    /// Remove cached media unused for more than 24 hours.
    OneDay,
    /// Remove cached media unused for more than 7 days.
    OneWeek,
    /// Remove cached media unused for more than 30 days.
    #[default]
    OneMonth,
    /// Keep cached media indefinitely without age-based eviction.
    Forever,
}

impl CacheRetention {
    /// All selectable retention presets in UI display order.
    pub const ALL: [Self; 4] = [Self::OneDay, Self::OneWeek, Self::OneMonth, Self::Forever];

    /// Display label shown in Settings.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::OneDay => "1 day",
            Self::OneWeek => "1 week",
            Self::OneMonth => "1 month",
            Self::Forever => "Forever",
        }
    }

    /// Maximum cached age in seconds before automatic eviction (`None` = keep forever).
    #[must_use]
    pub const fn max_age_secs(self) -> Option<u64> {
        match self {
            Self::OneDay => Some(86_400),
            Self::OneWeek => Some(7 * 86_400),
            Self::OneMonth => Some(30 * 86_400),
            Self::Forever => None,
        }
    }

    pub(crate) const fn to_byte(self) -> u8 {
        match self {
            Self::OneDay => 1,
            Self::OneWeek => 2,
            Self::OneMonth => 3,
            Self::Forever => 4,
        }
    }
}

/// Change to a single autoplay preference without overwriting the other choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoplayMedia {
    /// Enable or disable GIF images and Telegram MP4 animations.
    Gifs(bool),
    /// Enable or disable muted previews of local videos.
    Videos(bool),
}

/// Local playback choices for one account. These never grant permission to transfer a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaAutoplay {
    /// Allow muted animation loops in messages.
    pub gifs: bool,
    /// Allow muted previews of downloaded videos.
    pub videos: bool,
}

impl Default for MediaAutoplay {
    fn default() -> Self {
        // Preserve playback choices from versions before independent switches.
        Self {
            gifs: true,
            videos: false,
        }
    }
}

/// Public snapshot slice for automatic download rules and local data usage (`M13`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataUsageSettingsState {
    /// Account preferences on this device, independent of network profiles.
    pub autoplay: MediaAutoplay,
    /// Currently active network profile used for live auto-download decisions.
    pub active_network: NetworkKind,
    /// Auto-download rules for Wi-Fi connections.
    pub wifi: AutoDownloadRuleSet,
    /// Auto-download rules for Cellular connections.
    pub cellular: AutoDownloadRuleSet,
    /// Auto-download rules for Roaming connections.
    pub roaming: AutoDownloadRuleSet,
    /// Unconfirmed edits survive disconnects and account switches.
    pub rule_sync: BTreeMap<NetworkKind, DownloadRuleSync>,
    /// Cumulative local data usage totals across media categories.
    pub usage: DataUsageTotals,
    /// Automatic age-based eviction policy for locally cached media blobs.
    pub cache_retention: CacheRetention,
    /// Category defaults and chat exceptions. Missing entries inherit their parent interval.
    pub cache_exceptions: BTreeMap<CacheScope, CacheRetention>,
    /// Chats with old cache entries that need a confirmed group or broadcast type.
    pub pending_retention_chats: usize,
    /// Number of expired cached blobs evicted during the latest retention sweep.
    pub last_pruned_count: usize,
    /// Whether `account.getAutoDownloadSettings` is currently in flight.
    pub loading: bool,
    /// Whether `account.saveAutoDownloadSettings` is currently in flight.
    pub saving: bool,
    /// Whether rules have been synchronized from Telegram during this session.
    pub loaded_from_server: bool,
    /// Transient confirmation banner for rule saves or usage reset.
    pub status_message: Option<String>,
    /// Inline error message for failed auto-download RPCs.
    pub error: Option<String>,
}

impl DataUsageSettingsState {
    /// The explicit interval for this scope or the account interval if absent.
    #[must_use]
    pub fn category_retention(&self, category: CacheScope) -> CacheRetention {
        self.cache_exceptions
            .get(&category)
            .copied()
            .unwrap_or(self.cache_retention)
    }

    /// Returns the rules for `network`.
    #[must_use]
    pub const fn rules_for(&self, network: NetworkKind) -> AutoDownloadRuleSet {
        match network {
            NetworkKind::WiFi => self.wifi,
            NetworkKind::Cellular => self.cellular,
            NetworkKind::Roaming => self.roaming,
        }
    }

    /// Returns whether media of `kind` and `size_bytes` is allowed under `active_network`.
    #[must_use]
    pub fn allows_auto_download(&self, kind: MediaUsageKind, size_bytes: u64) -> bool {
        self.rules_for(self.active_network)
            .allows_auto_download(kind, size_bytes)
    }
}

impl Default for DataUsageSettingsState {
    fn default() -> Self {
        Self {
            autoplay: MediaAutoplay::default(),
            active_network: NetworkKind::WiFi,
            wifi: AutoDownloadRuleSet::default_wifi(),
            cellular: AutoDownloadRuleSet::default_cellular(),
            roaming: AutoDownloadRuleSet::default_roaming(),
            rule_sync: BTreeMap::new(),
            usage: DataUsageTotals::default(),
            cache_retention: CacheRetention::default(),
            cache_exceptions: BTreeMap::new(),
            pending_retention_chats: 0,
            last_pruned_count: 0,
            loading: false,
            saving: false,
            loaded_from_server: false,
            status_message: None,
            error: None,
        }
    }
}
