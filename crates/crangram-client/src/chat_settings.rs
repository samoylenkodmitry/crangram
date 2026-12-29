//! Group and channel identity, public username, history visibility, signatures,
//! content protection, and basic-group migration models (`G03`).

use crate::ChatId;

/// Maximum length accepted by Telegram for a group or channel title.
pub const MAX_CHAT_TITLE_LEN: usize = 128;
/// Maximum length accepted by Telegram for a group or channel description (`about`).
pub const MAX_CHAT_ABOUT_LEN: usize = 255;

/// Structural category of a group or channel being edited.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditableChatKind {
    /// Legacy basic group (supports migration to a supergroup).
    #[default]
    BasicGroup,
    /// Supergroup (`megagroup == true`).
    Supergroup,
    /// Broadcast channel (`broadcast == true`).
    Channel,
}

/// Live availability check state for a public `@username` (`channels.checkUsername`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UsernameCheckState {
    /// No check requested yet.
    #[default]
    Idle,
    /// Waiting for Telegram to reply for this candidate username.
    Checking(String),
    /// Telegram confirmed this candidate username is available.
    Available(String),
    /// Username failed local validation or Telegram reported it unavailable.
    Unavailable {
        /// Candidate username that was checked.
        username: String,
        /// Human-readable reason.
        reason: String,
    },
}

/// Editable group/channel settings state exposed to `ChatSettingsDialog`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatSettingsState {
    /// Target group or channel currently open in settings, if any.
    pub chat: Option<ChatId>,
    /// Structural kind (basic group, supergroup, or broadcast channel).
    pub kind: EditableChatKind,
    /// Whether Telegram has returned authoritative `ChatFull` data for `chat`.
    /// Edits are blocked until `loaded` is true so defaults never overwrite live settings.
    pub loaded: bool,
    /// Whether `GetFullChat` / `GetFullChannel` is currently in flight.
    pub loading: bool,
    /// Whether a settings mutation RPC is currently awaiting confirmation.
    pub busy: bool,
    /// Latest validation or RPC error message, if any.
    pub error: Option<String>,
    /// Latest confirmed success status message, if any.
    pub status_message: Option<String>,
    /// Current group or channel title.
    pub title: String,
    /// Current group or channel description (`about`).
    pub about: String,
    /// Current public username without leading `@`, or `None` when private.
    pub username: Option<String>,
    /// Whether Telegram reports the account can assign or change a public username.
    pub can_set_username: bool,
    /// Whether new supergroup members see hidden pre-join history (`hidden_prehistory`).
    pub pre_history_hidden: bool,
    /// Whether broadcast channel posts append author names (`signatures`).
    pub signatures_enabled: bool,
    /// Whether broadcast channel post signatures include author profile links (`signature_profiles`).
    pub signature_profiles_enabled: bool,
    /// Whether forwarding and saving content from the chat is restricted (`noforwards`).
    pub no_forwards: bool,
    /// Whether the logged-in user has permission to edit group/channel settings.
    pub can_change_info: bool,
    /// Whether this basic group can be migrated into a supergroup.
    pub can_migrate: bool,
    /// Resulting supergroup chat ID after `messages.migrateChat` succeeds.
    pub migrated_to: Option<ChatId>,
    /// Live username availability check result.
    pub username_check: UsernameCheckState,
    /// Available to broadcast administrators and linked group administrators.
    pub discussion: Option<crate::discussion_link::DiscussionSettings>,
}

/// Normalizes and validates a Telegram public `@username`.
///
/// An empty string returns `Ok(String::new())` to clear the public username (making the chat private).
///
/// # Errors
/// Returns a human-readable validation error if a non-empty username violates Telegram rules.
pub fn validate_public_username(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_start_matches('@');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if !(5..=32).contains(&trimmed.len()) {
        return Err("Username must be between 5 and 32 characters".into());
    }
    let bytes = trimmed.as_bytes();
    if !bytes[0].is_ascii_alphabetic() {
        return Err("Username must start with a letter".into());
    }
    if bytes[bytes.len() - 1] == b'_' {
        return Err("Username cannot end with an underscore".into());
    }
    if trimmed.contains("__") {
        return Err("Username cannot contain consecutive underscores".into());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
    {
        return Err("Username may contain only letters, digits, and underscores".into());
    }
    Ok(trimmed.to_owned())
}
