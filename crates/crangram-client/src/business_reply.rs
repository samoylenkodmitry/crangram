//! Automatic replies for the signed-in Telegram Business account.
use crate::ShortcutId;

/// Telegram applies these filters together and optionally inverts the result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BusinessAudience {
    /// Include existing conversations in the selection.
    pub existing_chats: bool,
    /// Include new conversations in the selection.
    pub new_chats: bool,
    /// Include contacts in the selection.
    pub contacts: bool,
    /// Include other people in the selection.
    pub non_contacts: bool,
    /// Explicitly selected private correspondents.
    pub users: Vec<i64>,
    /// Send to everyone outside the selection.
    pub exclude_selected: bool,
}

impl BusinessAudience {
    /// Number of selected categories and individual chats, before inversion.
    #[must_use]
    pub fn filter_count(&self) -> usize {
        [
            self.new_chats,
            self.existing_chats,
            self.contacts,
            self.non_contacts,
        ]
        .into_iter()
        .filter(|b| *b)
        .count()
            + self.users.len()
    }

    /// Distinguishes everyone from an empty selection.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.exclude_selected && self.filter_count() == 0
    }
}

/// Schedule for an automatic absence reply. Custom ranges use Unix seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AwaySchedule {
    /// Respond at any time.
    Always,
    /// Follow the account's published opening hours.
    OutsideWorkHours,
    /// Respond only within a specific interval.
    Custom {
        /// First instant in the period.
        start: i32,
        /// End of the period.
        end: i32,
    },
}

/// Timing of the selected shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplyTiming {
    /// Welcome first contacts and returning correspondents.
    Greeting {
        /// Days without a message before sending another greeting.
        inactive_days: i32,
    },
    /// Reply on the chosen absence schedule.
    Away {
        /// Schedule maintained by Telegram.
        schedule: AwaySchedule,
        /// Limit replies to times when all clients are offline.
        offline_only: bool,
    },
}

impl ReplyTiming {
    /// Inactivity periods accepted by Telegram.
    pub const GREETING_DAYS: [i32; 4] = [7, 14, 21, 28];

    /// Identifies the greeting slot independently of the chosen inactivity period.
    #[must_use]
    pub const fn is_greeting(self) -> bool {
        matches!(self, Self::Greeting { .. })
    }
}

/// One rule as loaded from the owner's profile or edited in Settings.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BusinessReply {
    /// Messages to send.
    pub shortcut: ShortcutId,
    /// Recipients of the automatic reply.
    pub audience: BusinessAudience,
    /// Trigger for this rule.
    pub timing: ReplyTiming,
}

/// A change based on the version of the rule that the owner saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BusinessReplyChange {
    /// Create or replace one rule.
    Save {
        /// Rule from the last profile read, if enabled.
        previous: Option<BusinessReply>,
        /// Content approved by the owner.
        rule: BusinessReply,
    },
    /// Disable only the reviewed rule.
    Disable(BusinessReply),
}

impl BusinessReplyChange {
    pub(crate) fn reviewed(&self) -> Option<&BusinessReply> {
        match self {
            Self::Save { previous, .. } => previous.as_ref(),
            Self::Disable(current) => Some(current),
        }
    }

    pub(crate) fn timing(&self) -> ReplyTiming {
        match self {
            Self::Save { rule, .. } | Self::Disable(rule) => rule.timing,
        }
    }
}
