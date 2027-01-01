//! One-time voice/video messages and view-once / self-destructing cloud photos (`M21`).

use crate::{ChatId, SharedBytes};

/// Telegram Layer 237 `ttl_seconds` sentinel for one-time voice, video, and photo media.
pub const VIEW_ONCE_TTL_SECONDS: i32 = i32::MAX;

/// Minimum self-destruct duration in seconds for timed cloud photos and videos.
pub const MIN_EPHEMERAL_TIMED_SECS: i32 = 1;

/// Maximum self-destruct duration in seconds for timed cloud photos and videos.
pub const MAX_EPHEMERAL_TIMED_SECS: i32 = 60;

/// Preset durations offered in the composer timer menu alongside `ViewOnce`.
pub const EPHEMERAL_TIMED_PRESETS: &[i32] = &[5, 10, 30, 60];

/// Expiry mode for outgoing or incoming cloud ephemeral media.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EphemeralMediaMode {
    /// Regular persistent media (`ttl_seconds: None`).
    #[default]
    Standard,
    /// View-once photo or one-time voice/video message (`ttl_seconds: Some(i32::MAX)`).
    ViewOnce,
    /// Self-destructing cloud photo or video with a positive countdown in seconds (`1..=60`).
    TimedSecs(i32),
}

impl EphemeralMediaMode {
    /// Converts this mode into the Telegram TL `ttl_seconds` value.
    #[must_use]
    pub const fn to_ttl_seconds(self) -> Option<i32> {
        match self {
            Self::Standard => None,
            Self::ViewOnce => Some(VIEW_ONCE_TTL_SECONDS),
            Self::TimedSecs(secs) => {
                let clamped = if secs < MIN_EPHEMERAL_TIMED_SECS {
                    MIN_EPHEMERAL_TIMED_SECS
                } else if secs > MAX_EPHEMERAL_TIMED_SECS {
                    MAX_EPHEMERAL_TIMED_SECS
                } else {
                    secs
                };
                Some(clamped)
            }
        }
    }

    /// Parses a Telegram TL `ttl_seconds` field into an ephemeral mode.
    #[must_use]
    pub const fn from_ttl_seconds(ttl_seconds: i32) -> Option<Self> {
        if ttl_seconds <= 0 {
            None
        } else if ttl_seconds == VIEW_ONCE_TTL_SECONDS {
            Some(Self::ViewOnce)
        } else {
            Some(Self::TimedSecs(ttl_seconds))
        }
    }

    /// Returns `true` when this mode restricts media to one-time or timed viewing.
    #[must_use]
    pub const fn is_ephemeral(self) -> bool {
        !matches!(self, Self::Standard)
    }

    /// Returns `true` when this mode is strictly one-time (`ttl_seconds == i32::MAX`).
    #[must_use]
    pub const fn is_view_once(self) -> bool {
        matches!(self, Self::ViewOnce)
    }

    /// Normalizes the mode for a specific media kind (Telegram voice notes support view-once only).
    #[must_use]
    pub const fn normalized_for(self, kind: EphemeralMediaKind) -> Self {
        match (self, kind) {
            (Self::Standard, _) => Self::Standard,
            (Self::ViewOnce, _) | (Self::TimedSecs(_), EphemeralMediaKind::VoiceNote) => {
                Self::ViewOnce
            }
            (
                Self::TimedSecs(secs),
                EphemeralMediaKind::Photo | EphemeralMediaKind::Video { .. },
            ) => {
                let clamped = if secs < MIN_EPHEMERAL_TIMED_SECS {
                    MIN_EPHEMERAL_TIMED_SECS
                } else if secs > MAX_EPHEMERAL_TIMED_SECS {
                    MAX_EPHEMERAL_TIMED_SECS
                } else {
                    secs
                };
                Self::TimedSecs(clamped)
            }
        }
    }

    /// Short badge text suitable for composer pills and message overlays.
    #[must_use]
    pub fn short_label(self) -> String {
        match self {
            Self::Standard => "Standard".to_owned(),
            Self::ViewOnce => "1x".to_owned(),
            Self::TimedSecs(secs) => format!("{secs}s"),
        }
    }
}

/// Kind of media carried by a view-once or self-destructing message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EphemeralMediaKind {
    /// View-once or timed self-destructing photo.
    Photo,
    /// One-time voice message.
    VoiceNote,
    /// One-time or timed self-destructing video or circular video note.
    Video {
        /// `true` for circular round video notes (`DocumentAttributeVideo::round_message`).
        is_round: bool,
    },
}

impl EphemeralMediaKind {
    /// Human-readable title describing this ephemeral media kind.
    #[must_use]
    pub const fn title(self, mode: EphemeralMediaMode) -> &'static str {
        match (self, mode) {
            (Self::Photo, EphemeralMediaMode::ViewOnce) => "View-once photo",
            (Self::Photo, _) => "Self-destructing photo",
            (Self::VoiceNote, _) => "One-time voice message",
            (Self::Video { is_round: true }, _) => "One-time video message",
            (Self::Video { is_round: false }, EphemeralMediaMode::ViewOnce) => "View-once video",
            (Self::Video { is_round: false }, _) => "Self-destructing video",
        }
    }
}

/// Lifecycle state of a view-once or self-destructing message attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EphemeralMediaLifecycle {
    /// Available to view or listen once (incoming) or sent and not yet opened (outgoing).
    Unopened,
    /// Downloading into RAM-only viewer storage.
    Loading,
    /// Currently open or playing inside the restricted one-time viewer.
    Active,
    /// Consumed, timed out, or marked read on another device; media is no longer accessible.
    Expired,
}

/// Metadata stored on [`crate::MessageAttachment::EphemeralMedia`].
///
/// Raw media bytes are never stored here or written to disk cache; they live solely in
/// [`EphemeralMediaViewer`] while open and are purged immediately on close, playback end, or expiry.
#[derive(Clone, Debug, PartialEq)]
pub struct EphemeralMediaSummary {
    /// Kind of restricted media (photo, voice note, or video / round video).
    pub kind: EphemeralMediaKind,
    /// Expiry rule (`ViewOnce` or `TimedSecs`).
    pub mode: EphemeralMediaMode,
    /// Current lifecycle state (`Unopened`, `Loading`, `Active`, or `Expired`).
    pub lifecycle: EphemeralMediaLifecycle,
    /// Duration in seconds for one-time voice or video messages.
    pub duration_secs: i32,
    /// Normalized waveform bars (`0.0..=1.0`) for one-time voice messages.
    pub waveform: Vec<f32>,
    /// MIME type of the restricted payload (e.g. `"image/jpeg"`, `"audio/ogg"`, `"video/mp4"`).
    pub mime_type: String,
    /// Whether the recipient has opened or listened to an outgoing ephemeral message.
    pub opened_by_recipient: bool,
    /// Optional message caption.
    pub caption: String,
}

/// Ephemeral video shape flag passed when sending a one-time or timed video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EphemeralVideoShape {
    /// Standard rectangular video.
    #[default]
    Standard,
    /// Circular Telegram round video message (`round_message: true`).
    Round,
}

/// Request payload for [`crate::ClientCommand::SendEphemeralMedia`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EphemeralMediaSend {
    /// Reply and optional excerpt selected before opening the picker.
    pub reply: Option<crate::AttachmentReply>,
    /// Target private cloud chat.
    pub chat: ChatId,
    /// Original file name.
    pub file_name: String,
    /// MIME type (`image/*`, `audio/*`, or `video/*`).
    pub mime_type: String,
    /// Raw file bytes uploaded directly without persisting to disk cache.
    pub bytes: Vec<u8>,
    /// Optional caption text.
    pub caption: String,
    /// Expiry rule (`ViewOnce` or `TimedSecs`).
    pub mode: EphemeralMediaMode,
    /// Standard vs circular round video framing when `mime_type` is `video/*`.
    pub video_shape: EphemeralVideoShape,
}

/// Transient RAM-only viewer state for a currently open one-time photo, voice note, or video.
#[derive(Clone, Debug, PartialEq)]
pub struct EphemeralMediaViewer {
    /// Chat owning the active ephemeral message.
    pub chat: ChatId,
    /// Server message ID currently open.
    pub message_id: i64,
    /// Sender display name shown in the viewer header.
    pub sender_name: String,
    /// Kind of media open in the viewer.
    pub kind: EphemeralMediaKind,
    /// Expiry rule (`ViewOnce` or `TimedSecs`).
    pub mode: EphemeralMediaMode,
    /// True while fetching bytes into memory.
    pub loading: bool,
    /// Transient load error; when set before content displays, the single view is preserved.
    pub error: Option<String>,
    /// RAM-only media bytes; never persisted to disk and cleared on close, finish, or expiry.
    pub media_bytes: Option<SharedBytes>,
    /// MIME type of `media_bytes`.
    pub mime_type: String,
    /// Duration in seconds for voice or video messages.
    pub duration_secs: i32,
    /// Normalized waveform bars for one-time voice messages.
    pub waveform: Vec<f32>,
    /// Remaining countdown seconds for [`EphemeralMediaMode::TimedSecs`].
    pub remaining_secs: Option<u32>,
    /// Optional caption shown inside the viewer.
    pub caption: String,
    /// Live playback progress (`0.0..=1.0`) for one-time voice or video playback.
    pub playback_progress: f32,
}

impl EphemeralMediaViewer {
    /// A private note takes over audio only once its content is available.
    #[must_use]
    pub fn owns_playback(&self) -> bool {
        matches!(
            self.kind,
            EphemeralMediaKind::VoiceNote | EphemeralMediaKind::Video { .. }
        ) && !self.loading
            && self.error.is_none()
            && self
                .media_bytes
                .as_ref()
                .is_some_and(|bytes| !bytes.is_empty())
    }
}
