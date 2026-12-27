//! Exercises the chat composer through the same input events used by the app.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::ClientCommand;
use cranpose::prelude::{ImeAction, Key, KeyEvent};
use support::{CHAT, DRAFT, Robot, SENT, conversation, render};

fn conversation_screen(record: impl Fn(ClientCommand) + 'static) -> Robot {
    let mut robot = render(conversation(), record);
    robot.find_by_text(DRAFT).assert_exists();
    robot
}

fn choose_action(robot: &mut Robot, action: &str) {
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text(action).click());
    robot.wait_for_motion();
}

fn dismiss(action: &str, banner: &str) {
    let mut robot = conversation_screen(|_| {});
    choose_action(&mut robot, action);
    robot.find_by_text(banner).assert_exists();
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    assert!(!robot.find_by_text(banner).exists());
    robot.find_by_text(DRAFT).assert_exists();
}

#[test]
fn cancelling_an_edit_restores_the_draft() {
    dismiss("Edit", "Editing");
}

#[test]
fn dismissing_a_reply_keeps_the_draft() {
    dismiss("Reply", "Replying");
}

#[test]
fn submitting_an_edit_restores_the_draft() {
    let edits = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&edits);
    let mut robot = conversation_screen(move |command| match command {
        ClientCommand::EditMessage {
            chat: CHAT,
            message_id: 1,
            text,
        } => sink.borrow_mut().push(text),
        ClientCommand::SendText { .. } => panic!("an edit must never send a new message"),
        _ => {}
    });
    choose_action(&mut robot, "Edit");
    robot.find_by_text("Editing").assert_exists();
    assert!(!robot.find_by_text(DRAFT).exists());
    assert!(robot.find_by_tag("composer").click());
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("focus").text,
        SENT
    );
    assert!(robot.shell_mut().on_ime_set_selection(0, SENT.len()));
    assert!(robot.shell_mut().on_paste("corrected"));
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert_eq!(edits.borrow().as_slice(), ["corrected"]);
    assert!(!robot.find_by_text("Editing").exists());
    robot.find_by_text(DRAFT).assert_exists();
}

#[test]
fn leaving_the_pane_during_an_edit_only_saves_the_original_draft() {
    let saved = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&saved);
    let mut robot = conversation_screen(move |command| {
        if let ClientCommand::SaveDraft { chat: CHAT, text } = command {
            sink.borrow_mut().push(text);
        }
    });
    choose_action(&mut robot, "Edit");
    robot.find_by_text("Editing").assert_exists();
    saved.borrow_mut().clear();
    robot.set_viewport(1000, 800);
    robot.wait_for_motion();
    assert_eq!(saved.borrow().as_slice(), [DRAFT]);
}
