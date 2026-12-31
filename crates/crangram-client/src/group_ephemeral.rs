//! Group welcome messages (`ephemeral.getWelcomeMessages`, `ephemeral.sendMessage`,
//! `ephemeral.editMessage`, `ephemeral.deleteWelcomeMessage`, `ephemeral.deleteAllWelcomeMessages`),
//! temporary ephemeral group posts (`EphemeralMessage`), and interactive ephemeral callback buttons
//! (`ephemeral.getCallbackAnswer`) (`G12`).

use crate::model::ChatId;

/// Maximum number of interactive inline buttons attached to one welcome or ephemeral message.
pub const MAX_EPHEMERAL_BUTTONS: usize = 8;

/// Kind of interactive inline button attached to a group welcome or ephemeral message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EphemeralButtonAction {
    /// Opens an `https://`, `http://`, or `tg://` URL.
    Url(String),
    /// Copies text to the clipboard.
    CopyText(String),
    /// Fires `ephemeral.getCallbackAnswer` with callback payload bytes.
    Callback(Vec<u8>),
}

/// One interactive inline button on a welcome template or ephemeral group post.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EphemeralButton {
    /// Visible button label.
    pub label: String,
    /// Action executed when tapped.
    pub action: EphemeralButtonAction,
}

/// Whether an ephemeral message is a reusable group welcome template or a temporary group post.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EphemeralMessageRole {
    /// Reusable welcome message template shown to new group members (`welcome_template = true`).
    WelcomeTemplate,
    /// Temporary ephemeral post shown in the group (`welcome_template = false`).
    TemporaryPost,
}

/// Decoded welcome message or temporary ephemeral group post (`ephemeralMessage`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EphemeralPostItem {
    /// Ephemeral message ID within the group.
    pub id: i32,
    /// Group or supergroup chat ID.
    pub chat: ChatId,
    /// Sender peer ID.
    pub from: ChatId,
    /// Target recipient user ID.
    pub receiver_id: i64,
    /// Whether the signed-in account sent this item.
    pub outgoing: bool,
    /// Welcome template vs temporary group post.
    pub role: EphemeralMessageRole,
    /// Unix timestamp in seconds.
    pub date: i32,
    /// Plain readable message text.
    pub text: String,
    /// Whether forwarding is restricted (`noforwards`).
    pub noforwards: bool,
    /// Optional anchored cloud message ID (`anchor_msg_id`).
    pub anchor_msg_id: Option<i32>,
    /// Interactive inline buttons decoded from `reply_markup`.
    pub buttons: Vec<EphemeralButton>,
    /// Optional Unix expiry timestamp (seconds) after which a private bot response is removed (`L854`).
    pub expires_at_secs: Option<i64>,
}

impl EphemeralPostItem {
    /// Returns `true` when this private/ephemeral post is visible to `self_user_id`.
    #[must_use]
    pub fn is_visible_to(&self, self_user_id: Option<i64>) -> bool {
        self.receiver_id == 0 || self_user_id.is_none_or(|me| me == self.receiver_id)
    }

    /// Returns `true` when this ephemeral post has passed its expiry timestamp.
    #[must_use]
    pub fn is_expired_at(&self, now_secs: i64) -> bool {
        self.expires_at_secs.is_some_and(|exp| now_secs >= exp)
    }
}

/// Draft payload for sending or editing a group welcome message or temporary ephemeral post.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EphemeralPostDraft {
    /// Target group or supergroup.
    pub chat: ChatId,
    /// Welcome template or temporary group post.
    pub role: EphemeralMessageRole,
    /// Optional target recipient user ID (defaults to self for welcome templates).
    pub receiver_user_id: Option<i64>,
    /// Markdown message text.
    pub text: String,
    /// Interactive inline buttons (`ReplyInlineMarkup`).
    pub buttons: Vec<EphemeralButton>,
}

/// Feedback returned by `ephemeral.getCallbackAnswer` after tapping an ephemeral button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EphemeralCallbackFeedback {
    /// Target ephemeral message ID.
    pub message_id: i32,
    /// Toast or alert text returned by Telegram / bot, if any.
    pub message: Option<String>,
    /// Whether Telegram requested an explicit alert modal (`alert = true`).
    pub alert: bool,
    /// Optional URL returned by the callback answer.
    pub url: Option<String>,
}

/// Public snapshot slice for group welcome messages and temporary ephemeral posts (`G12`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GroupEphemeralState {
    /// Group whose welcome & ephemeral panel is open, or `None` when closed.
    pub open_chat: Option<ChatId>,
    /// Display title of `open_chat`.
    pub open_chat_title: String,
    /// Whether the signed-in user can manage welcome messages in `open_chat`.
    pub can_manage_welcome: bool,
    /// Whether `ephemeral.getWelcomeMessages` is currently in flight.
    pub loading_welcome: bool,
    /// Cached welcome templates for `open_chat`.
    pub welcome_messages: Vec<EphemeralPostItem>,
    /// Live temporary ephemeral posts for the currently active chat (or `open_chat`).
    pub temporary_posts: Vec<EphemeralPostItem>,
    /// Whether sending, editing, or deleting an ephemeral/welcome message is in flight.
    pub saving: bool,
    /// Ephemeral message ID currently invoking a callback button, if any.
    pub callback_in_flight: Option<i32>,
    /// Latest interactive callback answer feedback.
    pub callback_feedback: Option<EphemeralCallbackFeedback>,
    /// Latest confirmed status message.
    pub status_message: Option<String>,
    /// Latest validation or RPC error.
    pub error: Option<String>,
}
