//! Headless UI verification for displaying Telegram fact checks with the original message,
//! refreshing incomplete checks on demand, and keeping the source readable on lookup failure (`B10`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{ClientCommand, MessageFactCheck, TextSpan, TextStyleKind};
use support::{CHAT, conversation, render};

#[test]
fn displays_complete_fact_check_below_source_message() {
    let mut snap = conversation();
    snap.active_messages[0].text = "Original viral claim".into();
    snap.active_messages[0].fact_check = Some(MessageFactCheck {
        need_check: false,
        country: Some("US".into()),
        text: "Independent context from archive".into(),
        entities: vec![TextSpan {
            start: 0,
            end: 11,
            kind: TextStyleKind::Bold,
        }],
        hash: 42,
        loading: false,
        error: None,
    });

    let mut robot = render(snap, |_| {});
    robot.find_by_text("Original viral claim").assert_exists();
    robot.find_by_tag("fact-check-card-1").assert_exists();
    robot.find_by_text("Fact-check · US").assert_exists();
    robot
        .find_by_text("Independent context from archive")
        .assert_exists();
    assert!(!robot.find_by_tag("fact-check-refresh-1").exists());
}

#[test]
fn incomplete_and_failed_fact_check_dispatches_refresh_and_keeps_message_readable() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_messages[0].text = "Source post remains readable".into();
    snap.active_messages[0].fact_check = Some(MessageFactCheck {
        need_check: true,
        country: None,
        text: String::new(),
        entities: Vec::new(),
        hash: 99,
        loading: false,
        error: Some("Lookup timed out".into()),
    });

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot
        .find_by_text("Source post remains readable")
        .assert_exists();
    robot.find_by_tag("fact-check-card-1").assert_exists();
    robot.find_by_tag("fact-check-error-1").assert_exists();
    robot.find_by_text("Lookup timed out").assert_exists();

    assert!(robot.find_by_tag("fact-check-refresh-1").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::RefreshFactCheck {
            chat,
            message_id: 1,
        } if *chat == CHAT
    )));
}
