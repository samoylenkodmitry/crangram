//! Public commands against the in-memory Telegram transport.
use crangram_client::{
    AttachmentOptions, ChatId, ClientCommand, LinkPreview, OutboxStatus, ScheduleRepeat,
    ScheduledAction, ScheduledMessage, ScheduledSend, SendDeliveryMode, client::DraftTarget,
    schedule_now,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{EditMessage, GetDialogs, GetScheduledHistory, SendMedia, SendMessage},
            upload::SaveFilePart,
        },
        types,
    },
};

use super::{
    forum::message,
    support::{CHAT, Reply, SignedIn, user::account},
};

const WEEK: i32 = 7 * 86_400;

fn queued_row(at: i32, period: Option<i32>) -> enums::Message {
    let mut row = message(51, at, "Weekly notes", None);
    let enums::Message::Message(item) = &mut row else {
        panic!("message")
    };
    let ChatId::User(id) = CHAT else {
        panic!("private chat")
    };
    item.peer_id = enums::Peer::User(types::PeerUser { user_id: id });
    item.out = true;
    item.schedule_repeat_period = period;
    row
}

fn queued(at: i32, period: Option<i32>) -> Reply {
    let row = queued_row(at, period);
    Reply::Result(
        types::UpdateShort {
            update: enums::Update::NewScheduledMessage(types::UpdateNewScheduledMessage {
                message: row,
            }),
            date: at,
        }
        .to_bytes(),
    )
}

fn text(delivery_mode: SendDeliveryMode) -> ClientCommand {
    ClientCommand::SendText {
        chat: CHAT,
        text: "Weekly notes".into(),
        entities: vec![],
        reply_to_id: None,
        quote: None,
        preview: LinkPreview::Automatic,
        delivery_mode,
    }
}

fn file(delivery: SendDeliveryMode) -> ClientCommand {
    ClientCommand::SendAttachment {
        target: DraftTarget {
            chat: CHAT,
            topic_id: None,
        },
        options: AttachmentOptions {
            delivery,
            ..Default::default()
        },
        file_name: "notes.txt".into(),
        mime_type: "text/plain".into(),
        bytes: b"Weekly notes".to_vec(),
        caption: "Weekly notes".into(),
    }
}

fn app(at: i32, premium: bool, ack: Option<i32>) -> SignedIn {
    let mut app = SignedIn::new(move |data| {
        if GetDialogs::from_bytes(data).is_ok() {
            return account(premium);
        }
        if SaveFilePart::from_bytes(data).is_ok() {
            assert!(premium, "ineligible upload");
            return Reply::Result(true.to_bytes());
        }
        let (date, period) = if let Ok(req) = SendMessage::from_bytes(data) {
            (req.schedule_date, req.schedule_repeat_period)
        } else if let Ok(req) = SendMedia::from_bytes(data) {
            assert!(!req.clear_draft);
            (req.schedule_date, req.schedule_repeat_period)
        } else {
            return Reply::Silence;
        };
        assert!(premium, "ineligible delivery");
        assert_eq!((date, period), (Some(at), Some(WEEK)));
        queued(at, ack)
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .profile
            .as_ref()
            .is_some_and(|me| me.first_name == "Me" && me.premium == premium)
    }));
    app
}

fn weekly() -> (i32, SendDeliveryMode) {
    let at = i32::try_from(schedule_now() + 3600).expect("future");
    (
        at,
        SendDeliveryMode::Recurring {
            at,
            every: ScheduleRepeat::Weekly,
        },
    )
}

#[test]
fn scheduled_text_requires_the_requested_queue_id_time_and_repeat_condition() {
    let (at, _) = weekly();
    for (assigned, offset, period, expected) in [
        (51, 0, None, ScheduledSend::Confirmed),
        (52, 0, None, ScheduledSend::Failed),
        (51, 60, None, ScheduledSend::Failed),
        (51, 0, Some(WEEK), ScheduledSend::Failed),
    ] {
        let mut app = SignedIn::new(move |data| {
            if GetDialogs::from_bytes(data).is_ok() {
                return account(true);
            }
            let Ok(req) = SendMessage::from_bytes(data) else {
                return Reply::Silence;
            };
            assert_eq!(req.schedule_date, Some(at));
            Reply::Result(
                types::Updates {
                    updates: vec![
                        enums::Update::MessageId(types::UpdateMessageId {
                            random_id: req.random_id,
                            id: assigned,
                        }),
                        enums::Update::NewScheduledMessage(types::UpdateNewScheduledMessage {
                            message: queued_row(at + offset, period),
                        }),
                    ],
                    users: vec![],
                    chats: vec![],
                    date: at,
                    seq: 1,
                }
                .to_bytes(),
            )
        });
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .profile
                .as_ref()
                .is_some_and(|me| me.premium)
        }));
        app.client.dispatch(text(SendDeliveryMode::Scheduled(at)));
        assert!(app.tick_until(|c| c.snapshot_ref().scheduled_send == expected));
    }
}

#[test]
fn recurring_text_requires_the_requested_interval_in_the_server_reply() {
    let (at, mode) = weekly();
    for ack in [None, Some(86_400), Some(WEEK)] {
        let mut app = app(at, true, ack);
        app.client.dispatch(text(mode));
        let expect = if ack == Some(WEEK) {
            ScheduledSend::Confirmed
        } else {
            ScheduledSend::Failed
        };
        assert!(app.tick_until(|c| c.snapshot_ref().scheduled_send == expect));
        assert!(app.client.snapshot_ref().active_messages.is_empty());
    }
}

#[test]
fn recurring_document_keeps_the_interval_through_upload_and_checks_the_receipt() {
    let (at, mode) = weekly();
    for ack in [None, Some(WEEK)] {
        let mut app = app(at, true, ack);
        app.client.dispatch(file(mode));
        let expect = if ack == Some(WEEK) {
            "Attachment scheduled"
        } else {
            "Telegram did not confirm the attachment."
        };
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|s| s.starts_with(expect))
        }));
        assert!(app.client.snapshot_ref().active_messages.is_empty());
    }
}

#[test]
fn ineligible_recurring_commands_cannot_become_one_time_sends() {
    let (at, mode) = weekly();
    for cmd in [text(mode), file(mode)] {
        let mut app = app(at, false, None);
        app.client.dispatch(cmd);
        assert!(app.tick_until(|c| c.snapshot_ref().status_banner.as_deref()
            == Some("Repeating messages require Telegram Premium.")));
        assert!(app.client.snapshot_ref().active_messages.is_empty());
    }
}

#[test]
fn server_intervals_are_fixed_day_counts() {
    assert_eq!(
        ScheduleRepeat::ALL.map(ScheduleRepeat::seconds),
        [1, 7, 14, 30, 91, 182, 365].map(|days| days * 86_400)
    );
}

fn open_queue(mut app: SignedIn) -> (SignedIn, ScheduledMessage) {
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .profile
            .as_ref()
            .is_some_and(|p| p.first_name == "Me")
    }));
    dispatch(&mut app, ScheduledAction::Open);
    let view = app.client.snapshot_ref().outbox.as_ref().expect("schedule");
    assert_eq!(view.status, OutboxStatus::Ready);
    let original = view.messages[0].clone();
    (app, original)
}

fn dispatch(app: &mut SignedIn, action: ScheduledAction) {
    app.client.dispatch(ClientCommand::Scheduled(CHAT, action));
    app.client.tick();
}

fn receive_refreshed_queue(app: &mut SignedIn) -> &crangram_client::ScheduledOutbox {
    let view = app.client.snapshot_ref().outbox.as_ref().expect("outbox");
    assert_eq!(
        view.status,
        OutboxStatus::Loading,
        "the edit receipt alone must not confirm a change"
    );
    app.client.tick();
    app.client
        .snapshot_ref()
        .outbox
        .as_deref()
        .expect("refreshed outbox")
}

fn history(row: enums::Message) -> Reply {
    Reply::Result(
        types::messages::Messages {
            messages: vec![row],
            topics: vec![],
            users: vec![],
            chats: vec![],
        }
        .to_bytes(),
    )
}

#[test]
fn queued_repeat_changes_preserve_the_next_delivery_and_check_server_history() {
    use ScheduleRepeat::{Daily, Weekly};
    let (at, _) = weekly();
    for (before, every, actual, date) in [
        (None, Some(Weekly), Some(WEEK), at),
        (Some(WEEK), Some(Daily), Some(Daily.seconds()), at),
        (Some(WEEK), None, None, at),
        (Some(WEEK), None, Some(WEEK), at),
        (None, Some(Weekly), Some(WEEK), at + 60),
        (Some(WEEK), Some(Daily), None, at),
    ] {
        let mut edited = false;
        let expected = every.map(ScheduleRepeat::seconds);
        let app = SignedIn::new(move |data| {
            if GetDialogs::from_bytes(data).is_ok() {
                return account(true);
            }
            if GetScheduledHistory::from_bytes(data).is_ok() {
                let mut row = if edited {
                    queued_row(date, actual)
                } else {
                    queued_row(at, before)
                };
                if let enums::Message::Message(m) = &mut row {
                    m.invert_media = true;
                }
                return history(row);
            }
            if let Ok(req) = EditMessage::from_bytes(data) {
                assert!(!edited);
                assert_eq!(req.id, 51);
                assert!(req.invert_media);
                assert!(req.message.is_none() && req.entities.is_none() && req.media.is_none());
                assert_eq!(
                    (req.schedule_date, req.schedule_repeat_period),
                    (Some(at), expected)
                );
                edited = true;
                // The edit response alone must not override a different authoritative queue.
                return queued(at, expected);
            }
            assert!(SendMessage::from_bytes(data).is_err());
            Reply::Silence
        });
        let (mut app, original) = open_queue(app);
        dispatch(&mut app, ScheduledAction::SetRepeat { original, every });
        let view = receive_refreshed_queue(&mut app);
        assert_eq!(view.messages[0].repeat_period, actual);
        assert_eq!(
            view.messages[0].date,
            crangram_client::ScheduleDate::At(date)
        );
        assert_eq!(view.messages[0].text.as_ref(), "Weekly notes");
        if actual == expected && date == at {
            assert_eq!(view.status, OutboxStatus::Ready);
        } else {
            assert!(
                matches!(&view.status, OutboxStatus::Failed(error) if error.contains("confirm"))
            );
            dispatch(&mut app, ScheduledAction::Refresh);
            assert_eq!(
                app.client
                    .snapshot_ref()
                    .outbox
                    .as_ref()
                    .expect("refreshed")
                    .status,
                OutboxStatus::Ready
            );
        }
        assert!(app.client.snapshot_ref().active_messages.is_empty());
    }
}

#[test]
fn stale_and_ineligible_schedules_never_send_repeat_edits() {
    let (at, _) = weekly();
    for (premium, album, period) in [
        (false, None, None),
        (true, Some(7), None),
        (true, None, Some(123)),
        (true, None, Some(WEEK)),
    ] {
        let app = SignedIn::new(move |data| {
            if GetDialogs::from_bytes(data).is_ok() {
                return account(premium);
            }
            if GetScheduledHistory::from_bytes(data).is_ok() {
                let mut row = queued_row(at, period);
                if let enums::Message::Message(m) = &mut row {
                    m.grouped_id = album;
                }
                return history(row);
            }
            assert!(EditMessage::from_bytes(data).is_err());
            assert!(SendMessage::from_bytes(data).is_err());
            Reply::Silence
        });
        let (mut app, original) = open_queue(app);
        let mut stale = original.clone();
        stale.text = "A previous version".into();
        dispatch(
            &mut app,
            ScheduledAction::SetRepeat {
                original: stale,
                every: Some(ScheduleRepeat::Daily),
            },
        );
        dispatch(
            &mut app,
            ScheduledAction::SetRepeat {
                original,
                every: Some(ScheduleRepeat::Weekly),
            },
        );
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

#[test]
fn reopened_queue_checks_the_original_photo_schedule_after_a_late_reply() {
    use crangram_tl::api::functions::messages::SetTyping;
    let (at, _) = weekly();
    let app = SignedIn::new(move |data| {
        if GetDialogs::from_bytes(data).is_ok() {
            return account(true);
        }
        if GetScheduledHistory::from_bytes(data).is_ok() {
            let mut row = queued_row(at, Some(WEEK));
            if let enums::Message::Message(m) = &mut row {
                m.media = Some(super::support::photo(805, 10));
            }
            return history(row);
        }
        if let Ok(req) = EditMessage::from_bytes(data) {
            assert_eq!(req.schedule_date, Some(at));
            assert_eq!(req.schedule_repeat_period, None);
            assert!(req.message.is_none() && req.media.is_none());
            return Reply::Hold;
        }
        if SetTyping::from_bytes(data).is_ok() {
            return Reply::FlushOldestHeldResult(
                types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: at,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let (mut app, original) = open_queue(app);
    let id = original.id;
    dispatch(
        &mut app,
        ScheduledAction::SetRepeat {
            original,
            every: None,
        },
    );
    dispatch(&mut app, ScheduledAction::Close);
    dispatch(&mut app, ScheduledAction::Open);
    assert_eq!(
        app.client
            .snapshot_ref()
            .outbox
            .as_ref()
            .expect("reopened")
            .status,
        OutboxStatus::Updating(id)
    );
    app.client.dispatch(ClientCommand::SendTyping(CHAT));
    app.client.tick();
    let view = receive_refreshed_queue(&mut app);
    assert!(matches!(view.status, OutboxStatus::Failed(_)));
    assert_eq!(view.messages[0].repeat_period, Some(WEEK));
}
