//! A live close, deletion or change to General can arrive before a requested page.

use std::collections::{HashMap, HashSet};

use crangram_tl::api::{enums, types};

use super::{ForumList, Page};
use crate::{ChatId, TopicClosedState, TopicHistory, updates::peer_to_chat_id};

#[derive(Default)]
struct Topic {
    mine: bool,
    author: Option<ChatId>,
    closed: bool,
}

#[derive(Default)]
pub(super) struct Posting {
    topics: HashMap<i32, Topic>,
    deleted: HashSet<i32>,
    changed: HashSet<i32>,
    visibility_changed: bool,
}

impl Posting {
    pub(super) fn begin_page(&mut self) {
        self.changed.clear();
        self.visibility_changed = false;
    }

    pub(super) fn remove(&mut self, id: i32) {
        self.topics.remove(&id);
        self.deleted.insert(id);
    }
}

impl ForumList {
    pub(super) fn note_edit(
        &mut self,
        id: i32,
        closed: Option<TopicClosedState>,
        visibility: Option<crate::GeneralTopicVisibility>,
    ) {
        if let Some(state) = closed {
            self.posting.topics.entry(id).or_default().closed = state == TopicClosedState::Close;
            if matches!(self.page, Page::Loading(_)) {
                self.posting.changed.insert(id);
            }
        }
        if visibility.is_some()
            && id == TopicHistory::GENERAL
            && matches!(self.page, Page::Loading(_))
        {
            self.posting.visibility_changed = true;
        }
    }

    pub(super) fn reconcile_posting(&mut self, response: &mut types::messages::ForumTopics) {
        for item in &mut response.topics {
            let topic = match item {
                enums::ForumTopic::Deleted(row) => {
                    self.posting.remove(row.id);
                    continue;
                }
                enums::ForumTopic::ForumTopic(row) => row,
            };
            if self.posting.deleted.contains(&topic.id) {
                continue;
            }
            let known = self.posting.topics.entry(topic.id).or_default();
            known.mine = topic.my;
            known.author = Some(peer_to_chat_id(&topic.from_id));
            if self.posting.changed.contains(&topic.id) {
                topic.closed = known.closed;
            } else {
                known.closed = topic.closed;
            }
            if topic.id == TopicHistory::GENERAL && self.posting.visibility_changed {
                topic.hidden = self.general_hidden;
            }
        }
        response.topics.retain(|topic| match topic {
            enums::ForumTopic::ForumTopic(row) => !self.posting.deleted.contains(&row.id),
            enums::ForumTopic::Deleted(_) => true,
        });
    }

    pub(crate) fn posting_restriction(
        &self,
        id: i32,
        chat: &crate::updates::ChatRecord,
        viewer: Option<i64>,
    ) -> Option<&'static str> {
        if self.posting.deleted.contains(&id) {
            return Some("This topic was deleted.");
        }
        if id == TopicHistory::GENERAL && self.general_hidden {
            return Some("General is hidden.");
        }
        let topic = self.posting.topics.get(&id)?;
        let owner = topic.mine || viewer.is_some_and(|uid| topic.author == Some(ChatId::User(uid)));
        (topic.closed && !chat.can_manage_topics && !owner).then_some("This topic is closed.")
    }
}
