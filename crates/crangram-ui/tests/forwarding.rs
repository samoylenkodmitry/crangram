//! Forwarding through message actions, recipient filtering and confirmation.

#![cfg(feature = "preview")]

use std::{cell::Cell, rc::Rc};

mod support;

use crangram_client::{AppSnapshot, ChatId, ClientCommand, DeliveryState};
use support::{CHAT, DRAFT, Robot, conversation, render};

const DESTINATION: ChatId = ChatId::Group(72);

fn chats() -> AppSnapshot {
    let mut snapshot = conversation();
    for (id, name, can_post) in [
        (ChatId::Secret(4), "Secret", true),
        (ChatId::Channel(23), "Announcements", false),
        (DESTINATION, "Project group", true),
    ] {
        let mut dialog = snapshot.dialogs[0].clone();
        dialog.id = id;
        dialog.title = name.into();
        dialog.is_secret = id.is_secret();
        dialog.can_post = can_post;
        snapshot.dialogs.push(dialog);
    }
    snapshot
}

fn tap(robot: &mut Robot, text: &str) {
    assert!(robot.find_by_text(text).click(), "Could not tap {text}");
    robot.wait_for_motion();
}

fn picker(record: impl Fn(ClientCommand) + 'static) -> Robot {
    let mut robot = render(chats(), record);
    tap(&mut robot, "12:00");
    tap(&mut robot, "Forward");
    robot.find_by_text("Forward message").assert_exists();
    robot
}

#[test]
fn forward_requires_confirmation_and_preserves_the_source_draft() {
    let count = Rc::new(Cell::new(0));
    let sink = Rc::clone(&count);
    let mut robot = picker(move |command| match command {
        ClientCommand::ForwardMessage {
            source,
            message_id,
            destination,
        } => {
            assert_eq!((source, message_id, destination), (CHAT, 1, DESTINATION));
            sink.set(sink.get() + 1);
        }
        ClientCommand::SendText { .. } => panic!("unexpected text message"),
        _ => {}
    });
    assert!(!robot.find_by_text("Secret").exists());
    assert!(!robot.find_by_text("Announcements").exists());
    assert!(!robot.find_by_tag("confirm-forward").exists());
    tap(&mut robot, "Project group");
    robot
        .find_by_text("Forward to Project group?")
        .assert_exists();
    assert_eq!(count.get(), 0);
    assert!(robot.find_by_tag("confirm-forward").click());
    robot.wait_for_motion();
    assert_eq!(count.get(), 1);
    assert!(!robot.find_by_text("Forward message").exists());
    robot.find_by_text(DRAFT).assert_exists();
}

#[test]
fn changing_the_search_clears_selection_and_cancel_sends_nothing() {
    let mut robot = picker(|command| {
        assert!(!matches!(command, ClientCommand::ForwardMessage { .. }));
    });
    tap(&mut robot, "Project group");
    assert!(robot.find_by_tag("forward-search").click());
    assert!(robot.shell_mut().on_paste("MISSING"));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("confirm-forward").exists());
    robot
        .find_by_text("No matching chats in this folder")
        .assert_exists();
    tap(&mut robot, "Cancel");
    robot.find_by_text(DRAFT).assert_exists();
}

#[test]
fn protected_and_pending_messages_have_no_forward_action() {
    for state in [
        DeliveryState::Read,
        DeliveryState::Pending,
        DeliveryState::Failed,
    ] {
        let mut snapshot = conversation();
        let message = &mut snapshot.active_messages[0];
        message.protected = matches!(state, DeliveryState::Read);
        message.delivery = state;
        let mut robot = render(snapshot, |_| {});
        tap(&mut robot, "12:00");
        robot.find_by_text("Reply").assert_exists();
        assert!(!robot.find_by_text("Forward").exists());
    }
}

#[test]
fn secret_messages_and_local_ids_cannot_be_forwarded() {
    let mut snapshot = conversation();
    let msg = &mut snapshot.active_messages[0];
    assert_eq!(msg.forward_id(ChatId::Secret(9)), None);
    msg.is_service = true;
    assert_eq!(msg.forward_id(CHAT), None);
    msg.is_service = false;
    for id in [-1, 0, i64::from(i32::MAX) + 1] {
        msg.id = id;
        assert_eq!(msg.forward_id(CHAT), None);
    }
}
