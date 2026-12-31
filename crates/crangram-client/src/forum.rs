//! The topics of a forum, in the order of its list.

use std::collections::HashMap;

use crangram_tl::api::{enums, types};

use crate::{
    TopicHistory,
    model::{ChatMessage, ForumTopicSummary},
    updates::{
        ChatRecord, UserRecord, draft_text, extract_chat_message, format_time_label,
        message_preview,
    },
};

/// Builds the rows of `messages.getForumTopics`. Each row previews the last message of its topic.
#[must_use]
pub fn topic_rows(
    response: types::messages::ForumTopics,
    users: &HashMap<i64, UserRecord>,
    chats: &HashMap<i64, ChatRecord>,
    now_secs: i32,
) -> Vec<ForumTopicSummary> {
    let last: HashMap<i64, ChatMessage> = response
        .messages
        .iter()
        .filter_map(|message| extract_chat_message(message, users, chats, now_secs))
        .map(|extracted| (extracted.message.id, extracted.message))
        .collect();
    response
        .topics
        .into_iter()
        .filter_map(|topic| match topic {
            enums::ForumTopic::ForumTopic(topic) if !topic.hidden => Some(topic),
            _ => None,
        })
        .map(|topic| {
            let last = last.get(&i64::from(topic.top_message));
            ForumTopicSummary {
                draft: draft_text(topic.draft.as_ref()),
                id: topic.id,
                title: topic.title,
                top_message: topic.top_message,
                read_max_id: topic.read_inbox_max_id,
                unread_count: u32::try_from(topic.unread_count).unwrap_or(0),
                unread_mentions_count: u32::try_from(topic.unread_mentions_count.max(0))
                    .unwrap_or(0),
                unread_reactions_count: u32::try_from(topic.unread_reactions_count.max(0))
                    .unwrap_or(0),
                muted: topic
                    .notify_settings
                    .mute_until
                    .is_some_and(|until| until > now_secs),
                mute_override: topic.notify_settings.mute_until.is_some(),
                snooze_until: topic
                    .notify_settings
                    .mute_until
                    .filter(|until| *until > now_secs && *until < i32::MAX),
                pinned: topic.pinned,
                closed: topic.closed,
                colour: topic.icon_color.cast_unsigned() & 0x00FF_FFFF,
                preview: last.map_or_else(String::new, signed_preview),
                time_label: format_time_label(last.map_or(topic.date, |last| last.date), now_secs),
            }
        })
        .collect()
}

/// What a new message did to the rows of its forum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopicNews {
    /// The row of its topic shows it.
    Shown,
    /// No row has its topic. The forum has to be asked for its topics.
    UnknownTopic,
}

/// Shows a new message in the row of its topic and moves that row up to the pinned ones.
pub fn receive_message(
    rows: &mut [ForumTopicSummary],
    message: &ChatMessage,
    topic_id: i32,
    now_secs: i32,
) -> TopicNews {
    let Some(at) = rows.iter().position(|row| row.id == topic_id) else {
        return TopicNews::UnknownTopic;
    };
    let row = &mut rows[at];
    let Some(id) = i32::try_from(message.id)
        .ok()
        .filter(|&id| id > row.top_message)
    else {
        return TopicNews::Shown;
    };
    row.top_message = id;
    row.preview = signed_preview(message);
    row.time_label = format_time_label(message.date, now_secs);
    if message.outgoing {
        row.unread_count = 0;
        row.read_max_id = id;
    } else {
        row.unread_count = row.unread_count.saturating_add(1);
    }
    if !row.pinned {
        let first = rows
            .iter()
            .position(|row| !row.pinned)
            .map_or(at, |first| first.min(at));
        rows[first..=at].rotate_right(1);
    }
    TopicNews::Shown
}

/// Marks a topic read up to `message_id`. Returns how many messages that read, or `None` when
/// the topic was read that far before.
pub fn read_topic(rows: &mut [ForumTopicSummary], topic_id: i32, message_id: i32) -> Option<u32> {
    let row = rows
        .iter_mut()
        .find(|row| row.id == topic_id && row.read_max_id < message_id)?;
    row.read_max_id = message_id;
    Some(if message_id >= row.top_message {
        std::mem::take(&mut row.unread_count)
    } else {
        0
    })
}

/// The topic of a message of a forum.
#[must_use]
pub fn topic_of(message: &enums::Message) -> i32 {
    let reply = match message {
        enums::Message::Message(message) => message.reply_to.as_ref(),
        enums::Message::Service(message) => message.reply_to.as_ref(),
        enums::Message::Empty(_) => None,
    };
    match reply {
        Some(enums::MessageReplyHeader::MessageReplyHeader(reply)) if reply.forum_topic => reply
            .reply_to_top_id
            .or(reply.reply_to_msg_id)
            .unwrap_or(TopicHistory::GENERAL),
        _ => TopicHistory::GENERAL,
    }
}

fn signed_preview(message: &ChatMessage) -> String {
    let line = message_preview(message);
    if message.is_service {
        return line;
    }
    let author = if message.outgoing {
        "You"
    } else {
        message.sender_name.split_whitespace().next().unwrap_or("")
    };
    match (author.is_empty(), line.is_empty()) {
        (false, false) => format!("{author}: {line}"),
        _ => line,
    }
}
