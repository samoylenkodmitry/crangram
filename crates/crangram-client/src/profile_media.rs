//! Account username management (`account.checkUsername`, `account.updateUsername`,
//! `account.toggleUsername`, `account.reorderUsernames`) and profile photo/video history
//! (`photos.getUserPhotos`, `photos.uploadProfilePhoto`, `photos.updateProfilePhoto`,
//! `photos.deletePhotos`, `D06`).

use crate::SharedBytes;

/// Minimum length of a Telegram username (excluding `@`).
pub const MIN_USERNAME_LEN: usize = 5;
/// Maximum length of a Telegram username (excluding `@`).
pub const MAX_USERNAME_LEN: usize = 32;
/// Maximum size in bytes accepted for a profile photo or profile video upload (20 MiB).
pub const MAX_PROFILE_MEDIA_BYTES: usize = 20 * 1024 * 1024;

/// A public or editable username attached to the signed-in account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicUsername {
    /// Username string without a leading `@`.
    pub username: String,
    /// Whether this is the primary editable username (false for collectible usernames).
    pub editable: bool,
    /// Whether this username is currently active and publicly resolvable.
    pub active: bool,
}

/// Availability check state for a candidate account username.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ProfileUsernameCheckState {
    /// No check requested for the current draft.
    #[default]
    Idle,
    /// Availability check RPC is in flight.
    Checking {
        /// Candidate username being checked.
        username: String,
    },
    /// Telegram confirmed the username is available.
    Available {
        /// Candidate username confirmed available.
        username: String,
    },
    /// Telegram or local validation rejected the username.
    Unavailable {
        /// Candidate username that failed validation or availability check.
        username: String,
        /// Human-readable reason.
        reason: String,
    },
}

/// Target visibility slot when uploading or selecting an account profile photo/video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProfilePhotoVisibility {
    /// Primary avatar visible to peers allowed by Profile Photo privacy rules (`fallback: false`).
    #[default]
    Main,
    /// Public fallback avatar shown to peers restricted from seeing the primary photo (`fallback: true`).
    PublicFallback,
}

impl ProfilePhotoVisibility {
    /// Whether Telegram expects `fallback: true` on the RPC.
    #[must_use]
    pub const fn is_fallback(self) -> bool {
        matches!(self, Self::PublicFallback)
    }

    /// Concise user-facing label for this visibility slot.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Main => "Main Photo",
            Self::PublicFallback => "Public Fallback",
        }
    }
}

/// Whether uploaded profile media is a still photo or a profile video (`D06`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProfileMediaKind {
    /// Still profile photo image.
    Photo,
    /// Animated profile video with an optional preview frame timestamp in seconds.
    Video {
        /// Preview frame timestamp in seconds.
        start_ts: Option<f64>,
    },
}

/// One historical or active profile photo/video returned by `photos.getUserPhotos`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfilePhotoEntry {
    /// Telegram photo ID.
    pub id: i64,
    /// Telegram photo access hash.
    pub access_hash: i64,
    /// Opaque Telegram file reference needed for `updateProfilePhoto` / `deletePhotos`.
    pub file_reference: Vec<u8>,
    /// Unix timestamp in seconds when the photo was uploaded.
    pub date: i32,
    /// Data center ID hosting the photo.
    pub dc_id: i16,
    /// Whether this entry has an animated profile video (`video_sizes` present).
    pub is_video: bool,
    /// Whether this entry is currently the account's active main profile photo.
    pub is_active: bool,
    /// Optional thumbnail preview bytes (stripped inline JPEG or downloaded preview).
    pub thumb_bytes: Option<SharedBytes>,
}

/// The public audience uses a separate image from the primary profile history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PublicProfilePhoto {
    /// The account has not requested its public photo yet.
    #[default]
    Unknown,
    /// A full self profile request is in flight.
    Loading,
    /// Telegram returned no public photo.
    Empty,
    /// The request failed or the response was incomplete.
    Unavailable,
    /// The current public photo or video reported by Telegram.
    Current(ProfilePhotoEntry),
}

impl PublicProfilePhoto {
    /// Returns the public image when Telegram has identified it.
    #[must_use]
    pub const fn entry(&self) -> Option<&ProfilePhotoEntry> {
        match self {
            Self::Current(entry) => Some(entry),
            _ => None,
        }
    }
}

/// Complete client state for `D06` usernames and profile photo/video management.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileMediaState {
    /// Ordered list of account usernames (primary editable + collectible/public usernames).
    pub usernames: Vec<PublicUsername>,
    /// Live username availability check result.
    pub username_check: ProfileUsernameCheckState,
    /// Whether a username update, toggle, or reorder RPC is currently in flight.
    pub username_busy: bool,
    /// The separate photo for people who cannot see the main image.
    pub public_photo: PublicProfilePhoto,
    /// Loaded profile photo/video history entries, newest first.
    pub photos: Vec<ProfilePhotoEntry>,
    /// Total count reported by Telegram when paginated (`photos.photosSlice`), if known.
    pub photos_total: Option<u32>,
    /// Whether `photos.getUserPhotos` is currently in flight.
    pub photos_loading: bool,
    /// Whether at least one page of profile photos has loaded.
    pub photos_loaded: bool,
    /// Whether more profile photo history pages are available to load.
    pub photos_has_more: bool,
    /// Whether a profile photo upload, activation, or deletion is currently in flight.
    pub photo_busy: bool,
    /// Optional upload progress fraction (`0.0..=1.0`) while uploading new profile media.
    pub upload_progress: Option<f32>,
    /// Transient confirmation banner for the profile media panel.
    pub status_message: Option<String>,
    /// Transient error message for the profile media panel.
    pub error: Option<String>,
}

/// Validates a non-empty Telegram username candidate (`5..=32` chars, ASCII alnum + `_`).
pub fn normalize_username_for_check(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim().trim_start_matches('@');
    if trimmed.len() < MIN_USERNAME_LEN {
        return Err("Username must be at least 5 characters");
    }
    if trimmed.len() > MAX_USERNAME_LEN {
        return Err("Username must be at most 32 characters");
    }
    validate_username_syntax(trimmed)?;
    Ok(trimmed.to_owned())
}

/// Validates an account username update payload; empty string clears the primary username.
pub fn normalize_username_for_update(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim().trim_start_matches('@');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    normalize_username_for_check(trimmed)
}

fn validate_username_syntax(candidate: &str) -> Result<(), &'static str> {
    let bytes = candidate.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        return Err("Username must start with a letter");
    }
    if bytes.last() == Some(&b'_') {
        return Err("Username cannot end with an underscore");
    }
    if candidate.contains("__") {
        return Err("Username cannot contain consecutive underscores");
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
    {
        return Err("Username can only use letters, digits, and underscores");
    }
    Ok(())
}
