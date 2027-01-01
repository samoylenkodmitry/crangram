//! Permission-aware chat history deletion scopes, audience selection, and auto-delete timers.

use crate::{ChatId, SearchDates};

/// Standard Telegram auto-delete timer presets in seconds alongside display labels.
pub const AUTO_DELETE_PRESETS: &[(i32, &str)] = &[
    (0, "Off"),
    (86_400, "1 day"),
    (604_800, "1 week"),
    (2_678_400, "1 month"),
    (31_536_000, "1 year"),
];

/// Scope of messages removed by a chat history deletion request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryDeleteScope {
    /// Clear the entire conversation history up to the latest message.
    #[default]
    All,
    /// Clear messages within the selected inclusive UTC date range.
    DateRange(SearchDates),
}

/// Audience affected by a chat history deletion request, bounded by Telegram permissions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryDeleteAudience {
    /// Remove history only for the current account (`revoke = false` / `for_everyone = false`).
    #[default]
    SelfOnly,
    /// Also delete for the peer or all participants (`revoke = true` / `for_everyone = true`).
    Everyone,
}

/// Audiences that Telegram supports for individual messages in this conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessageDeletionRights {
    /// The account can remove just its copy.
    pub for_me: bool,
    /// The account can revoke incoming as well as outgoing messages.
    pub for_everyone: bool,
    /// The account can revoke messages it authored.
    pub own_messages: bool,
}

impl MessageDeletionRights {
    /// Recheck each row. A batch must have a single audience and no pending cloud sends.
    pub fn permits(
        self,
        chat: ChatId,
        audience: HistoryDeleteAudience,
        row: &crate::ChatMessage,
    ) -> bool {
        if !chat.is_secret() && !i32::try_from(row.id).is_ok_and(|id| id > 0) {
            return false;
        }
        match audience {
            HistoryDeleteAudience::SelfOnly => self.for_me,
            HistoryDeleteAudience::Everyone => {
                self.for_everyone || (self.own_messages && row.outgoing)
            }
        }
    }
}

/// Request to clear chat history with optional UTC date bounds and audience selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryDeleteRequest {
    /// Target conversation.
    pub chat: ChatId,
    /// Full history or inclusive UTC day bounds.
    pub scope: HistoryDeleteScope,
    /// Desired audience, clamped to `SelfOnly` when the peer or role forbids revoking.
    pub audience: HistoryDeleteAudience,
}

/// Permission-aware history deletion and auto-delete timer capabilities for a chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryCleanupCapabilities {
    /// Whether revoking history for the peer or all participants is permitted.
    pub can_revoke_for_everyone: bool,
    /// Whether Telegram supports UTC date-range deletion for this chat type.
    pub can_delete_date_range: bool,
    /// Whether the logged-in user can change this chat's auto-delete timer.
    pub can_set_auto_delete: bool,
    /// Current per-chat auto-delete timer in seconds (`0` means disabled).
    pub auto_delete_ttl: i32,
}

/// Account-wide default auto-delete timer applied to newly created chats.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DefaultHistoryTtlState {
    /// Default auto-delete period in seconds (`0` means disabled).
    pub period: i32,
    /// Whether the current setting has been loaded from Telegram.
    pub loaded: bool,
    /// Whether a fetch or save RPC is currently in flight.
    pub loading: bool,
    /// Last error returned by Telegram, if any.
    pub error: Option<String>,
}

/// Formats an auto-delete TTL duration in seconds into a compact human-readable label.
#[must_use]
pub fn format_auto_delete_ttl(seconds: i32) -> String {
    if seconds <= 0 {
        return "Off".to_owned();
    }
    for &(preset, label) in AUTO_DELETE_PRESETS {
        if preset == seconds {
            return label.to_owned();
        }
    }
    if seconds % 86_400 == 0 {
        let days = seconds / 86_400;
        return if days == 1 {
            "1 day".to_owned()
        } else {
            format!("{days} days")
        };
    }
    if seconds % 3_600 == 0 {
        let hours = seconds / 3_600;
        return if hours == 1 {
            "1 hour".to_owned()
        } else {
            format!("{hours} hours")
        };
    }
    if seconds % 60 == 0 {
        let mins = seconds / 60;
        return if mins == 1 {
            "1 min".to_owned()
        } else {
            format!("{mins} mins")
        };
    }
    format!("{seconds}s")
}
