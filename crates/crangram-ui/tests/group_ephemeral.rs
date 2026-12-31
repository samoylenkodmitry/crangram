//! Headless UI tests for group welcome messages, temporary ephemeral posts,
//! and interactive ephemeral buttons (`G12`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ChatId, ClientCommand, EphemeralButton, EphemeralButtonAction, EphemeralMessageRole,
    EphemeralPostItem, GroupEphemeralState,
};
use support::{conversation, render};

#[test]
fn group_ephemeral_dialog_fires_interactive_buttons_deletes_and_clears_welcome() {
    let group = ChatId::Channel(8_200);
    let mut snap = conversation();
    snap.group_ephemeral = GroupEphemeralState {
        open_chat: Some(group),
        open_chat_title: "Rust Builders".into(),
        can_manage_welcome: true,
        welcome_messages: vec![EphemeralPostItem {
            id: 10,
            chat: group,
            from: ChatId::User(5),
            receiver_id: 5,
            outgoing: true,
            role: EphemeralMessageRole::WelcomeTemplate,
            date: 1_760_000_100,
            text: "Welcome to Rust Builders!".into(),
            noforwards: false,
            anchor_msg_id: None,
            buttons: vec![EphemeralButton {
                label: "Accept Rules".into(),
                action: EphemeralButtonAction::Callback(b"accept".to_vec()),
            }],
            expires_at_secs: None,
        }],
        temporary_posts: vec![EphemeralPostItem {
            id: 11,
            chat: group,
            from: ChatId::User(5),
            receiver_id: 5,
            outgoing: true,
            role: EphemeralMessageRole::TemporaryPost,
            date: 1_760_000_200,
            text: "Temporary status post".into(),
            noforwards: false,
            anchor_msg_id: None,
            buttons: vec![],
            expires_at_secs: None,
        }],
        ..GroupEphemeralState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("group-ephemeral-dialog").assert_exists();
    assert!(robot.find_by_tag("ephemeral-btn-10-0").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("ephemeral-delete-11").click());
    robot.wait_for_motion();

    // Clear All requires 2-step confirmation before deleting all welcome messages.
    assert!(robot.find_by_tag("group-welcome-clear-all-btn").click());
    robot.wait_for_motion();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::DeleteAllWelcomeMessages { .. }))
    );
    assert!(robot.find_by_text("Confirm Clear All").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::InvokeEphemeralCallback { chat, msg_id: 10, data }
            if *chat == group && data.as_slice() == b"accept"
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::DeleteTemporaryEphemeralPost { chat, msg_id: 11, .. }
            if *chat == group
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ClientCommand::DeleteAllWelcomeMessages { chat } if *chat == group
    )));
}
