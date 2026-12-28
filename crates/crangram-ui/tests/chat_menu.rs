//! The menu of an open chat and the ways to turn its notifications on again.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use coroflow::MutableStateFlow;
use crangram_client::{AppSnapshot, ClientCommand};
use crangram_ui::PreviewCommands;
use support::{Robot, conversation, render, render_commands};

// A chat that the client mutes and unmutes. The second value holds what it was asked for.
fn chat(can_post: bool, muted: bool) -> (Robot, Rc<RefCell<Vec<bool>>>) {
    let mut snapshot: AppSnapshot = conversation();
    snapshot.dialogs[0].can_post = can_post;
    snapshot.dialogs[0].is_channel = !can_post;
    snapshot.dialogs[0].muted = muted;
    let updates = MutableStateFlow::new(snapshot.clone());
    let asked = Rc::new(RefCell::new(Vec::new()));
    let (sink, client) = (Rc::clone(&asked), updates.clone());
    let commands = PreviewCommands::new(move |command| {
        assert!(
            !matches!(command, ClientCommand::OpenChatInfo(_)),
            "no button opens the info of the chat"
        );
        if let ClientCommand::MuteDialog { muted, .. } = command {
            sink.borrow_mut().push(muted);
            let mut snapshot = client.value();
            snapshot.dialogs[0].muted = muted;
            client.set(snapshot);
        }
    })
    .with_snapshots(updates.as_state_flow());
    (render_commands(snapshot, commands, None), asked)
}

#[test]
fn a_chat_is_muted_from_its_menu_and_unmuted_with_one_tap() {
    for can_post in [true, false] {
        let (mut robot, asked) = chat(can_post, false);
        assert!(!robot.find_by_tag("chat-unmute").exists());
        for label in ["MUTE", "UNMUTE", "Mute"] {
            assert!(!robot.find_by_text(label).exists(), "{label} is hidden");
        }

        assert!(robot.find_by_tag("chat-menu-btn").click());
        robot.wait_for_motion();
        assert!(robot.find_by_text("Mute").click());
        robot.wait_for_motion();
        assert_eq!(*asked.borrow(), [true]);
        assert!(!robot.find_by_tag("chat-menu").exists(), "the menu closed");

        assert!(robot.find_by_tag("chat-unmute").click(), "always there");
        robot.wait_for_motion();
        assert_eq!(*asked.borrow(), [true, false]);
        assert!(!robot.find_by_tag("chat-unmute").exists());
    }
}

#[test]
fn a_tap_beside_the_menu_closes_it() {
    let mut robot = render(conversation(), |command| {
        assert!(!matches!(command, ClientCommand::MuteDialog { .. }));
    });
    assert!(robot.find_by_tag("chat-menu-btn").click());
    robot.wait_for_motion();
    let menu = robot.find_by_tag("chat-menu").bounds().expect("the menu");
    assert!(menu.x >= 0.0 && menu.x + menu.width <= 480.0, "{menu:?}");
    robot.click_at(60.0, 500.0);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("chat-menu").exists());
}
