use core::{cmp::Reverse, num::NonZeroI32};

use crate::{PinnedMessageSummary, SearchPhase};

/// Snapshot metadata for the active chat or forum topic's pinned messages list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinnedListState {
    /// Total pinned messages reported by Telegram (at least the loaded count).
    pub total_count: u32,
    /// Loading or failure phase of the pinned list fetch.
    pub phase: SearchPhase,
    /// Pagination offset ID for loading older pinned messages, if more remain.
    pub next_offset: Option<NonZeroI32>,
    /// Whether the current user has permission to pin or unpin messages here.
    pub can_pin: bool,
    /// Whether the top pinned banner is locally dismissed for the current latest pin.
    pub banner_dismissed: bool,
    /// Whether an unpin-all request is currently in flight.
    pub unpinning_all: bool,
    /// Last readable error from loading or modifying pinned messages.
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PinnedScope {
    pub(crate) chat_key: i64,
    pub(crate) topic_id: Option<i32>,
}

impl PinnedScope {
    pub(crate) const fn new(chat_key: i64, topic_id: Option<i32>) -> Self {
        Self { chat_key, topic_id }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PinnedBucket {
    pub(crate) items: Vec<PinnedMessageSummary>,
    pub(crate) total_count: u32,
    pub(crate) phase: SearchPhase,
    pub(crate) next_offset: Option<NonZeroI32>,
    pub(crate) dismissed_head_id: Option<i64>,
    pub(crate) unpinning_all: bool,
    pub(crate) error: Option<String>,
}

impl PinnedBucket {
    pub(crate) fn banner_dismissed(&self) -> bool {
        let Some(head_id) = self.items.first().map(|item| item.message_id) else {
            return false;
        };
        self.dismissed_head_id
            .is_some_and(|dismissed| head_id <= dismissed)
    }

    pub(crate) fn to_state(&self, can_pin: bool) -> PinnedListState {
        PinnedListState {
            total_count: self.total_count.max(self.items.len() as u32),
            phase: self.phase,
            next_offset: self.next_offset,
            can_pin,
            banner_dismissed: self.banner_dismissed(),
            unpinning_all: self.unpinning_all,
            error: self.error.clone(),
        }
    }

    pub(crate) fn clear_dismissal_if_newer(&mut self) {
        let Some(head_id) = self.items.first().map(|item| item.message_id) else {
            self.dismissed_head_id = None;
            return;
        };
        if self
            .dismissed_head_id
            .is_some_and(|dismissed| head_id > dismissed)
        {
            self.dismissed_head_id = None;
        }
    }

    pub(crate) fn sort_and_dedup(&mut self) {
        self.items.sort_by_key(|item| Reverse(item.message_id));
        self.items.dedup_by_key(|item| item.message_id);
        self.clear_dismissal_if_newer();
    }
}
