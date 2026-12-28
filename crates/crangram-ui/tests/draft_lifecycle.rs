//! The platform lifecycle is shared across the binary. Exercise both edges in one test.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::ClientCommand;
use cranpose_services::{LifecycleState, dispatch_lifecycle_state};
use support::{CHAT, conversation, render};

#[test]
fn background_saves_the_last_edit_even_before_the_debounce_and_resuming_does_not_resend() {
    dispatch_lifecycle_state(LifecycleState::Resumed);
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    let saved = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&saved);
    let mut robot = render(snap, move |command| {
        if let ClientCommand::SaveDraft { chat: CHAT, text } = command {
            sink.borrow_mut().push(text);
        }
    });
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("Unfinished\n  "));
    robot.wait_for_motion();
    dispatch_lifecycle_state(LifecycleState::Paused);
    robot.wait_for_motion();
    assert_eq!(saved.borrow().as_slice(), ["Unfinished\n  "]);
    dispatch_lifecycle_state(LifecycleState::Stopped);
    robot.wait_for_motion();
    dispatch_lifecycle_state(LifecycleState::Resumed);
    robot.wait_for_motion();
    dispatch_lifecycle_state(LifecycleState::Paused);
    robot.wait_for_motion();
    assert_eq!(saved.borrow().len(), 1);
    dispatch_lifecycle_state(LifecycleState::Resumed);
}
