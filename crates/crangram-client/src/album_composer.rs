//! Multi-photo and multi-video album composition (`messages.uploadMedia` +
//! `messages.sendMultiMedia` with `InputSingleMedia`) (`M01`).

use crate::model::{ChatId, SharedBytes};

/// Maximum number of items Telegram accepts in a single album.
pub const MAX_ALBUM_ITEMS: usize = 10;

/// Supported media kind for an item in an outgoing Telegram album.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlbumMediaKind {
    /// Compressed photo (`inputMediaUploadedPhoto` -> `inputMediaPhoto`).
    Photo,
    /// Video clip (`inputMediaUploadedDocument` -> `inputMediaDocument`).
    Video,
    /// An original file sent without media conversion. Telegram groups these separately.
    Document,
}

impl AlbumMediaKind {
    /// Classifies an attachment as a photo or video suitable for a Telegram album.
    #[must_use]
    pub fn from_mime_and_name(mime_type: &str, file_name: &str) -> Option<Self> {
        let lower_mime = mime_type.trim().to_ascii_lowercase();
        let lower_name = file_name.trim().to_ascii_lowercase();
        if matches!(
            lower_mime.as_str(),
            "image/jpeg" | "image/jpg" | "image/png" | "image/webp"
        ) || lower_name.ends_with(".jpg")
            || lower_name.ends_with(".jpeg")
            || lower_name.ends_with(".png")
            || lower_name.ends_with(".webp")
        {
            return Some(Self::Photo);
        }
        if lower_mime.starts_with("video/")
            || lower_name.ends_with(".mp4")
            || lower_name.ends_with(".mov")
            || lower_name.ends_with(".webm")
            || lower_name.ends_with(".mkv")
        {
            return Some(Self::Video);
        }
        None
    }
}

/// Direction to move an item inside the album composer order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlbumMoveDirection {
    /// Move earlier in the album (towards index 0).
    Up,
    /// Move later in the album (towards the last slot).
    Down,
}

/// Spoiler overlay setting for one album item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlbumSpoilerMode {
    /// Render normally without a spoiler mask.
    #[default]
    Visible,
    /// Hide behind a tap-to-reveal Telegram spoiler cover.
    Spoiler,
}

/// Caption placement for the album (`invert_media` on `messages.sendMultiMedia`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlbumCaptionPosition {
    /// Show caption below the media grid (`invert_media = false`).
    #[default]
    Below,
    /// Show caption above the media grid (`invert_media = true`).
    Above,
}

/// Notification delivery mode for the album (`silent` on `messages.sendMultiMedia`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlbumSendSilence {
    /// Deliver with normal chat notification behavior.
    #[default]
    Normal,
    /// Deliver silently without notification sound (`silent = true`).
    Silent,
}

/// One queued item in a photo and video album or a document group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumComposerItem {
    /// Stable composer-assigned item ID.
    pub id: u64,
    /// Presentation selected for this upload.
    pub kind: AlbumMediaKind,
    /// Display filename.
    pub file_name: String,
    /// MIME type.
    pub mime_type: String,
    /// Payload size in bytes.
    pub size_bytes: usize,
    /// Lightweight preview image bytes (for photos), if available.
    pub preview_bytes: Option<SharedBytes>,
    /// Per-item Markdown caption attached to this `InputSingleMedia`.
    pub caption: String,
    /// Whether this item carries a spoiler cover.
    pub spoiler: AlbumSpoilerMode,
}

/// Upload payload metadata carried by [`crate::media::UploadPayload::AlbumItem`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumUploadSpec {
    /// Unique album send batch ID.
    pub batch_id: u64,
    /// Stable item ID within the batch.
    pub item_id: u64,
    /// Destination cloud chat.
    pub chat: ChatId,
    /// Presentation selected for this upload.
    pub kind: AlbumMediaKind,
    /// Original filename.
    pub file_name: String,
    /// MIME type.
    pub mime_type: String,
    /// Spoiler setting forwarded to `messages.uploadMedia` and `sendMultiMedia`.
    pub spoiler: AlbumSpoilerMode,
}

/// A single review of the price for every item in a private chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumPayment {
    /// Unique to this review. Changing an item or cancelling invalidates it.
    pub id: i64,
    /// Name of the destination shown before approval.
    pub recipient: String,
    /// Account-specific maximum per message.
    pub quote: crate::PrivateTextQuote,
    /// Number of messages covered by this approval.
    pub count: usize,
}

impl AlbumPayment {
    /// Total approved for this batch within Telegram's signed integer range.
    #[must_use]
    pub fn total(&self) -> Option<i64> {
        let count = i64::try_from(self.count).ok().filter(|n| *n > 0)?;
        i64::try_from(self.quote.stars.get())
            .ok()?
            .checked_mul(count)
    }

    /// Display the same total as the request to Telegram.
    #[must_use]
    pub fn amount(&self) -> Option<String> {
        Some(crate::invoice::stars_label(
            u64::try_from(self.total()?).ok()?,
        ))
    }
}

/// Public snapshot slice for the active multi-photo/video album composer (`M01`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlbumComposerState {
    /// Destination chat while the album composer is open, or `None` when closed.
    pub chat: Option<ChatId>,
    /// An interrupted send can be kept for later or explicitly discarded.
    pub paused: bool,
    /// Confirmation required before the first upload. No Stars have been authorized yet.
    pub payment: Option<AlbumPayment>,
    /// Ordered album items (at most [`MAX_ALBUM_ITEMS`]).
    pub items: Vec<AlbumComposerItem>,
    /// Original message or excerpt for this album.
    pub reply: Option<crate::DraftReply>,
    /// Caption placement (`invert_media`).
    pub caption_position: AlbumCaptionPosition,
    /// Normal or silent delivery (`silent`).
    pub silence: AlbumSendSilence,
    /// Optional delivery condition for this album alone. A retry keeps this choice.
    pub schedule: Option<crate::ScheduleDate>,
    /// Optional effect for this private album, independent of the chat draft.
    pub effect_id: Option<i64>,
    /// Whether uploads / `messages.uploadMedia` / `messages.sendMultiMedia` are in flight.
    pub sending: bool,
    /// Number of items that have finished `messages.uploadMedia` in the active send batch.
    pub uploaded_count: usize,
    /// Total items in the active send batch.
    pub total_count: usize,
    /// Latest confirmed album status message.
    pub status_message: Option<String>,
    /// Latest validation or RPC error.
    pub error: Option<String>,
}
