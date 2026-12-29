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
