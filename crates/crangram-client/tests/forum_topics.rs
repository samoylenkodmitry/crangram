//! The topic rows of a forum: what Telegram sends, what a new message changes and what is read.

use std::collections::HashMap;

use crangram_client::{
    ChatMessage, ForumTopicSummary, TopicHistory,
    forum::{TopicNews, read_topic, receive_message, topic_of, topic_rows},
    updates::extract_chat_message,
};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, types},
};

const FORUM: i64 = 700;
const DAY: i32 = 86_400;

fn message(id: i32, date: i32, text: &str, topic: Option<i32>) -> enums::Message {
    let mut wire = TlWriter::new();
    wire.write_u32(types::Message::CONSTRUCTOR_ID);
    wire.write_u32(if topic.is_some() { 1 << 3 } else { 0 });
    wire.write_u32(0);
    wire.write_i32(id);
    types::PeerChannel { channel_id: FORUM }.serialize_boxed(&mut wire);
    if let Some(topic) = topic {
        wire.write_u32(types::MessageReplyHeader::CONSTRUCTOR_ID);
        wire.write_u32((1 << 3) | (1 << 4));
        wire.write_i32(topic);
    }
    wire.write_i32(date);
    wire.write_str(text);
    enums::Message::from_bytes(wire.as_slice()).expect("message")
}

fn chat_message(id: i32, date: i32, text: &str, topic: i32) -> (enums::Message, ChatMessage) {
    let raw = message(id, date, text, Some(topic));
    let mut shown = extract_chat_message(&raw, &HashMap::new(), &HashMap::new(), date)
        .expect("chat message")
        .message;
    shown.sender_name = "Alice Smith".into();
    (raw, shown)
}

fn topic(id: i32, title: &str, last: i32, flags: u32) -> enums::ForumTopic {
    let mut wire = TlWriter::new();
    wire.write_u32(types::ForumTopic::CONSTRUCTOR_ID);
    wire.write_u32(flags);
    wire.write_i32(id);
    wire.write_i32(DAY);
    types::PeerChannel { channel_id: FORUM }.serialize_boxed(&mut wire);
    wire.write_str(title);
    wire.write_i32(0x6F_B9_F0);
    wire.write_i32(last);
    wire.write_i32(last - 2);
    wire.write_i32(0);
    wire.write_i32(2);
    wire.write_i32(0);
    wire.write_i32(0);
    wire.write_i32(0);
    types::PeerUser { user_id: 5 }.serialize_boxed(&mut wire);
    wire.write_u32(types::PeerNotifySettings::CONSTRUCTOR_ID);
    wire.write_u32(0);
    enums::ForumTopic::from_bytes(wire.as_slice()).expect("topic")
}

const PINNED: u32 = 1 << 3;
const HIDDEN: u32 = 1 << 6;

fn rows() -> Vec<ForumTopicSummary> {
    let response = types::messages::ForumTopics {
        order_by_create_date: false,
        top_icons: None,
        count: 4,
        topics: vec![
            topic(TopicHistory::GENERAL, "General", 90, HIDDEN),
            topic(42, "Rules", 60, PINNED),
            topic(61, "Questions", 80, 0),
            topic(77, "Releases", 70, 0),
        ],
        messages: vec![message(80, 3 * DAY, "How do I start?\nThanks", Some(61))],
        chats: vec![],
        users: vec![],
        pts: 1,
    };
    topic_rows(response, &HashMap::new(), &HashMap::new(), 3 * DAY + 60)
}

fn ids(rows: &[ForumTopicSummary]) -> Vec<i32> {
    rows.iter().map(|row| row.id).collect()
}

#[test]
fn a_row_previews_the_last_message_and_a_hidden_topic_has_no_row() {
    let rows = rows();
    assert_eq!(ids(&rows), [42, 61, 77]);
    let asked = &rows[1];
    assert!(asked.preview.ends_with("How do I start?"), "{asked:?}");
    assert_eq!(asked.time_label, "00:00");
    assert_eq!((asked.unread_count, asked.read_max_id), (2, 78));
    assert_eq!(asked.colour, 0x6F_B9_F0);
    assert!(rows[0].pinned && !asked.pinned);
}

#[test]
fn a_new_message_moves_its_topic_under_the_pinned_ones() {
    let mut rows = rows();
    let (raw, shown) = chat_message(91, 3 * DAY, "0.34 is out", 77);
    assert_eq!(topic_of(&raw), 77);
    let news = receive_message(&mut rows, &shown, 77, 3 * DAY + 60);
    assert_eq!(news, TopicNews::Shown);
    assert_eq!(ids(&rows), [42, 77, 61]);
    assert_eq!(rows[1].preview, "Alice: 0.34 is out");
    assert_eq!((rows[1].unread_count, rows[1].top_message), (3, 91));

    // An older message that comes late changes nothing.
    let (_, late) = chat_message(65, 2 * DAY, "late", 77);
    receive_message(&mut rows, &late, 77, 3 * DAY + 60);
    assert_eq!(rows[1].preview, "Alice: 0.34 is out");
    assert_eq!(
        receive_message(&mut rows, &shown, 500, 3 * DAY + 60),
        TopicNews::UnknownTopic
    );
}

#[test]
fn a_topic_is_read_once_and_only_its_own_messages_leave_the_count() {
    let mut rows = rows();
    assert_eq!(read_topic(&mut rows, 61, 79), Some(0));
    assert_eq!(rows[1].unread_count, 2);
    assert_eq!(read_topic(&mut rows, 61, 80), Some(2));
    assert_eq!(read_topic(&mut rows, 61, 80), None);
    assert_eq!(rows.iter().map(|row| row.unread_count).sum::<u32>(), 4);
}

#[test]
fn a_message_without_a_topic_belongs_to_the_general_one() {
    assert_eq!(
        topic_of(&message(9, DAY, "hello", None)),
        TopicHistory::GENERAL
    );
}
