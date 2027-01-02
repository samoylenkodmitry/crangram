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

#[test]
fn interrupted_scheduled_edits_only_resume_against_the_same_revision() {
    use crangram_client::ScheduledRecovery;
    for conflict in [false, true] {
        let at = i32::try_from(schedule_now() + 3600).expect("future");
        let mut original = message(12, at, "Server", TOPIC);
        content(&mut original).schedule_repeat_period = Some(DAY);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::clone(&sent);
        let mut app = forum_with(move |query| {
            if messages::GetScheduledHistory::from_bytes(query).is_ok() {
                return history(&original);
            }
            if let Ok(req) = messages::EditMessage::from_bytes(query) {
                assert_eq!(req.id, 12);
                assert_eq!(req.schedule_repeat_period, Some(DAY));
                assert_eq!(req.schedule_date, Some(at));
                assert_eq!(req.message.as_deref(), Some("Revised"));
                let mut log = requests.lock().expect("edits");
                log.push(query.to_vec());
                if log.len() == 1 {
                    if conflict {
                        content(&mut original).date += DAY;
                    }
                    return Reply::Disconnect;
                }
                content(&mut original).message = "Revised".into();
                return Reply::Result(
                    types::Updates {
                        updates: vec![],
                        users: vec![],
                        chats: vec![],
                        date: 1,
                        seq: 1,
                    }
                    .to_bytes(),
                );
            }
            Reply::Silence
        });
        let row = open(&mut app);
        edit(&mut app, &row, "Revised");
        let restored = restart_and_open(&mut app);
        assert_eq!(restored.text.as_ref(), "Server");
        let recovery = restored.body.as_ref().expect("body").recovery.clone();
        assert_eq!(sent.lock().expect("log").len(), 1);
        assert!(app.client.snapshot_ref().interrupted_edits.is_empty());
        if conflict {
            assert_eq!(recovery, Some(ScheduledRecovery::Changed("Revised".into())));
            edit(&mut app, &restored, "Revised");
            assert_eq!(sent.lock().expect("log").len(), 1);
            app.client.dispatch(ClientCommand::Scheduled(
                CHAT,
                ScheduledAction::DiscardEdit(restored),
            ));
            app.client.tick();
            app.client
                .dispatch(ClientCommand::Scheduled(CHAT, ScheduledAction::Refresh));
            app.client.tick();
            let current = app.client.snapshot_ref().outbox.as_ref().expect("queue");
            assert_eq!(current.messages[0].text.as_ref(), "Server");
            assert!(
                current.messages[0]
                    .body
                    .as_ref()
                    .expect("body")
                    .recovery
                    .is_none()
            );
            assert_eq!(sent.lock().expect("log").len(), 1);
        } else {
            assert_eq!(recovery, Some(ScheduledRecovery::Resume("Revised".into())));
            edit(&mut app, &restored, "Revised");
            assert!(app.tick_until(|c| {
                c.snapshot_ref().outbox.as_ref().is_some_and(|s| {
                    s.status == OutboxStatus::Ready
                        && s.messages.iter().any(|m| {
                            m.text.as_ref() == "Revised"
                                && m.body.as_ref().is_some_and(|b| b.recovery.is_none())
                        })
                })
            }));
            let log = sent.lock().expect("log");
            assert_eq!(log.len(), 2);
            assert_eq!(log[0], log[1]);
        }
    }
}

#[test]
fn closing_then_reopening_the_queue_keeps_the_outstanding_edit_in_flight() {
    let at = i32::try_from(schedule_now() + 3600).expect("future");
    let row = message(12, at, "Before", TOPIC);
    let sent = Arc::new(Mutex::new(0));
    let count = Arc::clone(&sent);
    let mut app = forum_with(move |query| {
        if messages::GetScheduledHistory::from_bytes(query).is_ok() {
            return history(&row);
        }
        if messages::EditMessage::from_bytes(query).is_ok() {
            *lock(&count) += 1;
        }
        Reply::Silence
    });
    let first = open(&mut app);
    edit(&mut app, &first, "After");
    for action in [ScheduledAction::Close, ScheduledAction::Open] {
        app.client.dispatch(ClientCommand::Scheduled(CHAT, action));
        app.client.tick();
    }
    let view = app.client.snapshot_ref().outbox.as_ref().expect("outbox");
    assert_eq!(view.status, OutboxStatus::Updating(first.id));
    edit(&mut app, &first, "After");
    assert_eq!(*lock(&sent), 1);
}

fn restart_and_open(app: &mut SignedIn) -> ScheduledMessage {
    use crangram_client::{ConnectionStatus, TelegramClient};
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().connection, ConnectionStatus::Error(_))));
    app.client = TelegramClient::new();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .dialogs
            .iter()
            .any(|dialog| dialog.id == CHAT)
    }));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(app.tick_until(|c| !c.snapshot_ref().forum_topics.is_empty()));
    open(app)
}

#[test]
fn a_lost_caption_removal_only_resumes_on_the_original_photo() {
    use crangram_client::ScheduledRecovery;
    for replacement in [false, true] {
        let mut photo_row = message(12, ScheduleDate::WhenOnline.wire_date(), "Caption", TOPIC);
        content(&mut photo_row).media = Some(photo(77, 200));
        let mut app = forum_with(move |query| {
            if messages::GetScheduledHistory::from_bytes(query).is_ok() {
                return history(&photo_row);
            }
            if let Ok(request) = messages::EditMessage::from_bytes(query) {
                assert_eq!(request.message.as_deref(), Some(""));
                if replacement {
                    content(&mut photo_row).media = Some(photo(78, 200));
                }
                return Reply::Disconnect;
            }
            Reply::Silence
        });
        let row = open(&mut app);
        edit(&mut app, &row, "");
        let restored = restart_and_open(&mut app);
        assert_eq!(restored.date, ScheduleDate::WhenOnline);
        let body = restored.body.expect("caption");
        assert_eq!(body.text.as_ref(), "Caption");
        let expected = if replacement {
            ScheduledRecovery::Changed("".into())
        } else {
            ScheduledRecovery::Resume("".into())
        };
        assert_eq!(body.recovery, Some(expected));
        assert_eq!(body.accepts(""), !replacement);
    }
}

#[test]
fn received_edits_and_protected_items_do_not_offer_retry_after_restart() {
    for protected in [false, true] {
        let mut row = message(12, ScheduleDate::WhenOnline.wire_date(), "Original", TOPIC);
        content(&mut row).noforwards = protected;
        let mut app = forum_with(move |query| {
            if messages::GetScheduledHistory::from_bytes(query).is_ok() {
                return history(&row);
            }
            if let Ok(request) = messages::EditMessage::from_bytes(query) {
                if !protected {
                    content(&mut row).message = request.message.expect("edit");
                }
                return Reply::Disconnect;
            }
            Reply::Silence
        });
        let first = open(&mut app);
        edit(&mut app, &first, "Revised");
        let restored = restart_and_open(&mut app);
        assert_eq!(
            restored.text.as_ref(),
            if protected { "Original" } else { "Revised" }
        );
        assert!(restored.body.expect("body").recovery.is_none());
    }
}

#[test]
fn restart_retains_the_first_zone_only_for_the_same_delivery() {
    use cranpose_services::{
        ClockProvider, clear_platform_clock, set_platform_clock, unix_time_ms,
    };
    struct Zone(u64, i32);
    impl ClockProvider for Zone {
        fn unix_time_ms(&self) -> u64 {
            self.0
        }
        fn monotonic_nanos(&self) -> u64 {
            self.0 * 1_000_000
        }
        fn local_utc_offset_secs(&self, _: i64) -> Option<i32> {
            Some(self.1)
        }
    }
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            clear_platform_clock();
        }
    }
    for retimed in [false, true] {
        let at = i32::try_from(schedule_now() + 3600).expect("later");
        let mut original = message(12, at, "Original", TOPIC);
        content(&mut original).out = true;
        let mut app = forum_with(move |query| {
            if messages::GetScheduledHistory::from_bytes(query).is_ok() {
                return history(&original);
            }
            if messages::EditMessage::from_bytes(query).is_ok() {
                if retimed {
                    content(&mut original).date += DAY;
                }
                return Reply::Disconnect;
            }
            Reply::Silence
        });
        let now = unix_time_ms();
        let _restore = Restore;
        set_platform_clock(Arc::new(Zone(now, 3600)));
        let first = open(&mut app);
        assert_eq!(first.original_offset, Some(3600));
        edit(&mut app, &first, "Local change");
        set_platform_clock(Arc::new(Zone(now, -7200)));
        let reopened = restart_and_open(&mut app);
        assert_eq!(
            reopened.original_offset,
            Some(if retimed { -7200 } else { 3600 })
        );
    }
}

#[test]
fn a_new_quote_offset_invalidates_all_pending_actions_even_when_the_previews_match() {
    let at = i32::try_from(schedule_now() + 3600).expect("future");
    let mut row = message(12, at, "🦀 secret", TOPIC);
    let text = content(&mut row);
    let entities = vec![enums::MessageEntity::Spoiler(types::MessageEntitySpoiler {
        offset: 3,
        length: 6,
    })];
    text.entities = Some(entities.clone());
    let Some(enums::MessageReplyHeader::MessageReplyHeader(header)) = text.reply_to.as_mut() else {
        panic!("expected a topic reply");
    };
    header.reply_to_top_id = TOPIC;
    header.reply_to_msg_id = Some(187);
    header.quote = true;
    header.quote_text = Some("🦀 secret".into());
    header.quote_entities = Some(entities);
    header.quote_offset = Some(0);
    let mut app = forum_with(move |query| {
        if messages::GetScheduledHistory::from_bytes(query).is_ok() {
            let reply = history(&row);
            if let Some(enums::MessageReplyHeader::MessageReplyHeader(h)) =
                content(&mut row).reply_to.as_mut()
            {
                h.quote_offset = Some(12);
            }
            return reply;
        }
        assert!(messages::EditMessage::from_bytes(query).is_err());
        assert!(messages::SendScheduledMessages::from_bytes(query).is_err());
        assert!(messages::DeleteScheduledMessages::from_bytes(query).is_err());
        Reply::Silence
    });
    let reviewed = open(&mut app);
    assert_eq!(reviewed.context.topic_id, TOPIC);
    assert_eq!(reviewed.context.reply.as_deref(), Some("🦀 ••••••"));
    assert_eq!(reviewed.text.as_ref(), "🦀 ••••••");
    assert_eq!(
        reviewed.body.as_ref().expect("editable").text.as_ref(),
        "🦀 secret"
    );
    app.client
        .dispatch(ClientCommand::Scheduled(CHAT, ScheduledAction::Refresh));
    app.client.tick();
    let current = &app
        .client
        .snapshot_ref()
        .outbox
        .as_ref()
        .expect("queue")
        .messages[0];
    assert_eq!(reviewed.id, current.id);
    assert_eq!(reviewed.context.reply, current.context.reply);
    assert_ne!(
        reviewed.body.as_ref().expect("original").revision,
        current.body.as_ref().expect("changed").revision
    );
    for stale in [
        ScheduledAction::Delete(reviewed.clone()),
        ScheduledAction::SendNow(reviewed.clone()),
        ScheduledAction::Reschedule(reviewed.clone(), at + DAY),
        ScheduledAction::Edit {
            original: reviewed,
            text: "stale".into(),
        },
    ] {
        app.client.dispatch(ClientCommand::Scheduled(CHAT, stale));
        app.client.tick();
        assert_eq!(
            app.client
                .snapshot_ref()
                .outbox
                .as_ref()
                .expect("queue")
                .status,
            OutboxStatus::Ready
        );
    }
}
