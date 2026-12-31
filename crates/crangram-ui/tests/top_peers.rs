//! Headless UI verification for synchronized frequent peers strip and Settings controls (`D10`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
#[path = "support/search.rs"]
mod search;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{ChatId, ClientCommand, TopPeerCategoryKind, TopPeerEntry, TopPeersState};
use scroll::scroll_to;
use support::{Robot, conversation, render};

const FRAME: u64 = 16_000_000;
const HOLD: u64 = 600_000_000;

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
                online: false,
                rating: 9.5,
            },
            TopPeerEntry {
                chat_id: ChatId::Channel(202),
                category: TopPeerCategoryKind::Channels,
                title: "Rust News".into(),
                username: Some("rustnews".into()),
                avatar_color: 3,
                avatar_bytes: None,
                online: false,
                rating: 5.0,
            },
        ],
    }
}

// Holds a finger on `tag` until its menu opens.
fn hold(robot: &mut Robot, tag: &str) {
    let at = robot.find_by_tag(tag).center().expect(tag);
    robot.mouse_move(at.x, at.y);
    robot.mouse_down();
    robot.advance_time(FRAME);
    robot.advance_time(HOLD);
    robot.mouse_up();
    robot.wait_for_motion();
}

#[test]
fn only_visible_frequent_contacts_without_a_photo_ask_for_one() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.top_peers = sample_top_peers();
    snap.top_peers.peers[1].avatar_bytes = Some(b"cached".to_vec().into());
    let requests = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&requests);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::LoadTopPeerAvatar(chat) = cmd {
            seen.borrow_mut().push(chat);
        }
    });
    assert!(requests.borrow().is_empty());
    search::open_search(&mut robot);
    assert_eq!(requests.borrow().as_slice(), &[ChatId::User(101)]);
}

#[test]
fn frequent_peers_strip_opens_chat_and_removes_entry_and_hides_when_opted_out() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.top_peers = sample_top_peers();

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(!robot.find_by_tag("top-peers-strip").exists());
    search::open_search(&mut robot);
    robot.find_by_tag("top-peers-strip").assert_exists();
    assert!(!robot.find_by_tag("clear-recent-searches").exists());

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
            .any(|cmd| matches!(cmd, ClientCommand::OpenSearchChat(ChatId::User(101)))),
        "tapping frequent peer must open chat: {:?}",
        commands.borrow()
    );

    let channel_key = ChatId::Channel(202).stable_key();
    hold(&mut robot, &format!("top-peer-open-{channel_key}"));
    assert!(robot.find_by_text("Remove from frequent contacts").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::RemoveTopPeer {
                chat: ChatId::Channel(202),
                category: TopPeerCategoryKind::Channels,
            }
        )),
        "the menu of a frequent contact must dispatch RemoveTopPeer: {:?}",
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
    search::open_search(&mut robot_off);
    assert!(!robot_off.find_by_tag("top-peers-strip").exists());
}

#[test]
fn search_suggestions_share_one_list_and_leave_room_for_results() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.dialogs[0].title = "Home chat".into();
    let mut recent = crangram_client::RecentPeer::from(&snap.dialogs[0]);
    recent.title = "Recent chat".into();
    recent.detail = Some("@recent".into());
    snap.recent_searches = [recent].into();
    snap.top_peers = sample_top_peers();
    let mut robot = render(snap, |_| {});
    robot.find_by_text("Home chat").assert_exists();
    search::open_search(&mut robot);
    let frequent = robot
        .find_by_tag("top-peers-strip")
        .bounds()
        .expect("frequent peers");
    let recent = robot
        .find_by_tag("clear-recent-searches")
        .bounds()
        .expect("recent header");
    assert!(
        frequent.y + frequent.height <= recent.y,
        "{frequent:?} {recent:?}"
    );
    robot.find_by_text("Recent chat").assert_exists();
    robot.find_by_text("@recent").assert_exists();
    assert!(robot.shell_mut().on_paste("Home"));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("top-peers-strip").exists());
    assert!(!robot.find_by_tag("clear-recent-searches").exists());
    robot.find_by_text("Home chat").assert_exists();
    assert!(robot.find_by_tag("close-search-btn").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("top-peers-strip").exists());
    assert!(robot.find_by_text("Home chat").click());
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

#[test]
fn the_saved_chat_has_its_own_sign_in_the_list_and_in_recent_searches() {
    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render(snap.clone(), |_| {});
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("saved-avatar").exists());
    drop(robot);

    snap.dialogs[0].title = "Saved Messages".into();
    snap.dialogs[0].status_subtitle = "Saved Messages".into();
    snap.recent_searches = [crangram_client::RecentPeer::from(&snap.dialogs[0])].into();
    let mut robot = render(snap, |_| {});
    robot.wait_for_motion();
    robot.find_by_tag("saved-avatar").assert_exists();
    search::open_search(&mut robot);
    robot.find_by_tag("saved-avatar").assert_exists();
}
