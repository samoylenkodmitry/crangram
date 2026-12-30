//! Scheduled edits use their own queue ID, never an ordinary message or composer draft.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, OutboxStatus, ScheduleDate, ScheduledAction, ScheduledField,
    ScheduledMessage, ScheduledOutbox, schedule_now,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::{
    forum::{DAY, FORUM, message},
    support::{Reply, SignedIn, blobs::lock, photo},
    topic_actions::forum_with,
};

const CHAT: ChatId = ChatId::Channel(FORUM);
const TOPIC: Option<i32> = Some(42);

fn history(row: &enums::Message) -> Reply {
    Reply::Result(
        types::messages::Messages {
            messages: vec![row.clone()],
            topics: vec![],
            users: vec![],
            chats: vec![],
        }
        .to_bytes(),
    )
}

fn open(app: &mut SignedIn) -> ScheduledMessage {
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: TOPIC,
    });
    app.client.tick();
    app.client
        .dispatch(ClientCommand::Scheduled(CHAT, ScheduledAction::Open));
    app.client.tick();
    let view = app
        .client
        .snapshot_ref()
        .outbox
        .as_ref()
        .expect("topic schedule");
    assert_eq!(view.status, OutboxStatus::Ready);
    view.messages[0].clone()
}

fn edit(app: &mut SignedIn, original: &ScheduledMessage, text: &str) {
    app.client.dispatch(ClientCommand::Scheduled(
        CHAT,
        ScheduledAction::Edit {
            original: original.clone(),
            text: text.into(),
        },
    ));
    app.client.tick();
}

fn content(row: &mut enums::Message) -> &mut types::Message {
    let enums::Message::Message(m) = row else {
        panic!("expected ordinary message")
    };
    m.out = true;
    m
}

#[test]
fn a_topic_edit_preserves_delivery_recurrence_and_utf16_ranges_and_refreshes_on_ack() {
    let at = i32::try_from(schedule_now() + 3600).expect("future");
    let mut row = message(12, at, "Hi 🦀 world", TOPIC);
    let body = content(&mut row);
    body.schedule_repeat_period = Some(DAY);
    body.invert_media = true;
    body.entities = Some(vec![enums::MessageEntity::Bold(types::MessageEntityBold {
        offset: 6,
        length: 5,
    })]);
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&sent);
    let mut app = forum_with(move |query| {
        if messages::GetScheduledHistory::from_bytes(query).is_ok() {
            return history(&row);
        }
        if let Ok(req) = messages::EditMessage::from_bytes(query) {
            let m = content(&mut row);
            m.message = req.message.clone().expect("text");
            m.entities = req.entities.clone();
            lock(&log).push(req);
            return Reply::Result(
                types::UpdateShort {
                    update: enums::Update::NewScheduledMessage(types::UpdateNewScheduledMessage {
                        message: row.clone(),
                    }),
                    date: at,
                }
                .to_bytes(),
            );
        }
        assert!(messages::SendMessage::from_bytes(query).is_err());
        Reply::Silence
    });
    let first = open(&mut app);
    let mut stale = first.clone();
    stale.date = ScheduleDate::WhenOnline;
    edit(&mut app, &stale, "other");
    edit(&mut app, &first, "  ");
    edit(&mut app, &first, &first.text);
    assert!(lock(&sent).is_empty());
    let text = "🦀 **Hi** 🦀 world";
    edit(&mut app, &first, text);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .outbox
            .as_ref()
            .is_some_and(|v| v.status == OutboxStatus::Ready)
    }));
    let view = app.client.snapshot_ref().outbox.as_ref().expect("outbox");
    assert_eq!(view.topic_id, TOPIC);
    assert_eq!(view.messages.len(), 1);
    assert_eq!(&*view.messages[0].text, text);
    assert_eq!(
        app.client.snapshot_ref().scheduled_send,
        crangram_client::ScheduledSend::Idle
    );
    let edits = lock(&sent);
    assert_eq!(edits.len(), 1);
    let req = &edits[0];
    assert!(matches!(&req.peer,enums::InputPeer::Channel(c) if c.channel_id==FORUM));
    assert!(req.invert_media);
    assert_eq!(
        (req.id, req.schedule_date, req.schedule_repeat_period),
        (12, Some(at), Some(DAY))
    );
    assert!(
        matches!(req.entities.as_deref(),Some([enums::MessageEntity::Bold(span)]) if (span.offset,span.length)==(13,5))
    );
}

#[test]
fn a_rejected_caption_removal_leaves_the_original_and_preserves_when_online() {
    let date = ScheduleDate::WhenOnline.wire_date();
    let mut row = message(12, date, "Original", TOPIC);
    content(&mut row).media = Some(photo(77, 200));
    let mut app = forum_with(move |query| {
        if messages::GetScheduledHistory::from_bytes(query).is_ok() {
            return history(&row);
        }
        if let Ok(req) = messages::EditMessage::from_bytes(query) {
            assert_eq!(req.message.as_deref(), Some(""));
            assert!(req.media.is_none());
            assert_eq!(req.schedule_date, Some(date));
            return Reply::Error(400, "MESSAGE_EDIT_TIME_EXPIRED".into());
        }
        Reply::Silence
    });
    let first = open(&mut app);
    assert_eq!(
        first.body.as_ref().expect("caption").field,
        ScheduledField::Caption
    );
    edit(&mut app, &first, "");
    let view = app.client.snapshot_ref().outbox.as_ref().expect("outbox");
    assert!(matches!(&view.status, OutboxStatus::Failed(_)));
    assert_eq!(view.messages, [first]);
}

#[test]
fn a_photo_label_is_never_copied_to_an_empty_caption_and_unsupported_formatting_is_read_only() {
    let mut queue = ScheduledOutbox::open_for(CHAT, TOPIC).expect("queue");
    let mut pic = message(12, 500, "", TOPIC);
    content(&mut pic).media = Some(photo(77, 200));
    let mut via_bot = message(13, 501, "Bot", TOPIC);
    content(&mut via_bot).via_bot_id = Some(7);
    let mut unknown = message(14, 502, "🦀", TOPIC);
    content(&mut unknown).entities = Some(vec![enums::MessageEntity::Unknown(
        types::MessageEntityUnknown {
            offset: 0,
            length: 2,
        },
    )]);
    for message in [pic, via_bot, unknown] {
        queue.apply_update(&enums::Update::NewScheduledMessage(
            types::UpdateNewScheduledMessage { message },
        ));
    }
    assert_eq!(queue.messages.len(), 3);
    let row = &queue.messages[0];
    assert!(!row.text.is_empty());
    let body = row.body.as_ref().expect("caption");
    assert!(body.text.is_empty());
    assert!(body.accepts("New caption"));
    assert!(queue.messages[1..].iter().all(|m| m.body.is_none()));
}

#[test]
fn a_scheduled_edit_moves_an_untouched_custom_emoji_but_never_transfers_its_id_to_replacement_text()
{
    for (text, expected) in [("🌙 🦀", Some((3, 2, 33))), ("ordinary text", None)] {
        let mut row = message(14, ScheduleDate::WhenOnline.wire_date(), "🦀", TOPIC);
        content(&mut row).entities = Some(vec![enums::MessageEntity::CustomEmoji(
            types::MessageEntityCustomEmoji {
                offset: 0,
                length: 2,
                document_id: 33,
            },
        )]);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&sent);
        let mut app = forum_with(move |query| {
            if messages::GetScheduledHistory::from_bytes(query).is_ok() {
                return history(&row);
            }
            if let Ok(req) = messages::EditMessage::from_bytes(query) {
                lock(&log).push(req);
            }
            Reply::Silence
        });
        let first = open(&mut app);
        edit(&mut app, &first, text);
        let edits = lock(&sent);
        assert_eq!(edits.len(), 1);
        let actual = match edits[0].entities.as_deref() {
            Some([enums::MessageEntity::CustomEmoji(span)]) => {
                Some((span.offset, span.length, span.document_id))
            }
            Some([]) | None => None,
            _ => panic!("unexpected formatting"),
        };
        assert_eq!(actual, expected);
    }
}
