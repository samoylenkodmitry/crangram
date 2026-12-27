//! Scheduled queues use peer-local IDs. Fixtures use the generated Telegram schema.

use crangram_client::{
    ChatId, OutboxStatus, ScheduleDate, ScheduleReceipt, ScheduledId, ScheduledOutbox,
    schedule_receipt, scheduled_timestamp,
};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, types},
};

const CHAT: ChatId = ChatId::Channel(7);

fn message(peer: i64, id: i32, date: i32, text: &str) -> enums::Message {
    let mut wire = TlWriter::new();
    wire.write_u32(types::Message::CONSTRUCTOR_ID);
    wire.write_u32(1 << 1);
    wire.write_u32(0);
    wire.write_i32(id);
    types::PeerChannel { channel_id: peer }.serialize_boxed(&mut wire);
    wire.write_i32(date);
    wire.write_str(text);
    enums::Message::from_bytes(wire.as_slice()).expect("valid scheduled message")
}

fn update(item: &impl TlSerialize) -> enums::Update {
    let mut wire = TlWriter::new();
    item.serialize_boxed(&mut wire);
    enums::Update::from_bytes(wire.as_slice()).expect("valid update")
}

fn response(update: &enums::Update) -> enums::Updates {
    let mut wire = TlWriter::new();
    wire.write_u32(types::UpdateShort::CONSTRUCTOR_ID);
    update.serialize_boxed(&mut wire);
    wire.write_i32(100);
    enums::Updates::from_bytes(wire.as_slice()).expect("valid response")
}

fn queued(peer: i64, id: i32, date: i32) -> enums::Update {
    update(&types::UpdateNewScheduledMessage {
        message: message(peer, id, date, "changed"),
    })
}

fn removed(peer: i64, id: i32) -> enums::Update {
    update(&types::UpdateDeleteScheduledMessages {
        peer: enums::Peer::Channel(types::PeerChannel { channel_id: peer }),
        messages: vec![id],
        sent_messages: Some(vec![123]),
    })
}

#[test]
fn history_is_peer_scoped_and_follows_server_updates() {
    let mut view = ScheduledOutbox::open(CHAT).expect("cloud schedule");
    let page = types::messages::Messages {
        messages: vec![
            message(7, 1, 400, "later"),
            message(7, 2, 300, "first"),
            message(8, 2, 150, "another chat"),
            message(7, 3, 0x7fff_fffe, "online"),
            message(7, 2, 300, "duplicate"),
        ],
        topics: Vec::new(),
        chats: Vec::new(),
        users: Vec::new(),
    };
    let mut wire = TlWriter::new();
    page.serialize_boxed(&mut wire);
    assert!(view.replace_history(
        enums::messages::Messages::from_bytes(wire.as_slice()).expect("scheduled history")
    ));
    assert_eq!(view.status, OutboxStatus::Ready);
    assert_eq!(view.messages.len(), 3);
    assert_eq!(view.messages[0].text.as_ref(), "first");
    assert_eq!(view.messages[2].date, ScheduleDate::WhenOnline);
    assert!(!view.apply_update(&queued(8, 1, 110)));
    assert!(!view.apply_update(&removed(8, 1)));
    assert_eq!(view.messages[1].text.as_ref(), "later");
    assert!(view.apply_update(&queued(7, 1, 200)));
    assert!(view.apply_update(&queued(7, 1, 200)));
    assert_eq!(view.messages.len(), 3);
    assert_eq!(view.messages[0].id, ScheduledId(1));
    assert_eq!(view.messages[0].text.as_ref(), "changed");
    assert_eq!(view.messages[0].date, ScheduleDate::At(200));
    assert!(view.apply_update(&removed(7, 1)));
    assert_eq!(view.messages.len(), 2);
    assert_eq!(view.messages[0].id, ScheduledId(2));
}

#[test]
fn only_a_matching_scheduled_update_confirms_queueing() {
    assert_eq!(
        schedule_receipt(CHAT, &response(&queued(7, 1, 200))),
        Some(ScheduleReceipt::Queued)
    );
    assert_eq!(schedule_receipt(CHAT, &response(&queued(8, 1, 200))), None);
    assert_eq!(schedule_receipt(CHAT, &response(&removed(7, 1))), None);
    let mut short = TlWriter::new();
    short.write_u32(types::UpdateShortSentMessage::CONSTRUCTOR_ID);
    short.write_u32(1 << 1);
    short.write_i32(8);
    short.write_i32(3);
    short.write_i32(1);
    short.write_i32(101);
    let immediate = enums::Updates::from_bytes(short.as_slice()).expect("short receipt");
    assert_eq!(
        schedule_receipt(CHAT, &immediate),
        Some(ScheduleReceipt::Sent)
    );
    let sent = update(&types::UpdateNewChannelMessage {
        message: message(7, 99, 101, "sent"),
        pts: 3,
        pts_count: 1,
    });
    assert_eq!(
        schedule_receipt(CHAT, &response(&sent)),
        Some(ScheduleReceipt::Sent)
    );
    let mut view = ScheduledOutbox::open(CHAT).expect("cloud schedule");
    assert!(!view.apply_update(&sent));
    assert!(view.messages.is_empty());
}

#[test]
fn secret_chats_and_immediate_or_reserved_timestamps_are_excluded() {
    assert!(ScheduledOutbox::open(ChatId::Secret(7)).is_none());
    assert_eq!(scheduled_timestamp(110, 100), Some(110));
    for at in [i64::MIN, 99, 109, 0x7fff_fffe, 0x7fff_ffff, i64::MAX] {
        assert_eq!(scheduled_timestamp(at, 100), None);
    }
}

#[test]
fn when_online_requires_visible_presence_in_a_private_human_chat() {
    use crangram_client::{SendDeliveryMode, updates::extract_user_record};
    let eligible = |flags: u32, status: &dyn TlSerialize| {
        let mut wire = TlWriter::new();
        wire.write_u32(types::User::CONSTRUCTOR_ID);
        wire.write_u32(flags | (1 << 6));
        wire.write_u32(0);
        wire.write_i64(10);
        status.serialize_boxed(&mut wire);
        if flags & (1 << 14) != 0 {
            wire.write_i32(1);
        }
        let user = enums::User::from_bytes(wire.as_slice()).expect("Telegram user");
        extract_user_record(&user, 300)
            .expect("user record")
            .can_send_when_online()
    };
    let offline = types::UserStatusOffline { was_online: 100 };
    assert!(eligible(0, &offline));
    assert!(!eligible(1 << 10, &offline), "Saved Messages");
    assert!(!eligible(1 << 14, &offline), "bot");
    assert!(!eligible(0, &types::UserStatusRecently { by_me: false }));
    assert!(!eligible(0, &types::UserStatusOnline { expires: 400 }));
    assert_eq!(
        SendDeliveryMode::WhenOnline
            .schedule_date()
            .map(ScheduleDate::wire_date),
        Some(0x7fff_fffe)
    );
    assert_eq!(SendDeliveryMode::Silent.schedule_date(), None);
}
