//! Headless UI tests for the composer posting-identity (`channels.getSendAs`) picker.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{ChatId, ClientCommand, SendAsOption, SendAsState};
use support::{CHAT, conversation, render};

#[test]
fn composer_hides_send_as_button_when_fewer_than_two_identities_exist() {
    let mut snap = conversation();
    snap.send_as = Some(SendAsState {
        chat: CHAT,
        peers: vec![SendAsOption {
            peer: ChatId::User(5),
            title: "Me".into(),
            username: Some("me".into()),
            subtitle: "Personal account".into(),
            premium_required: false,
            avatar_color: 1,
            avatar_bytes: None,
        }],
        selected: Some(ChatId::User(5)),
        loading: false,
        saving: false,
        error: None,
    });
    let mut robot = render(snap, |_| {});
    assert!(!robot.find_by_tag("composer-send-as-btn").exists());
}

#[test]
fn send_as_picker_selects_eligible_channel_and_ignores_premium_option_on_narrow_screen() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.send_as = Some(SendAsState {
        chat: CHAT,
        peers: vec![
            SendAsOption {
                peer: ChatId::User(5),
                title: "Dmitry".into(),
                username: Some("dmitry".into()),
                subtitle: "Personal account".into(),
                premium_required: false,
                avatar_color: 1,
                avatar_bytes: None,
            },
            SendAsOption {
                peer: ChatId::Channel(600),
                title: "Leetcode Daily".into(),
                username: Some("leetcode_daily".into()),
                subtitle: "1.6K subscribers".into(),
                premium_required: false,
                avatar_color: 2,
                avatar_bytes: None,
            },
            SendAsOption {
                peer: ChatId::Channel(601),
                title: "VIP Channel".into(),
                username: None,
                subtitle: "Channel".into(),
                premium_required: true,
                avatar_color: 3,
                avatar_bytes: None,
            },
        ],
        selected: Some(ChatId::User(5)),
        loading: false,
        saving: false,
        error: None,
    });

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer-send-as-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("send-as-dialog").assert_exists();

    // Tapping Premium-locked row neither dispatches SelectSendAs nor closes the dialog.
    let before = commands.borrow().len();
    let _ = robot.find_by_tag("send-as-opt-2").click();
    robot.wait_for_motion();
    assert_eq!(commands.borrow().len(), before);
    robot.find_by_tag("send-as-dialog").assert_exists();

    // Selecting eligible channel dispatches SelectSendAs and closes the picker.
    assert!(robot.find_by_tag("send-as-opt-1").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("send-as-dialog").exists());
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SelectSendAs {
            chat,
            peer: ChatId::Channel(600),
        } if *chat == CHAT
    )));
}
