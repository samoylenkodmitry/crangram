//! Headless UI verification for synchronized frequent peers strip and Settings controls (`D10`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{ChatId, ClientCommand, TopPeerCategoryKind, TopPeerEntry, TopPeersState};
use scroll::scroll_to;
use support::{conversation, render};

fn sample_top_peers() -> TopPeersState {
    TopPeersState {
        enabled: true,
        loading: false,
        busy: false,
        error: None,
        peers: vec![
            TopPeerEntry {
                chat_id: ChatId::User(101),
                category: TopPeerCategoryKind::Correspondents,
                title: "Alice".into(),
                username: Some("alice".into()),
                avatar_color: 1,
                avatar_bytes: None,
                rating: 9.5,
            },
            TopPeerEntry {
                chat_id: ChatId::Channel(202),
                category: TopPeerCategoryKind::Channels,
                title: "Rust News".into(),
                username: Some("rustnews".into()),
                avatar_color: 3,
                avatar_bytes: None,
                rating: 5.0,
            },
        ],
    }
}

#[test]
fn frequent_peers_strip_opens_chat_and_removes_entry_and_hides_when_opted_out() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.top_peers = sample_top_peers();

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("top-peers-strip").exists());

    let alice_key = ChatId::User(101).stable_key();
    assert!(
        robot
            .find_by_tag(&format!("top-peer-open-{alice_key}"))
            .click()
    );
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChat(Some(ChatId::User(101))))),
        "tapping frequent peer must open chat: {:?}",
        commands.borrow()
    );

    let channel_key = ChatId::Channel(202).stable_key();
    assert!(
        robot
            .find_by_tag(&format!("top-peer-remove-{channel_key}"))
            .click()
    );
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::RemoveTopPeer {
                chat: ChatId::Channel(202),
                category: TopPeerCategoryKind::Channels,
            }
        )),
        "remove button must dispatch RemoveTopPeer: {:?}",
        commands.borrow()
    );

    drop(robot);
    let mut opted_out = conversation();
    opted_out.active_chat = None;
    opted_out.top_peers = TopPeersState {
        enabled: false,
        peers: sample_top_peers().peers,
        ..TopPeersState::default()
    };
    let mut robot_off = render(opted_out, |_| {});
    assert!(!robot_off.find_by_tag("top-peers-strip").exists());
}

#[test]
fn settings_frequent_peers_controls_toggle_and_confirm_clear_all() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.top_peers = sample_top_peers();

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();

    scroll_to(&mut robot, "settings-top-peers-toggle", 700.0);
    assert!(robot.find_by_tag("settings-top-peers-toggle").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SetTopPeersEnabled(false))),
        "toggle must dispatch SetTopPeersEnabled(false): {:?}",
        commands.borrow()
    );

    scroll_to(&mut robot, "settings-top-peers-clear", 700.0);
    assert!(robot.find_by_tag("settings-top-peers-clear").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ClearAllTopPeers)),
        "clear all must require confirmation first"
    );

    assert!(robot.find_by_text("Confirm Clear").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ClearAllTopPeers)),
        "confirmation must dispatch ClearAllTopPeers: {:?}",
        commands.borrow()
    );
}
