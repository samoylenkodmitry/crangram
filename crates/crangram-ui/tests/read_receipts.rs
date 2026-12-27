//! Verifies viewport-based read receipts do not mark off-screen unread messages read on open.

#![cfg(feature = "preview")]

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

mod support;

use crangram_client::{AppSnapshot, ChatMessage, ClientCommand, DeliveryState};
use support::{CHAT, conversation, render};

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
        })
        .collect();
    snapshot
}

#[test]
fn opening_unread_chat_never_marks_all_or_offscreen_messages_read() {
    let marked = Rc::new(RefCell::new(Vec::<i64>::new()));
    let sink = Rc::clone(&marked);
    let mut robot = render(unread_conversation(30, 0), move |command| {
        if let ClientCommand::MarkRead { chat: CHAT, max_id } = command {
            sink.borrow_mut().push(max_id);
        }
    });

    // Opening must not eagerly send MarkRead before the dwell window or with max_id == 0.
    assert!(
        marked.borrow().is_empty(),
        "opening a chat must not eagerly mark messages read: {:?}",
        marked.borrow()
    );

    // The debounce uses the coroflow system clock. Keep dispatching frames until it fires.
    robot.wait_until(Duration::from_secs(3), |_| !marked.borrow().is_empty());
    let recorded = marked.borrow();
    let [max_id] = recorded.as_slice() else {
        panic!("expected one read receipt, got {recorded:?}");
    };
    assert!((1..30).contains(max_id), "unexpected read receipt {max_id}");
    let marker = format!("post #{max_id} with");
    let bounds = robot
        .find_by_text(&marker)
        .bounds()
        .expect("receipt must refer to a post on screen");
    assert!(
        f64::from(bounds.y) < f64::from(robot.viewport_size().1) && bounds.y + bounds.height > 0.0,
        "post {max_id} is outside the viewport at {bounds:?}"
    );
}

#[test]
fn opening_already_read_chat_emits_no_mark_read() {
    let marked = Rc::new(RefCell::new(Vec::<i64>::new()));
    let sink = Rc::clone(&marked);
    let mut robot = render(unread_conversation(5, 5), move |command| {
        if let ClientCommand::MarkRead { chat: CHAT, max_id } = command {
            sink.borrow_mut().push(max_id);
        }
    });

    let start = Instant::now();
    robot.wait_until(Duration::from_secs(3), |_| {
        !marked.borrow().is_empty() || start.elapsed() >= Duration::from_millis(600)
    });

    assert!(
        marked.borrow().is_empty(),
        "already-read chat must not send redundant MarkRead commands: {:?}",
        marked.borrow()
    );
}
