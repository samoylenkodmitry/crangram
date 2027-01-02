//! Telegram forum list pagination. The server may send a short page at any offset.

mod posting;

use std::collections::{HashMap, HashSet};

use crangram_tl::api::{enums, functions, types};

use crate::{
    ChatMessage, ForumTopicSummary,
    forum::{TopicNews, receive_message, topic_rows},
    updates::{ChatRecord, UserRecord, message_date, peer_to_chat_id},
};

const PAGE_SIZE: i32 = 40;

/// The part of the list requested by the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForumRequest {
    /// Open the forum or update its first page.
    Refresh,
    /// Continue at the server cursor or retry the failed request.
    Continue,
}

/// State of the footer in the vertical topic list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ForumPaging {
    /// Every topic has arrived.
    #[default]
    Complete,
    /// The list can request another page.
    More {
        /// The last server topic, including a hidden General topic.
        after_topic: i32,
    },
    /// The client has a request in flight.
    Loading,
    /// The previous page failed. An explicit retry uses the same offset.
    Retry,
}

#[derive(Clone, Copy)]
struct Offset {
    date: i32,
    message: i32,
    topic: i32,
}

impl Offset {
    fn last(response: &types::messages::ForumTopics) -> Option<Self> {
        let last = response.topics.iter().rev().find_map(|item| match item {
            enums::ForumTopic::ForumTopic(topic) => Some(topic),
            enums::ForumTopic::Deleted(_) => None,
        })?;
        let date = if response.order_by_create_date {
            last.date
        } else {
            let peer = peer_to_chat_id(&last.peer);
            response
                .messages
                .iter()
                .filter_map(message_date)
                .find_map(|(chat, id, date)| {
                    (chat == peer && id == last.top_message).then_some(date)
                })
                .unwrap_or_default()
        };
        Some(Self {
            date,
            message: last.top_message,
            topic: last.id,
        })
    }
}

#[derive(Default)]
enum Page {
    #[default]
    Complete,
    Next(Offset),
    Loading(Option<Offset>),
    Failed(Option<Offset>),
}

/// Rows and the continuation of a single forum. Live reordering never changes the cursor.
#[derive(Default)]
pub struct ForumList {
    pub(crate) rows: Vec<ForumTopicSummary>,
    seen: HashSet<i32>,
    // A page may have been built before a message arrived on the updates stream.
    live: HashSet<i32>,
    general_hidden: bool,
    posting: posting::Posting,
    page: Page,
}

impl ForumList {
    /// The visible topics in server order.
    #[must_use]
    pub fn rows(&self) -> &[ForumTopicSummary] {
        &self.rows
    }

    /// Whether the built-in General topic (`id == 1`) is hidden in this forum.
    #[must_use]
    pub const fn is_general_hidden(&self) -> bool {
        self.general_hidden
    }

    /// Updates a topic's title, closed state, or hidden state after server acknowledgement or live update.
    pub fn apply_edit(
        &mut self,
        topic_id: i32,
        title: Option<&str>,
        closed: Option<crate::TopicClosedState>,
        hidden: Option<crate::GeneralTopicVisibility>,
    ) {
        self.note_edit(topic_id, closed, hidden);
        if topic_id == crate::TopicHistory::GENERAL
            && let Some(vis) = hidden
        {
            self.general_hidden = vis == crate::GeneralTopicVisibility::Hide;
            if self.general_hidden {
                self.rows.retain(|r| r.id != topic_id);
                return;
            }
        }
        if let Some(row) = self.rows.iter_mut().find(|r| r.id == topic_id) {
            if let Some(new_title) = title {
                new_title.clone_into(&mut row.title);
            }
            if let Some(st) = closed {
                row.closed = st == crate::TopicClosedState::Close;
            }
        }
    }

    /// Updates a topic's pinned flag and keeps pinned topics grouped at the top of the list.
    pub fn apply_pin(&mut self, topic_id: i32, action: crate::TopicPinAction) {
        let Some(pos) = self.rows.iter().position(|r| r.id == topic_id) else {
            return;
        };
        let pinned = action == crate::TopicPinAction::Pin;
        self.rows[pos].pinned = pinned;
        let row = self.rows.remove(pos);
        if pinned {
            self.rows.insert(0, row);
        } else {
            let first_unpinned = self
                .rows
                .iter()
                .position(|r| !r.pinned)
                .unwrap_or(self.rows.len());
            self.rows.insert(first_unpinned, row);
        }
    }

    /// Reorders pinned topics to match `order`, leaving unpinned topics in place.
    pub fn apply_pinned_order(&mut self, order: &[i32]) {
        let mut pinned_map: HashMap<i32, ForumTopicSummary> = HashMap::new();
        let mut unpinned = Vec::new();
        for mut row in self.rows.drain(..) {
            if order.contains(&row.id) {
                row.pinned = true;
                pinned_map.insert(row.id, row);
            } else if row.pinned {
                pinned_map.insert(row.id, row);
            } else {
                unpinned.push(row);
            }
        }
        for &id in order {
            if let Some(row) = pinned_map.remove(&id) {
                self.rows.push(row);
            }
        }
        let mut remaining: Vec<ForumTopicSummary> = pinned_map.into_values().collect();
        remaining.sort_by_key(|r| std::cmp::Reverse(r.top_message));
        self.rows.extend(remaining);
        self.rows.extend(unpinned);
    }

    /// Removes a deleted topic from the list.
    pub fn remove_topic(&mut self, topic_id: i32) {
        self.posting.remove(topic_id);
        self.rows.retain(|r| r.id != topic_id);
        self.seen.remove(&topic_id);
        self.live.remove(&topic_id);
    }

    /// Shows a message from the updates stream while the list is open.
    pub fn observe(&mut self, message: &ChatMessage, topic_id: i32, now_secs: i32) -> TopicNews {
        let change = receive_message(&mut self.rows, message, topic_id, now_secs);
        if change == TopicNews::Shown && matches!(self.page, Page::Loading(_)) {
            self.live.insert(topic_id);
        }
        change
    }

    /// The current list state.
    #[must_use]
    pub fn paging(&self) -> ForumPaging {
        match self.page {
            Page::Complete => ForumPaging::Complete,
            Page::Next(offset) => ForumPaging::More {
                after_topic: offset.topic,
            },
            Page::Loading(_) => ForumPaging::Loading,
            Page::Failed(_) => ForumPaging::Retry,
        }
    }

    /// Builds at most one request at a time. A retry carries the original three offsets.
    pub fn request(
        &mut self,
        peer: enums::InputPeer,
        action: ForumRequest,
    ) -> Option<functions::messages::GetForumTopics> {
        let offset = match (&self.page, action) {
            (Page::Loading(_), _) => return None,
            (_, ForumRequest::Refresh) => None,
            (Page::Complete, ForumRequest::Continue) => return None,
            (Page::Next(value), ForumRequest::Continue) => Some(*value),
            (Page::Failed(value), ForumRequest::Continue) => *value,
        };
        if action == ForumRequest::Refresh {
            self.live.clear();
        }
        self.posting.begin_page();
        self.page = Page::Loading(offset);
        Some(functions::messages::GetForumTopics {
            peer,
            q: None,
            icon_emoji_id: None,
            closed: None,
            offset_date: offset.map_or(0, |o| o.date),
            offset_id: offset.map_or(0, |o| o.message),
            offset_topic: offset.map_or(0, |o| o.topic),
            limit: PAGE_SIZE,
        })
    }

    /// Releases an interrupted request and keeps the loaded rows.
    pub fn fail(&mut self) {
        if let Page::Loading(offset) = self.page {
            self.page = Page::Failed(offset);
        }
    }

    /// Applies one server page. A refresh keeps the older cached rows in place until
    /// the server reaches them. Local drafts take precedence over delayed responses.
    pub fn apply_page(
        &mut self,
        mut response: types::messages::ForumTopics,
        users: &HashMap<i64, UserRecord>,
        chats: &HashMap<i64, ChatRecord>,
        now_secs: i32,
        draft: impl Fn(i32) -> Option<String>,
    ) {
        let Page::Loading(offset) = self.page else {
            return;
        };
        if offset.is_none() {
            self.seen.clear();
        }
        let total = usize::try_from(response.count).unwrap_or_default();
        let last = Offset::last(&response);
        self.reconcile_posting(&mut response);
        let mut new_ids = HashSet::new();
        let mut removed = HashSet::new();
        for item in &response.topics {
            match item {
                enums::ForumTopic::ForumTopic(topic) => {
                    if self.seen.insert(topic.id) {
                        new_ids.insert(topic.id);
                    }
                    if topic.hidden {
                        removed.insert(topic.id);
                        if topic.id == crate::TopicHistory::GENERAL {
                            self.general_hidden = true;
                        }
                    } else if topic.id == crate::TopicHistory::GENERAL {
                        self.general_hidden = false;
                    }
                }
                enums::ForumTopic::Deleted(topic) => {
                    removed.insert(topic.id);
                    self.seen.remove(&topic.id);
                }
            }
        }
        // Repeating an offset must never cause an automatic request loop.
        self.page = match last {
            Some(end) if self.seen.len() < total && new_ids.contains(&end.topic) => Page::Next(end),
            _ => Page::Complete,
        };
        let mut incoming = topic_rows(response, users, chats, now_secs);
        incoming.retain_mut(|row| {
            if !new_ids.remove(&row.id) || removed.contains(&row.id) {
                return false;
            }
            if let Some(text) = draft(row.id) {
                row.draft = Some(text);
            }
            true
        });
        self.merge_rows(incoming, &removed);
    }

    fn merge_rows(&mut self, mut incoming: Vec<ForumTopicSummary>, removed: &HashSet<i32>) {
        let positions: HashMap<_, _> = incoming
            .iter()
            .enumerate()
            .map(|(at, row)| (row.id, at))
            .collect();
        self.rows.retain_mut(|old| {
            if removed.contains(&old.id) {
                self.live.remove(&old.id);
                return false;
            }
            let Some(&at) = positions.get(&old.id) else {
                return self.seen.contains(&old.id) || !matches!(self.page, Page::Complete);
            };
            let row = &mut incoming[at];
            if self.live.contains(&old.id) && old.top_message > row.top_message {
                row.top_message = old.top_message;
                row.preview = std::mem::take(&mut old.preview);
                row.time_label = std::mem::take(&mut old.time_label);
                row.unread_count = old.unread_count;
            } else {
                self.live.remove(&old.id);
            }
            if old.read_max_id > row.read_max_id {
                row.read_max_id = old.read_max_id;
                if old.top_message == row.top_message {
                    row.unread_count = old.unread_count;
                }
            }
            false
        });
        let start = self
            .rows
            .iter()
            .position(|row| !self.seen.contains(&row.id))
            .unwrap_or(self.rows.len());
        self.rows.splice(start..start, incoming);
        if !self.live.is_empty() {
            // Keep the server order inside the pinned and untouched sections.
            self.rows.sort_by_key(|row| {
                let live = !row.pinned && self.live.contains(&row.id);
                (
                    !row.pinned,
                    !live,
                    live.then_some(std::cmp::Reverse(row.top_message)),
                )
            });
        }
        if matches!(self.page, Page::Complete) {
            self.live.clear();
        }
    }
}
