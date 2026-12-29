use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, types},
};

pub(super) const FORUM: i64 = 700;

pub(super) fn message(id: i32, date: i32, text: &str, topic: Option<i32>) -> enums::Message {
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

pub(super) const DAY: i32 = 86_400;
pub(super) fn topic(id: i32, title: &str, last: i32, flags: u32) -> enums::ForumTopic {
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

pub(super) fn page(count: i32, topics: Vec<enums::ForumTopic>) -> types::messages::ForumTopics {
    let messages = topics
        .iter()
        .filter_map(|item| match item {
            enums::ForumTopic::ForumTopic(t) => Some(message(
                t.top_message,
                DAY + t.top_message,
                "preview",
                Some(t.id),
            )),
            enums::ForumTopic::Deleted(_) => None,
        })
        .collect();
    types::messages::ForumTopics {
        order_by_create_date: false,
        top_icons: None,
        count,
        topics,
        messages,
        chats: vec![],
        users: vec![],
        pts: 1,
    }
}
