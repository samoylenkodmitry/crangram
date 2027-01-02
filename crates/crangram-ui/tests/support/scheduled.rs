use std::{cell::RefCell, rc::Rc, sync::Arc};

use crangram_client::{
    AppSnapshot, ClientCommand, OutboxStatus, ScheduleDate, ScheduledAction, ScheduledId,
    ScheduledMessage, ScheduledOutbox,
};

use crate::support::{CHAT, Robot, conversation, render};

pub(super) fn queue(status: OutboxStatus) -> AppSnapshot {
    let mut snap = conversation();
    snap.outbox = Some(Arc::new(ScheduledOutbox {
        chat: CHAT,
        topic_id: None,
        status,
        uploads: Vec::new(),
        upload_error: None,
        messages: vec![ScheduledMessage {
            id: ScheduledId(42),
            context: Default::default(),
            original_offset: None,
            date: ScheduleDate::At(1_893_456_000),
            text: "Check the report".into(),
            body: Some(crangram_client::ScheduledBody {
                revision: None,
                recovery: None,
                text: "Check the report".into(),
                field: crangram_client::ScheduledField::Text,
                entities: Arc::default(),
                no_webpage: false,
            }),
            repeat_period: None,
            album_id: None,
            invert_media: false,
        }],
    }));
    snap
}

pub(super) fn original(snap: &AppSnapshot) -> ScheduledMessage {
    snap.outbox.as_ref().expect("queue").messages[0].clone()
}

pub(super) fn tap(robot: &mut Robot, tag: &str) {
    assert!(robot.find_by_tag(tag).click(), "tap {tag}");
    robot.wait_for_motion();
}

pub(super) fn record(snapshot: AppSnapshot) -> (Robot, Rc<RefCell<Vec<ScheduledAction>>>) {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let robot = render(snapshot, move |cmd| match cmd {
        ClientCommand::Scheduled(chat, action) => {
            assert_eq!(chat, CHAT);
            sink.borrow_mut().push(action);
        }
        ClientCommand::SendText { .. } | ClientCommand::DeleteMessages { .. } => {
            panic!("scheduled action must not touch ordinary history")
        }
        _ => {}
    });
    (robot, actions)
}
