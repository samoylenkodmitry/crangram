//! Pinned dialog ordering and batch dialog operations with partial-failure reporting.

use crate::model::ChatId;

/// Maximum number of peers sent in a single `folders.editPeerFolders` batch call.
pub const MAX_ARCHIVE_BATCH_CHUNK: usize = 100;

/// Default Telegram non-Premium limit for pinned dialogs in the main chat list.
pub const DEFAULT_MAIN_PIN_LIMIT: usize = 5;

/// Default Telegram limit for pinned dialogs in the Archived folder.
pub const DEFAULT_ARCHIVED_PIN_LIMIT: usize = 100;

/// Batch action that can be applied to a set of selected dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogBatchAction {
    /// Move selected cloud chats to the Archived folder (`folder_id = 1`).
    Archive,
    /// Move selected cloud chats back to the main list (`folder_id = 0`).
    Unarchive,
    /// Silence notifications for the selected chats.
    Mute,
    /// Restore notifications for the selected chats.
    Unmute,
    /// Mark all messages (and manual unread markers) read in the selected chats.
    MarkRead,
    /// Clear local and server message history for the selected chats (for self only).
    ClearHistory,
}

impl DialogBatchAction {
    /// Past-tense verb used in batch result summaries.
    #[must_use]
    pub const fn past_label(self) -> &'static str {
        match self {
            Self::Archive => "Archived",
            Self::Unarchive => "Unarchived",
            Self::Mute => "Muted",
            Self::Unmute => "Unmuted",
            Self::MarkRead => "Marked read",
            Self::ClearHistory => "Cleared history for",
        }
    }

    /// Present-participle label used while a batch is still running.
    #[must_use]
    pub const fn progress_label(self) -> &'static str {
        match self {
            Self::Archive => "Archiving",
            Self::Unarchive => "Unarchiving",
            Self::Mute => "Muting",
            Self::Unmute => "Unmuting",
            Self::MarkRead => "Marking read",
            Self::ClearHistory => "Clearing history for",
        }
    }
}

/// One dialog that failed during a batch operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogBatchFailure {
    /// Identifier of the chat that could not be updated.
    pub chat_id: ChatId,
    /// Display title captured when the batch ran.
    pub title: String,
    /// Human-readable reason returned by validation or Telegram.
    pub reason: String,
}

/// Progress and outcome summary for the most recent batch dialog operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogBatchSummary {
    /// The action requested for the batch.
    pub action: DialogBatchAction,
    /// Total number of distinct dialogs targeted by the batch.
    pub total: usize,
    /// Number of dialogs confirmed updated.
    pub succeeded: usize,
    /// Dialogs that could not be updated, with per-chat reasons.
    pub failed: Vec<DialogBatchFailure>,
    /// Whether any RPCs for this batch are still awaiting Telegram responses.
    pub in_progress: bool,
}

impl DialogBatchSummary {
    /// Formats a concise headline summarizing progress, success, or partial failure.
    #[must_use]
    pub fn headline(&self) -> String {
        let noun = if self.total == 1 { "chat" } else { "chats" };
        if self.in_progress {
            return format!(
                "{} {} {}… ({}/{} done)",
                self.action.progress_label(),
                self.total,
                noun,
                self.succeeded + self.failed.len(),
                self.total,
            );
        }
        if self.failed.is_empty() {
            format!("{} {} {noun}", self.action.past_label(), self.succeeded)
        } else if self.succeeded == 0 {
            format!(
                "{} failed for {} of {} {noun}",
                self.action.past_label(),
                self.failed.len(),
                self.total,
            )
        } else {
            format!(
                "{} {} of {} {noun} ({} failed)",
                self.action.past_label(),
                self.succeeded,
                self.total,
                self.failed.len(),
            )
        }
    }
}
