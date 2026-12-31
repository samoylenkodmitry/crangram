//! Account-wide Telegram Business shortcuts. These are independent of chat drafts.
use std::sync::Arc;

use crate::ChatId;

/// Telegram's identifier for a named group of preset messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShortcutId(pub i32);

/// Metadata from the current account's shortcut list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyShortcut {
    /// Stable identifier across renames.
    pub id: ShortcutId,
    /// Command name without the slash.
    pub name: String,
    /// Number of messages to expect during review.
    pub count: usize,
}

/// One message in a shortcut. Its ID belongs to Telegram's quick reply namespace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyPart {
    /// ID to include when sending this shortcut.
    pub id: i32,
    /// Text or caption, with markup for formatted spans.
    pub text: String,
    /// Description of attached media, if present.
    pub media: Option<String>,
}

/// A complete shortcut as reviewed by the sender.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyReview {
    /// Shortcut at the time of review.
    pub shortcut: ReplyShortcut,
    /// Messages in sending order.
    pub parts: Arc<[ReplyPart]>,
}

/// Current operation in the shortcut picker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum QuickReplyStatus {
    /// No list request for this account yet.
    #[default]
    Unloaded,
    /// Waiting for a list, permission check or message preview.
    Loading,
    /// The account list is current.
    Ready,
    /// Telegram accepted a capacity check for this shortcut.
    Compose(String),
    /// Review all messages before sending.
    Review(ReplyReview),
    /// Waiting for Telegram to store a new message.
    Saving,
    /// The list was refreshed after a successful save.
    Saved,
    /// Waiting for Telegram to deliver the selected messages.
    Sending,
    /// Telegram acknowledged the send.
    Sent,
    /// The name or the account's current limits prevent this change.
    Unavailable,
    /// The account lacks Business access.
    SubscriptionRequired,
    /// Reconcile after a remote change or an uncertain response.
    RefreshRequired,
}

/// Shared shortcut state for the current account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickReplies {
    /// Shortcuts in Telegram's order.
    pub entries: Arc<[ReplyShortcut]>,
    /// Progress or server confirmation.
    pub status: QuickReplyStatus,
}

/// Explicit user actions. Only Send can address another person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickReplyAction {
    /// Load or refresh this account's shortcuts.
    Load,
    /// Check whether the account can add text under this name.
    Prepare(String),
    /// Add a formatted message to the checked shortcut.
    Save {
        /// The exact name confirmed by the capacity check.
        name: String,
        /// Formatted text from the editor.
        body: String,
    },
    /// Load the full shortcut for review.
    Inspect(ShortcutId),
    /// Send the reviewed messages to the open private conversation.
    Send {
        /// Confirmed destination.
        chat: ChatId,
        /// Exact snapshot shown to the sender.
        review: ReplyReview,
    },
}
