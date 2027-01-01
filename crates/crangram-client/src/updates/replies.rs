//! Telegram delivers a separate copy to @replies when the user is not a group member.
//! https://core.telegram.org/api/discussion#replies

use std::collections::HashMap;

use crangram_tl::api::{enums, types};

use super::{UserRecord, peer_to_chat_id};
use crate::ChatId;

impl UserRecord {
    pub(crate) fn is_replies(&self) -> bool {
        // The server owns this service username. Display names and forwarded names are untrusted.
        !self.is_self
            && (self
                .username
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case("replies"))
                || self
                    .usernames
                    .iter()
                    .any(|name| name.active && name.username.eq_ignore_ascii_case("replies")))
    }
}

pub(crate) fn inbox(m: &types::Message, users: &HashMap<i64, UserRecord>) -> Option<ChatId> {
    if m.out || m.from_scheduled {
        return None;
    }
    let ChatId::User(peer) = peer_to_chat_id(&m.peer_id) else {
        return None;
    };
    let sender = m
        .from_id
        .as_ref()
        .map_or(ChatId::User(peer), peer_to_chat_id);
    let ChatId::User(id) = sender else {
        return None;
    };
    // Live updates can address self. Dialog history can address the inbox directly.
    (users.get(&id)?.is_replies() && (peer == id || users.get(&peer).is_some_and(|u| u.is_self)))
        .then_some(sender)
}

pub(crate) struct Comment {
    pub(crate) group: i64,
    pub(crate) root: i32,
    pub(crate) id: i32,
}

pub(crate) fn comment(m: &types::Message) -> Option<Comment> {
    let forwarded = m.fwd_from.as_ref()?;
    let enums::MessageReplyHeader::MessageReplyHeader(reply) = m.reply_to.as_ref()? else {
        return None;
    };
    if reply.forum_topic || reply.reply_to_scheduled || forwarded.imported {
        return None;
    }
    let ChatId::Channel(group) = peer_to_chat_id(reply.reply_to_peer_id.as_ref()?) else {
        return None;
    };
    let id = forwarded.saved_from_msg_id?;
    let parent = reply.reply_to_msg_id?;
    let root = reply.reply_to_top_id.unwrap_or(parent);
    if group <= 0 || root <= 0 || root > parent || parent >= id {
        return None;
    }
    Some(Comment { group, root, id })
}
