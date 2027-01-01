//! Thread navigation and membership within the shared chat history.

use std::collections::HashSet;

use crangram_tl::api::{enums, functions};

use crate::{
    ChatId,
    history_page::HistoryPage,
    updates::{message_date, peer_to_chat_id},
};

pub(crate) const CONTEXT_LIMIT: i32 = 40;
pub(crate) const CONTEXT_ADD_OFFSET: i32 = -12;

/// A topic view over the parent chat's message cache. Switching topics
/// drops the index without discarding messages or downloaded media.
pub struct TopicHistory {
    pub(crate) chat: ChatId,
    pub(crate) topic_id: i32,
    anchor: Option<i32>,
    page: HistoryPage,
    ids: HashSet<i64>,
}

impl TopicHistory {
    /// Telegram reserves topic 1 for the ordinary messages of a forum.
    /// See <https://core.telegram.org/api/forum>.
    pub const GENERAL: i32 = 1;

    /// Builds a thread view at the latest page or around a linked post.
    #[must_use]
    pub fn new(chat: ChatId, topic_id: i32, anchor: Option<i32>) -> Self {
        Self {
            chat,
            topic_id,
            anchor,
            page: HistoryPage::Latest,
            ids: HashSet::new(),
        }
    }

    /// Loads only replies to the thread root. The offset identifies the
    /// linked post independently of that root.
    #[must_use]
    pub fn request(&self, peer: enums::InputPeer) -> functions::messages::GetReplies {
        functions::messages::GetReplies {
            peer,
            msg_id: self.topic_id,
            offset_id: self.anchor.map_or_else(
                || self.page.offset().unwrap_or_default(),
                |post| post.saturating_add(1),
            ),
            offset_date: 0,
            add_offset: if self.anchor.is_some() {
                CONTEXT_ADD_OFFSET
            } else {
                0
            },
            limit: CONTEXT_LIMIT,
            max_id: 0,
            min_id: 0,
            hash: 0,
        }
    }

    /// Returns whether an older page can be requested.
    #[must_use]
    pub fn has_more(&self) -> bool {
        self.page.offset().is_some()
    }

    pub(crate) fn seek(&mut self, post: Option<i32>) {
        self.anchor = post;
        self.page = HistoryPage::Latest;
    }

    pub(crate) fn cancel_seek(&mut self) {
        self.anchor = None;
    }

    pub(crate) fn anchor(&self) -> Option<i32> {
        self.anchor
    }

    /// Records one GetReplies response. Some replies lack a reply header.
    /// A live update never changes the next older page offset.
    pub fn apply_page(
        &mut self,
        messages: &[enums::Message],
        extent: crate::HistoryExtent,
    ) -> Option<i32> {
        self.page.advance(self.chat, messages, extent);
        for message in messages {
            if let Some((peer, id, _)) = message_date(message)
                && peer == self.chat
            {
                self.include(i64::from(id));
            }
        }
        self.anchor.take()
    }

    /// Records a live or cached reply only if both the peer and thread match.
    pub fn observe(&mut self, message: &enums::Message) {
        let (peer, id, reply) = match message {
            enums::Message::Message(m) => (&m.peer_id, m.id, m.reply_to.as_ref()),
            enums::Message::Service(m) => (&m.peer_id, m.id, m.reply_to.as_ref()),
            _ => return,
        };
        if peer_to_chat_id(peer) != self.chat {
            return;
        }
        if belongs(self.chat, self.topic_id, reply) {
            self.include(i64::from(id));
        }
    }

    /// Checks whether a cached message belongs to this topic.
    #[must_use]
    pub fn contains(&self, id: i64) -> bool {
        self.ids.contains(&id)
    }

    pub(crate) fn include(&mut self, id: i64) {
        self.ids.insert(id);
    }

    pub(crate) fn dismiss(&mut self, local_id: i64) {
        self.ids.remove(&local_id);
    }

    pub(crate) fn promote(&mut self, local_id: i64, id: i64) {
        if self.ids.remove(&local_id) {
            self.include(id);
        }
    }
}

pub(crate) fn belongs(chat: ChatId, topic: i32, reply: Option<&enums::MessageReplyHeader>) -> bool {
    if topic == TopicHistory::GENERAL {
        !matches!(reply, Some(enums::MessageReplyHeader::MessageReplyHeader(h)) if h.forum_topic)
    } else {
        matches!(reply, Some(enums::MessageReplyHeader::MessageReplyHeader(h))
            if matches_thread(h, chat, topic))
    }
}

pub(crate) fn matches_thread(
    h: &crangram_tl::api::types::MessageReplyHeader,
    chat: ChatId,
    root: i32,
) -> bool {
    if let Some(parent) = h.reply_to_top_id {
        return parent == root;
    }
    h.reply_to_msg_id == Some(root)
        && h.reply_to_peer_id
            .as_ref()
            .is_none_or(|id| peer_to_chat_id(id) == chat)
}
