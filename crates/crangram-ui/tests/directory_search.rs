//! Search queries, stale results and local contacts through the preview repository.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use coroflow::{MutableStateFlow, TestScheduler};
use crangram_client::{ClientCommand, ContactSummary, DirectorySearch, SearchPhase};
use crangram_ui::PreviewCommands;
use support::{conversation, render_commands};

#[test]
fn dialog_search_filters_local_handles_and_ignores_out_of_order_results() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.dialogs[0].username = Some("Rustacean".into());
    snap.dialogs[0].title = "Local dialog".into();
    let mut remote = snap.dialogs[0].clone();
    remote.title = "Old result".into();
    remote.username = None;
    snap.search_results = vec![remote];
    snap.dialog_search.query = "old".into();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let updates = MutableStateFlow::new(snap.clone());
    let observer = PreviewCommands::new(move |cmd| {
        if let ClientCommand::Search(text) = cmd {
            sink.borrow_mut().push(text);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(snap.clone(), observer, Some(Rc::clone(&time)));
    assert!(robot.find_by_tag("dialog-search-input").click());
    assert!(robot.shell_mut().on_paste("@rus"));
    time.run_current();
    robot.wait_for_motion();
    assert!(sent.borrow().is_empty());
    assert!(robot.shell_mut().on_paste("t"));
    time.run_current();
    robot.wait_for_motion();
    time.advance_until_idle();
    robot.wait_for_motion();
    assert_eq!(&*sent.borrow(), &["@rust"]);
    robot.find_by_text("Local dialog").assert_exists();
    assert!(!robot.find_by_text("Old result").exists());
    snap.dialog_search.query = "@rust".into();
    snap.search_results[0].title = "Current result".into();
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Current result").assert_exists();
    snap.dialog_search.query = "@rus".into();
    snap.search_results[0].title = "Stale result".into();
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Stale result").exists());
    robot.find_by_text("Local dialog").assert_exists();
    snap.dialog_search.query = "@rust".into();
    snap.dialog_search.phase = SearchPhase::Offline;
    snap.search_results.clear();
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    robot
        .find_by_text("Offline. No matching chats on this device.")
        .assert_exists();
    assert!(robot.find_by_tag("retry-global-search").click());
    time.run_current();
    assert_eq!(&*sent.borrow(), &["@rust", "@rust"]);
    assert!(robot.find_by_tag("dialog-search-input").click());
    assert!(
        robot
            .shell_mut()
            .on_key_event(&cranpose::prelude::KeyEvent::key_down(
                cranpose::prelude::Key::Escape,
                ""
            ))
    );
    time.run_current();
    robot.wait_for_motion();
    time.run_current();
    assert_eq!(&*sent.borrow(), &["@rust", "@rust", ""]);
    robot.find_by_text("Local dialog").assert_exists();
}

fn contact(user_id: i64, name: &str) -> ContactSummary {
    ContactSummary {
        user_id,
        access_hash: 0,
        name: name.to_owned(),
        username: Some("example".into()),
        phone: None,
        online: false,
    }
}

#[test]
fn contact_search_only_shows_remote_users_once_outside_local_contacts() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.contacts = vec![contact(1, "Local contact")];
    snap.contact_search = DirectorySearch {
        query: "example".into(),
        phase: SearchPhase::Ready,
    };
    snap.contact_search_results = vec![
        contact(1, "Duplicate local"),
        contact(2, "Remote contact"),
        contact(2, "Duplicate remote"),
    ];
    let time = Rc::new(TestScheduler::new());
    let mut robot = support::render_with_scheduler(snap, |_| {}, Some(Rc::clone(&time)));
    time.run_current();
    assert!(robot.find_by_tag("open-new-chat-btn").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(
        robot.find_by_tag("contact-search-input").click(),
        "{:?}",
        robot.get_all_text()
    );
    assert!(robot.shell_mut().on_paste("@example"));
    time.run_current();
    robot.wait_for_motion();
    time.advance_until_idle();
    robot.wait_for_motion();
    robot.find_by_text("Local contact").assert_exists();
    robot.find_by_text("Remote contact").assert_exists();
    assert!(!robot.find_by_text("Duplicate local").exists());
    assert!(!robot.find_by_text("Duplicate remote").exists());
}

#[test]
fn an_empty_contact_query_does_not_display_previous_global_matches() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.contacts = vec![contact(1, "Saved user")];
    snap.contact_search.query = "example".into();
    snap.contact_search_results = vec![contact(2, "Previous user")];
    let mut robot = support::render(snap, |_| {});
    assert!(robot.find_by_tag("open-new-chat-btn").click());
    robot.wait_for_motion();
    robot.find_by_text("Saved user").assert_exists();
    assert!(!robot.find_by_text("Previous user").exists());
}
