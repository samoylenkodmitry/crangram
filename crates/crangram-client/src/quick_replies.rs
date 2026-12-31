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

impl ReplyShortcut {
    /// Validates an edited name against the list currently shown to the owner.
    #[must_use]
    pub fn replacement_name<'a>(&self, entries: &[Self], raw: &'a str) -> Option<&'a str> {
        let name = raw.trim();
        let name = name.strip_prefix('/').unwrap_or(name);
        if name.is_empty()
            || name == self.name
            || name.contains('/')
            || name.contains(char::is_whitespace)
        {
            return None;
        }
        let folded = name.to_lowercase();
        (!entries
            .iter()
            .any(|item| item.id != self.id && item.name.to_lowercase() == folded))
        .then_some(name)
    }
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
    /// An attachment is being uploaded before the shortcut can be saved.
    Uploading,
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

/// A change to the shortcut whose complete contents the owner reviewed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutChange {
    /// Change the command name without changing its ID or messages.
    Rename(String),
    /// Swap this shortcut with its predecessor in Telegram's order.
    MoveEarlier,
    /// Swap this shortcut with its successor in Telegram's order.
    MoveLater,
    /// Delete the entire shortcut after confirmation.
    Delete,
}

/// Explicit user actions. Only Send can address another person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickReplyAction {
    /// Load or refresh this account's shortcuts.
    Load,
    /// Check whether the account can add text under this name.
    Prepare(String),
    /// Store a file in the reviewed shortcut, with an optional caption.
    SaveFile {
        /// Exact name confirmed by the capacity check.
        name: String,
        /// File name shown in the editor.
        file_name: String,
        /// MIME type from the picker.
        mime_type: String,
        /// Original contents from the chosen file.
        bytes: Vec<u8>,
        /// Optional formatted text.
        caption: String,
    },
    /// Delete one part of an existing multi-message shortcut.
    RemovePart {
        /// All messages shown before confirmation.
        review: ReplyReview,
        /// Message ID in the shortcut's namespace.
        id: i32,
    },
    /// Add a formatted message to the checked shortcut.
    Save {
        /// The exact name confirmed by the capacity check.
        name: String,
        /// Formatted text from the editor.
        body: String,
    },
    /// Load the full shortcut for review.
    Inspect(ShortcutId),
    /// Apply an owner action to a current, complete review.
    Manage {
        /// Contents and identity displayed during confirmation.
        review: ReplyReview,
        /// The requested change.
        change: ShortcutChange,
    },
    /// Send the reviewed messages to the open private conversation.
    Send {
        /// Confirmed destination.
        chat: ChatId,
        /// Exact snapshot shown to the sender.
        review: ReplyReview,
    },
}
