use core::{cmp::Reverse, num::NonZeroI32};
use std::sync::Arc;

use crate::{
    model::{ChatMessage, ChatSearchHit, InChatSearchState},
    updates::message_preview,
};

/// Progress of a Telegram search. Local results remain available during a request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchPhase {
    /// No request is pending.
    #[default]
    Ready,
    /// Telegram has yet to return this page.
    Loading,
    /// The client has no connection for this search.
    Offline,
    /// Telegram rejected the search or returned an invalid response.
    Failed,
}

/// Identifies the query behind a set of remote results.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectorySearch {
    /// Trimmed query sent to Telegram.
    pub query: String,
    /// Progress for this query.
    pub phase: SearchPhase,
}

impl DirectorySearch {
    pub(crate) fn start(query: String) -> Self {
        Self {
            phase: if query.is_empty() {
                SearchPhase::Ready
            } else {
                SearchPhase::Offline
            },
            query,
        }
    }
}

impl InChatSearchState {
    /// Searches the complete cached history, in reverse timeline order.
    /// Secret message IDs are random and cannot be used to determine recency.
    #[must_use]
    pub fn local(query: &str, history: &[ChatMessage]) -> Self {
        Self::in_history(query, history, None)
    }

    /// Restricts local results to the current topic when it shares a parent chat cache.
    #[must_use]
    pub fn in_history(
        query: &str,
        history: &[ChatMessage],
        topic: Option<&crate::TopicHistory>,
    ) -> Self {
        Self::filtered(query.into(), history, topic)
    }

    /// Computes the initial matches from this chat or the selected topic.
    #[must_use]
    pub fn filtered(
        mut query: crate::ChatQuery,
        history: &[ChatMessage],
        topic: Option<&crate::TopicHistory>,
    ) -> Self {
        query.text.truncate(query.text.trim_end().len());
        let leading = query.text.len() - query.text.trim_start().len();
        query.text.drain(..leading);
        let needle = query.text.to_lowercase();
        let active = !query.is_empty();
        let hits: Vec<_> = history
            .iter()
            .rev()
            .filter(|message| active && query.filters.matches(message))
            .filter(|message| topic.is_none_or(|topic| topic.contains(message.id)))
            .filter_map(|message| {
                let preview = message_preview(message);
                if !needle.is_empty()
                    && !message.text.to_lowercase().contains(&needle)
                    && !preview.to_lowercase().contains(&needle)
                {
                    return None;
                }
                Some(ChatSearchHit {
                    message_id: message.id,
                    sender_name: message.sender_name.clone(),
                    preview,
                    time_label: message.time_label.clone(),
                })
            })
            .collect();
        Self {
            query,
            phase: SearchPhase::Ready,
            next_offset: None,
            total_count: hits.len() as u32,
            hits: Arc::new(hits),
        }
    }

    /// Applies a response to a pending page. The first page replaces cached local matches.
    /// Overlapping pages advance only when Telegram returns older message IDs.
    pub fn apply_page(&mut self, mut page: Vec<ChatSearchHit>, total: u32) {
        if self.phase != SearchPhase::Loading {
            return;
        }
        let cursor = self.next_offset.take();
        page.retain(|hit| {
            i32::try_from(hit.message_id)
                .is_ok_and(|id| id > 0 && cursor.is_none_or(|offset| id < offset.get()))
        });
        page.sort_unstable_by_key(|hit| Reverse(hit.message_id));
        page.dedup_by_key(|hit| hit.message_id);
        let oldest = page
            .last()
            .and_then(|hit| NonZeroI32::new(hit.message_id as i32));
        if cursor.is_none() {
            self.hits = Arc::new(page);
        } else {
            Arc::make_mut(&mut self.hits).append(&mut page);
        }
        let loaded = self.hits.len() as u32;
        if total > loaded {
            self.next_offset = oldest;
        }
        self.total_count = if self.next_offset.is_some() {
            total
        } else {
            loaded
        };
        self.phase = SearchPhase::Ready;
    }
}
