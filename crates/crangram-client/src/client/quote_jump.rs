//! Verify a foreign reply in its own history before leaving the reader's current page.

use crangram_tl::api::enums;

use super::{
    TelegramClient, chat_tools, discussion,
    social::{self, Destination},
};
use crate::{ChatId, DiscussionTarget, model::DirtySlices};

const MESSAGE_UNAVAILABLE: &str = "The original message is unavailable";
const CHAT_UNAVAILABLE: &str = "The original conversation is unavailable";

/// The tapped message can disappear while its original is loading.
#[derive(Clone, Copy)]
pub(crate) struct Origin {
    chat: ChatId,
    message: i64,
    discussion: Option<DiscussionTarget>,
    topic: Option<i32>,
}

impl Origin {
    fn parent(self, c: &TelegramClient) -> Option<(ChatId, i64)> {
        if !c.app_lock.admits_content()
            || self.chat.is_secret()
            || self.discussion != c.discussion.as_ref().map(|session| session.view.target)
            || self.topic != c.topic_id()
        {
            return None;
        }
        let row = if self.discussion.is_some() {
            discussion::find_message(c, self.chat, self.message)?
        } else {
            if c.active_chat != Some(self.chat) {
                return None;
            }
            c.messages
                .get(&self.chat.stable_key())?
                .iter()
                .find(|row| row.id == self.message)?
        };
        let parent = row.reply_preview.as_ref()?.source.as_ref()?;
        Some((
            parent.chat,
            i64::from(parent.message_id.filter(|id| *id > 0)?),
        ))
    }

    pub(super) fn current(self, c: &TelegramClient, chat: ChatId, target: i64) -> bool {
        self.parent(c) == Some((chat, target))
    }

    pub(super) fn failed(self, c: &mut TelegramClient, chat: ChatId, target: i64) {
        if self.current(c, chat, target) {
            unavailable(c);
        }
    }
}

/// Check both the peer reference and current permission before accepting history.
pub(super) fn accessible(c: &TelegramClient, chat: ChatId) -> bool {
    match chat {
        ChatId::Channel(id) => {
            c.channel_access_hash(id).is_some()
                && !c
                    .chats
                    .get(&id)
                    .is_some_and(|peer| peer.is_channel && peer.history_forbidden)
        }
        ChatId::Group(id) => c
            .chats
            .get(&id)
            .is_some_and(|peer| !peer.is_channel && !peer.history_forbidden),
        ChatId::User(id) => c.session.user_id == Some(id) || c.access_hash_for(chat) != 0,
        ChatId::Secret(_) => false,
    }
}

pub(super) fn check_access(c: &mut TelegramClient, chat: ChatId) -> bool {
    let allowed = accessible(c, chat);
    if !allowed {
        c.status_banner = Some(CHAT_UNAVAILABLE.into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
    allowed
}

pub(super) fn unavailable(c: &mut TelegramClient) {
    c.status_banner = Some(MESSAGE_UNAVAILABLE.into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(super) fn open(c: &mut TelegramClient, chat: ChatId, message: i64) {
    let origin = Origin {
        chat,
        message,
        discussion: c.discussion.as_ref().map(|session| session.view.target),
        topic: c.topic_id(),
    };
    let Some((original, id)) = origin.parent(c) else {
        return;
    };
    chat_tools::cancel_jump(c);
    if !check_access(c, original) {
        return;
    }
    if c.link.is_ready() {
        chat_tools::request_jump(c, original, id, Some(origin));
    } else {
        reveal(c, original, id, None);
    }
}

pub(super) fn reveal(
    c: &mut TelegramClient,
    chat: ChatId,
    id: i64,
    original: Option<&enums::Message>,
) {
    if c.messages
        .get(&chat.stable_key())
        .is_some_and(|rows| rows.iter().any(|row| row.id == id))
    {
        if matches!(
            c.status_banner.as_deref(),
            Some(MESSAGE_UNAVAILABLE | CHAT_UNAVAILABLE)
        ) {
            c.status_banner = None;
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
        // Only the original wire message identifies its thread. A cached preview
        // alone cannot distinguish General from a reply in a named topic.
        let destination = if let ChatId::Channel(channel) = chat
            && c.chats.get(&channel).is_some_and(|peer| peer.is_forum)
            && let Some(row) = original
            && let Ok(message_id) = i32::try_from(id)
        {
            let topic_id = match row {
                enums::Message::Service(service)
                    if matches!(service.action, enums::MessageAction::TopicCreate(_)) =>
                {
                    message_id
                }
                _ => crate::forum::topic_of(row),
            };
            Destination::Topic {
                topic_id,
                message_id,
            }
        } else {
            Destination::Post(id)
        };
        social::open_destination(c, chat, destination);
    } else {
        unavailable(c);
    }
}
