//! Verifies viewport-based read receipts do not mark off-screen unread messages read on open.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use coroflow::TestScheduler;
use crangram_client::{AppSnapshot, ChatMessage, ClientCommand, DeliveryState};
use support::{CHAT, Robot, conversation, render, render_with_scheduler};

fn unread_conversation(count: i64, read_inbox_max_id: i64) -> AppSnapshot {
    let mut snapshot = conversation();
    let unread = count.saturating_sub(read_inbox_max_id).max(0) as u32;
    if let Some(dialog) = snapshot.dialogs.first_mut() {
        dialog.unread_count = unread;
    }
    snapshot.read_inbox_max_id = read_inbox_max_id;
    snapshot.first_unread_id = (unread > 0).then_some(read_inbox_max_id + 1);
    snapshot.active_messages = (1..=count)
        .map(|id| ChatMessage {
            protected: false,
            comments: None,
            id,
            sender_id: None,
            sender_name: "Channel".into(),
            outgoing: false,
            text: format!(
                "Unread post #{id}\nLine two of post #{id} with enough vertical height to overflow the viewport."
            ),
            entities: vec![],
            date: 1_700_000_000 + (id as i32) * 60,
            time_label: "12:00".into(),
            edited: false,
            pinned: false,
            forwarded_from: None,
            forwarded_from_chat: None,
            reply_to_id: None,
            reply_preview: None,
            delivery: DeliveryState::Sent,
            reactions: vec![],
            attachment: None,
            ttl_seconds: 0,
            ttl_remaining_secs: None,
            is_service: false,
            views: None,
            post_author: None,
            grouped_id: None,
            fact_check: None,
        })
        .collect();
    snapshot
}

fn open_chat(snapshot: AppSnapshot) -> (Robot, Vec<i64>) {
    let time = Rc::new(TestScheduler::new());
    let marked = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&marked);
    let mut robot = render_with_scheduler(
        snapshot,
        move |command| {
            if let ClientCommand::MarkRead { chat: CHAT, max_id } = command {
                sink.borrow_mut().push(max_id);
            }
        },
        Some(Rc::clone(&time)),
    );

    // Let the initial layout and its collectors settle without crossing the debounce.
    time.run_current();
    robot.wait_for_motion();
    time.run_current();
    assert!(
        marked.borrow().is_empty(),
        "the first frame sent a read receipt"
    );

    time.advance_until_idle();
    robot.wait_for_motion();
    (robot, marked.take())
}

#[test]
fn opening_unread_chat_only_marks_a_visible_post_after_the_dwell() {
    let (mut robot, recorded) = open_chat(unread_conversation(30, 0));
    let [max_id] = recorded.as_slice() else {
        panic!("expected one read receipt, got {recorded:?}");
    };
    assert!((1..30).contains(max_id), "unexpected read receipt {max_id}");
    assert_post_in_view(&mut robot, *max_id);
}

#[test]
fn opening_a_partially_read_chat_shows_the_first_unread_post() {
    let snapshot = unread_conversation(50, 20);
    let first_unread = snapshot.first_unread_id.expect("unread fixture");
    let mut robot = render(snapshot, |_| {});
    robot.find_by_text("Unread messages").assert_exists();
    assert_post_in_view(&mut robot, first_unread);
}

fn assert_post_in_view(robot: &mut Robot, id: i64) {
    let marker = format!("post #{id} with");
    let bounds = robot
        .find_by_text(&marker)
        .bounds()
        .expect("receipt must refer to a post on screen");
    assert!(
        f64::from(bounds.y) < f64::from(robot.viewport_size().1) && bounds.y + bounds.height > 0.0,
        "post {id} is outside the viewport at {bounds:?}"
    );
}

#[test]
fn opening_already_read_chat_emits_no_mark_read() {
    let (_, recorded) = open_chat(unread_conversation(5, 5));
    assert!(
        recorded.is_empty(),
        "already-read chat sent receipts {recorded:?}"
    );
}
