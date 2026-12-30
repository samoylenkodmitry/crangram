//! Calendar and reply jumps load context within the open timeline.
use crangram_client::{ClientCommand, HistoryDay};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{GetHistory, GetReplies},
        types,
    },
};

use crate::support::{CHAT, Reply, SignedIn, history};

const MIDNIGHT: i32 = 1_699_920_000;
const TOMORROW: i32 = MIDNIGHT + 86_400;
const POST: i32 = 72;

fn page(id: i32, date: i32) -> Reply {
    let item = enums::MessageMedia::Empty(types::MessageMediaEmpty {});
    let data = history(&[(id, item)]);
    let mut response = types::messages::Messages::from_bytes(&data).expect("history");
    if let enums::Message::Message(m) = &mut response.messages[0] {
        m.date = date;
        m.message = "Meeting".into();
    }
    Reply::Result(response.to_bytes())
}

fn open(topic: Option<i32>, timestamp: i32) -> SignedIn {
    open_with_latest(topic, timestamp, None)
}

fn open_with_latest(topic: Option<i32>, timestamp: i32, latest: Option<i32>) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        let (thread, offset_date, offset_id, limit) = if let Ok(req) = GetHistory::from_bytes(query)
        {
            (None, req.offset_date, req.offset_id, req.limit)
        } else if let Ok(req) = GetReplies::from_bytes(query) {
            (Some(req.msg_id), req.offset_date, req.offset_id, req.limit)
        } else {
            return Reply::Silence;
        };
        if offset_date != 0 {
            assert_eq!(
                (thread, offset_date, offset_id, limit),
                (topic, TOMORROW, 0, 1)
            );
            return page(POST, timestamp);
        }
        if offset_id != 0 {
            assert_eq!((thread, offset_id), (topic, POST + 1));
            assert!(limit > 1);
            return page(POST, timestamp);
        }
        if let Some(id) = latest.filter(|_| thread == topic) {
            return page(id, TOMORROW);
        }
        Reply::Result(history(&[]))
    });
    app.client.tick();
    if topic.is_some() {
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat: CHAT,
            topic_id: topic,
        });
        app.client.tick();
    }
    app
}

fn jump() -> ClientCommand {
    let day = HistoryDay::from_unix_days(i64::from(MIDNIGHT) / 86_400).expect("calendar day");
    ClientCommand::JumpToDate { chat: CHAT, day }
}

#[test]
fn all_messages_general_and_a_topic_load_only_their_own_context() {
    for topic in [None, Some(1), Some(42)] {
        for date in [MIDNIGHT, TOMORROW - 1] {
            let mut app = open(topic, date);
            app.client.dispatch(jump());
            app.client.tick();
            app.client.tick();
            let state = app.client.snapshot_ref();
            assert_eq!(state.active_forum_topic_id, topic);
            assert_eq!(
                state.jump_target_message_id,
                Some(i64::from(POST)),
                "{topic:?} {:?}",
                state.status_banner
            );
            assert!(
                state
                    .active_messages
                    .iter()
                    .any(|m| m.id == i64::from(POST) && m.date == date)
            );
        }
    }
}

#[test]
fn an_empty_day_keeps_the_current_position() {
    for date in [MIDNIGHT - 1, TOMORROW] {
        let mut app = open(None, date);
        app.client.dispatch(jump());
        app.client.tick();
        let state = app.client.snapshot_ref();
        assert_eq!(state.jump_target_message_id, None);
        assert!(state.active_messages.is_empty());
        assert_eq!(
            state.status_banner.as_deref(),
            Some("No messages on this date")
        );
    }
}

#[test]
fn a_topic_change_discards_the_previous_date_result() {
    let mut app = open(Some(1), MIDNIGHT - 1);
    app.client.dispatch(jump());
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: Some(42),
    });
    app.client.tick();
    let state = app.client.snapshot_ref();
    assert_eq!(state.active_forum_topic_id, Some(42));
    assert_eq!(state.jump_target_message_id, None);
    assert_ne!(
        state.status_banner.as_deref(),
        Some("No messages on this date")
    );
}

#[test]
fn a_date_must_fit_telegrams_history_offset() {
    for date in [i64::MAX, -1, i64::MIN, i64::from(i32::MAX) / 86_400] {
        assert_eq!(HistoryDay::from_unix_days(date), None);
    }
    assert_eq!(
        HistoryDay::from_unix_days(0).map(HistoryDay::unix_days),
        Some(0)
    );
}

#[test]
fn a_new_date_cancels_a_previous_topic_jump_before_context_arrives() {
    let mut app = open(Some(42), MIDNIGHT - 1);
    app.client.dispatch(ClientCommand::JumpToMessage {
        chat: CHAT,
        message_id: i64::from(POST),
    });
    app.client.dispatch(jump());
    app.client.tick();
    let state = app.client.snapshot_ref();
    assert_eq!(state.jump_target_message_id, None);
    assert_eq!(
        state.status_banner.as_deref(),
        Some("No messages on this date")
    );
}

#[test]
fn backing_out_keeps_a_late_date_lookup_from_reopening_the_thread() {
    let mut app = open(Some(42), MIDNIGHT);
    app.client.dispatch(jump());
    app.client.dispatch(ClientCommand::CancelHistoryJump(CHAT));
    app.client.tick();
    app.client.tick();
    let state = app.client.snapshot_ref();
    assert_eq!(state.active_forum_topic_id, Some(42));
    assert_eq!(state.jump_target_message_id, None);
    assert!(state.active_messages.is_empty());
}

#[test]
fn reply_trail_retains_both_messages_on_context_load_and_acknowledgement() {
    const SOURCE: i32 = 115;
    for topic in [None, Some(1), Some(42)] {
        let mut app = open_with_latest(topic, MIDNIGHT, Some(SOURCE));
        let target = i64::from(POST);
        let source = i64::from(SOURCE);
        let before = app.client.snapshot_ref();
        assert!(before.active_messages.iter().any(|m| m.id == source));
        assert!(!before.active_messages.iter().any(|m| m.id == target));
        app.client.dispatch(ClientCommand::JumpToMessage {
            chat: CHAT,
            message_id: target,
        });
        app.client.tick();
        app.client.dispatch(ClientCommand::AcknowledgeJump {
            chat: CHAT,
            message_id: source,
        });
        app.client.tick();
        assert_eq!(
            app.client.snapshot_ref().jump_target_message_id,
            Some(target)
        );
        app.client.dispatch(ClientCommand::AcknowledgeJump {
            chat: CHAT,
            message_id: target,
        });
        app.client.tick();
        let state = app.client.snapshot_ref();
        assert_eq!(state.jump_target_message_id, None);
        assert_eq!(state.active_forum_topic_id, topic);
        assert_eq!(
            state
                .active_messages
                .iter()
                .map(|m| m.id)
                .collect::<Vec<_>>(),
            [target, source]
        );
    }
}
