//! Public commands against the in-memory Telegram transport.
use crangram_client::{
    AttachmentOptions, ChatId, ClientCommand, LinkPreview, ScheduleRepeat, ScheduledSend,
    SendDeliveryMode, client::DraftTarget, schedule_now,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{GetDialogs, SendMedia, SendMessage},
            upload::SaveFilePart,
        },
        types,
    },
};

use super::{
    forum::message,
    support::{
        ACCOUNT, CHAT, Reply, SignedIn,
        user::{UserRole, user_peer},
    },
};

const WEEK: i32 = 7 * 86_400;

fn queued(at: i32, period: Option<i32>) -> Reply {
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

fn account(premium: bool) -> Reply {
    Reply::Result(
        types::messages::Dialogs {
            dialogs: vec![],
            messages: vec![],
            chats: vec![],
            topics: None,
            users: vec![user_peer(
                ACCOUNT,
                111,
                if premium {
                    UserRole::PremiumAccount
                } else {
                    UserRole::FreeAccount
                },
            )],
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
