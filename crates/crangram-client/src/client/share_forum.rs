//! Recipient review must not open a chat, update its read marker or change its draft.

use std::sync::Arc;

use super::{DraftTarget, TelegramClient, expressions};
use crate::{ChatId, DirtySlices, ForumPaging, ShareForum, ShareTopic};

fn forum(c: &TelegramClient, chat: ChatId) -> bool {
    matches!(chat, ChatId::Channel(id) if c.chats.get(&id).is_some_and(|record| record.is_forum))
}

pub(super) fn review(c: &mut TelegramClient, chat: Option<ChatId>) {
    let recipient = chat.filter(|&chat| forum(c, chat));
    if c.share_forum == recipient && recipient.is_none() {
        return;
    }
    c.share_forum = recipient;
    if let Some(chat) = recipient {
        expressions::fetch_forum_topics(c, chat);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn snapshot(c: &TelegramClient) -> Option<Arc<ShareForum>> {
    let chat = c.share_forum?;
    let list = c.forum_topics.get(&chat.stable_key());
    let topics = list
        .into_iter()
        .flat_map(|list| list.rows())
        .filter(|row| {
            DraftTarget {
                chat,
                topic_id: Some(row.id),
            }
            .topic_restriction(c)
            .is_none()
        })
        .map(|row| ShareTopic {
            id: row.id,
            title: row.title.clone(),
        })
        .collect();
    Some(Arc::new(ShareForum {
        chat,
        topics,
        paging: list.map_or(ForumPaging::Retry, crate::ForumList::paging),
    }))
}

pub(super) fn accepts(c: &TelegramClient, target: DraftTarget) -> bool {
    let key = target.chat.stable_key();
    let saved = matches!(target.chat, ChatId::User(id) if c.session.user_id == Some(id));
    if !target.valid()
        || target.topic_restriction(c).is_some()
        || (!saved
            && !c
                .dialogs
                .get(&key)
                .is_some_and(|d| d.can_post && !d.pending_secret_request))
    {
        return false;
    }
    if !forum(c, target.chat) {
        return target.topic_id.is_none();
    }
    c.forum_topics.get(&key).is_some_and(|list| {
        list.rows()
            .iter()
            .any(|topic| Some(topic.id) == target.topic_id)
    })
}
