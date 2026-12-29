use std::collections::{HashSet, VecDeque};

/// Kind of unread conversation alert jump queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnreadAlertKind {
    /// Unread `@mention` or reply targeting the logged-in user.
    Mentions,
    /// Unread reaction added to one of the logged-in user's messages.
    Reactions,
}

/// Snapshot summary of unread mentions and unread reactions for the active chat or topic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnreadAlertsState {
    /// Unread mentions remaining in the active chat or forum topic.
    pub unread_mentions: u32,
    /// Unread reactions remaining in the active chat or forum topic.
    pub unread_reactions: u32,
    /// Whether loading or clearing unread mentions is currently in flight.
    pub mentions_busy: bool,
    /// Whether loading or clearing unread reactions is currently in flight.
    pub reactions_busy: bool,
    /// Last readable error from loading or clearing unread mentions or reactions.
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct UnreadAlertScope {
    pub(crate) chat_key: i64,
    pub(crate) topic_id: Option<i32>,
}

impl UnreadAlertScope {
    pub(crate) const fn new(chat_key: i64, topic_id: Option<i32>) -> Self {
        Self { chat_key, topic_id }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct UnreadAlertBucket {
    pub(crate) mentions_count: u32,
    pub(crate) reactions_count: u32,
    pub(crate) mention_ids: VecDeque<i32>,
    pub(crate) known_mentions: HashSet<i32>,
    pub(crate) reaction_ids: VecDeque<i32>,
    pub(crate) known_reactions: HashSet<i32>,
    pub(crate) reactions_next_offset: i32,
    pub(crate) mentions_busy: bool,
    pub(crate) reactions_busy: bool,
    pub(crate) error: Option<String>,
}

impl UnreadAlertBucket {
    pub(crate) fn to_state(&self) -> UnreadAlertsState {
        UnreadAlertsState {
            unread_mentions: self.mentions_count,
            unread_reactions: self.reactions_count,
            mentions_busy: self.mentions_busy,
            reactions_busy: self.reactions_busy,
            error: self.error.clone(),
        }
    }

    pub(crate) fn mark_busy(&mut self, kind: UnreadAlertKind) {
        match kind {
            UnreadAlertKind::Mentions => self.mentions_busy = true,
            UnreadAlertKind::Reactions => self.reactions_busy = true,
        }
    }

    pub(crate) fn clear_busy(&mut self, kind: UnreadAlertKind) {
        match kind {
            UnreadAlertKind::Mentions => self.mentions_busy = false,
            UnreadAlertKind::Reactions => self.reactions_busy = false,
        }
    }

    pub(crate) const fn is_busy(&self, kind: UnreadAlertKind) -> bool {
        match kind {
            UnreadAlertKind::Mentions => self.mentions_busy,
            UnreadAlertKind::Reactions => self.reactions_busy,
        }
    }
}
