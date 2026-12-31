//! Search queries, stale results and local contacts through the preview repository.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/search.rs"]
mod search;
mod support;

use coroflow::{MutableStateFlow, TestScheduler};
use crangram_client::{ClientCommand, ContactSummary, DirectorySearch, SearchPhase};
use crangram_ui::PreviewCommands;
use search::open_search;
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
    open_search(&mut robot);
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

#[test]
fn pasted_forum_post_is_an_explicit_destination_not_a_global_text_query() {
    check_link_action(
        "https://t.me/public_test/17/82",
        "Open message",
        "@public_test · Topic 17 · Message 82",
    );
}

#[test]
fn business_link_stays_out_of_search_until_review() {
    check_link_action(
        "https://t.me/m/SyntheticOne",
        "Review business chat",
        "Check the recipient and suggested message",
    );
}

#[test]
fn premium_gift_stays_out_of_search_and_waits_for_explicit_review() {
    check_link_action(
        "https://t.me/giftcode/SyntheticOne",
        "Check Premium gift",
        "Review before redeeming",
    );
}

fn check_link_action(target: &str, action: &str, detail: &str) {
    let mut snap = conversation();
    snap.active_chat = None;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(
        snap,
        PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd)),
        Some(Rc::clone(&time)),
    );
    open_search(&mut robot);
    assert!(robot.shell_mut().on_paste(target));
    robot.wait_for_motion();
    time.advance_until_idle();
    robot.wait_for_motion();
    assert!(!commands.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::Search(query) if !query.is_empty()
    ) || matches!(
        cmd,
        ClientCommand::OpenTelegramLink(_)
    )));
    robot.find_by_text(action).assert_exists();
    robot.find_by_text(detail).assert_exists();
    assert!(robot.find_by_tag("search-link").click());
    robot.wait_for_motion();
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|cmd| matches!(cmd, ClientCommand::OpenTelegramLink(url) if url == target))
            .count(),
        1
    );
}

#[test]
fn search_field_and_clear_control_keep_accessible_names_while_typing() {
    use cranpose_testing::robot_assertions::semantics_contain_text;
    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = support::render(snap, |_| {});
    robot.shell_mut().set_semantics_enabled(true);
    robot.wait_for_motion();
    open_search(&mut robot);
    assert!(robot.shell_mut().on_paste("needle"));
    robot.wait_for_motion();
    let tree = robot
        .shell_mut()
        .semantics_tree()
        .expect("search semantics");
    assert!(semantics_contain_text(tree.root(), "Search chats"));
    assert!(semantics_contain_text(tree.root(), "Clear search"));
    assert!(robot.find_by_tag("clear-search").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("clear-search").exists());
    robot.find_by_text("Search chats").assert_exists();
}

#[test]
fn pasting_invites_requires_explicit_review_and_never_searches_the_hash() {
    use cranpose::prelude::ImeAction;
    let mut snap = conversation();
    snap.active_chat = None;
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(
        snap,
        PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd)),
        Some(Rc::clone(&time)),
    );
    open_search(&mut robot);
    assert!(robot.shell_mut().on_paste("https://t.me/+SampleInvite"));
    robot.wait_for_motion();
    time.advance_until_idle();
    robot.wait_for_motion();
    robot.find_by_text("Review invitation").assert_exists();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Search));
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("join-link-submit").assert_exists();
    robot
        .find_by_text("https://t.me/+SampleInvite")
        .assert_exists();
    assert!(!sent.borrow().iter().any(
        |c| matches!(c, ClientCommand::Search(text) if !text.is_empty())
            || matches!(c, ClientCommand::OpenTelegramLink(_))
    ));
}

#[test]
fn editing_an_invalid_invite_never_sends_it_as_a_directory_search() {
    let mut snap = conversation();
    snap.active_chat = None;
    let time = Rc::new(TestScheduler::new());
    let mut robot = support::render_with_scheduler(
        snap,
        |event| {
            assert!(!matches!(event, ClientCommand::OpenTelegramLink(_)));
            assert!(!matches!(event,ClientCommand::Search(query) if !query.is_empty()));
        },
        Some(Rc::clone(&time)),
    );
    open_search(&mut robot);
    assert!(
        robot
            .shell_mut()
            .on_paste("tg://join?invite=ExampleInvalid!")
    );
    robot.wait_for_motion();
    time.advance_until_idle();
    robot.wait_for_motion();
    robot.find_by_text("Cannot open link").assert_exists();
}

#[test]
fn local_chat_and_distinct_message_matches_share_a_list_and_open_the_selected_message() {
    use crangram_client::{GlobalCursor, GlobalHit};
    let mut snap = conversation();
    snap.active_chat = None;
    let chat = snap.dialogs[0].id;
    snap.dialogs[0].title = "Comet club".into();
    snap.search_results = snap.dialogs.clone();
    snap.dialog_search.query = "Comet".into();
    let cursor = GlobalCursor {
        chat,
        rate: 104,
        message_id: 18,
    };
    snap.dialog_search.next = Some(cursor);
    snap.dialog_search.hits = std::sync::Arc::new(
        [21, 18]
            .into_iter()
            .map(|message_id| {
                let mut dialog = snap.dialogs[0].clone();
                dialog.draft = None;
                dialog.preview = format!("Comet entry {message_id}");
                GlobalHit { dialog, message_id }
            })
            .collect(),
    );
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let updates = MutableStateFlow::new(snap.clone());
    let observer = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(snap.clone(), observer, Some(Rc::clone(&time)));
    open_search(&mut robot);
    assert!(robot.shell_mut().on_paste("Comet"));
    time.advance_until_idle();
    robot.wait_for_motion();
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Messages").assert_exists();
    robot.find_by_text("Comet entry 21").assert_exists();
    robot.find_by_text("Comet entry 18").assert_exists();
    assert_eq!(
        sent.borrow()
            .iter()
            .filter(|c| matches!(c,ClientCommand::LoadMoreGlobal(next) if *next==cursor))
            .count(),
        1
    );
    snap.dialog_search.phase = SearchPhase::Failed;
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Comet entry 18").assert_exists();
    assert!(robot.find_by_tag("retry-global-search").click());
    time.run_current();
    assert_eq!(
        sent.borrow()
            .iter()
            .filter(|c| matches!(c,ClientCommand::LoadMoreGlobal(next) if *next==cursor))
            .count(),
        2
    );
    assert!(
        robot
            .find_by_tag(&format!("global-hit-{}-18", chat.stable_key()))
            .click()
    );
    time.run_current();
    assert!(
        sent.borrow().iter().any(
            |cmd| matches!(cmd,ClientCommand::OpenGlobalHit{chat:id,message_id:18} if *id==chat)
        )
    );
    snap.dialog_search.query = "older".into();
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Comet entry 18").exists());
}

#[test]
fn global_filters_restart_the_same_text_and_dates_use_the_calendar() {
    use crangram_client::{SearchFolder, SearchKind, SearchPeers};
    let mut snap = conversation();
    snap.active_chat = None;
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let observer = PreviewCommands::new(move |cmd| {
        if let ClientCommand::SearchScoped { query, filters } = cmd {
            assert_eq!(query, "Comet");
            sink.borrow_mut().push(filters);
        }
    });
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(snap, observer, Some(Rc::clone(&time)));
    open_search(&mut robot);
    assert!(robot.shell_mut().on_paste("Comet"));
    time.advance_until_idle();
    robot.wait_for_motion();
    for tag in [
        "global-peers",
        "global-option-groups",
        "global-folder",
        "global-option-archive",
        "global-kind",
        "global-option-photos",
        "global-dates",
        "search-date-from",
        "history-date-apply",
        "search-dates-apply",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.wait_for_motion();
    }
    let filters = sent.borrow();
    assert_eq!(filters.len(), 4);
    let last = filters.last().expect("filtered query");
    assert_eq!(last.peers, SearchPeers::Groups);
    assert_eq!(last.folder, SearchFolder::Archive);
    assert_eq!(last.kind, SearchKind::Photos);
    assert!(last.dates.from.is_some() && last.dates.through.is_none());
}

#[test]
fn recent_searches_only_appear_in_empty_search_and_clear_by_peer() {
    use crangram_client::{ChatId, RecentPeer};
    let mut snap = conversation();
    snap.active_chat = None;
    let peer = snap.dialogs[0].id;
    let mut first = RecentPeer::from(&snap.dialogs[0]);
    first.title = "Recent comet".into();
    let second = RecentPeer {
        id: ChatId::Group(42),
        title: "Recent stars".into(),
        ..first.clone()
    };
    snap.recent_searches = [first, second.clone()].into();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let updates = MutableStateFlow::new(snap.clone());
    let observer = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(snap.clone(), observer, Some(Rc::clone(&time)));
    assert!(!robot.find_by_text("Recent comet").exists());
    open_search(&mut robot);
    robot.find_by_text("Recent comet").assert_exists();
    robot.find_by_text("Recent stars").assert_exists();
    assert!(
        robot
            .find_by_tag(&format!("forget-search-{}", peer.stable_key()))
            .click()
    );
    time.run_current();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c,ClientCommand::ForgetRecentSearch(id) if *id==peer))
    );
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::OpenSearchChat(_)))
    );
    snap.recent_searches = [second.clone()].into();
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Recent comet").exists());
    assert!(
        robot
            .find_by_tag(&format!("recent-search-{}", second.id.stable_key()))
            .click()
    );
    time.run_current();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::OpenSearchChat(id) if *id==second.id))
    );
    assert!(robot.find_by_tag("clear-recent-searches").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Cancel").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::ClearRecentSearches))
    );
    assert!(robot.find_by_tag("clear-recent-searches").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Clear").click());
    time.run_current();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::ClearRecentSearches))
    );
    snap.recent_searches = std::sync::Arc::default();
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Recent stars").exists());
    assert!(!robot.find_by_tag("clear-recent-searches").exists());
}

#[test]
fn opening_a_local_match_during_debounce_uses_the_search_path() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.dialogs[0].title = "Orion lab".into();
    let chat = snap.dialogs[0].id;
    snap.recent_searches = [crangram_client::RecentPeer::from(&snap.dialogs[0])].into();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let observer = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd));
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(snap, observer, Some(Rc::clone(&time)));
    open_search(&mut robot);
    robot.find_by_tag("clear-recent-searches").assert_exists();
    assert!(robot.shell_mut().on_paste("Orion"));
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("clear-recent-searches").exists());
    assert!(robot.find_by_text("Orion lab").click());
    time.run_current();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::OpenSearchChat(id) if *id==chat))
    );
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::Search(term) if !term.is_empty()))
    );
}

#[test]
fn public_posts_require_an_explicit_tap_then_slot_consent_for_this_query_only() {
    use crangram_client::{GlobalFilters, PublicPostPrompt};
    let mut snap = conversation();
    snap.active_chat = None;
    snap.dialog_search.query = "Comet".into();
    snap.dialog_search.filters = GlobalFilters::public_posts();
    snap.dialog_search.public_prompt = Some(PublicPostPrompt::UseSlot {
        remaining: 2,
        total: 3,
    });
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let updates = MutableStateFlow::new(snap.clone());
    let observer = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(snap.clone(), observer, Some(Rc::clone(&time)));
    open_search(&mut robot);
    assert!(robot.shell_mut().on_paste("Comet"));
    time.advance_until_idle();
    robot.wait_for_motion();
    let requests = || {
        sent.borrow().iter().filter(|c|matches!(c, ClientCommand::SearchScoped{filters,..} if *filters==GlobalFilters::public_posts())).count()
    };
    assert_eq!(requests(), 0);
    assert!(!robot.find_by_tag("use-free-search").exists());
    assert!(robot.find_by_tag("global-posts").click());
    time.advance_until_idle();
    robot.wait_for_motion();
    assert_eq!(requests(), 1);
    robot.find_by_text("2 of 3").assert_exists();
    assert!(!robot.find_by_text("No matching chats").exists());
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::ConfirmPublicPostSearch(_)))
    );
    assert!(robot.find_by_tag("use-free-search").click());
    time.run_current();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c,ClientCommand::ConfirmPublicPostSearch(q) if q=="Comet"))
    );
    snap.dialog_search.public_prompt = Some(PublicPostPrompt::Limit {
        wait_till: Some(1_780_000_000),
    });
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("use-free-search").exists());
    robot.find_by_text("UTC").assert_exists();
    assert!(robot.find_by_tag("dialog-search-input").click());
    assert!(robot.shell_mut().on_paste("s"));
    time.advance_until_idle();
    robot.wait_for_motion();
    assert_eq!(requests(), 1);
    assert!(!robot.find_by_tag("check-search-limit").exists());
    robot.find_by_tag("global-posts").assert_exists();
}

type OpenedResults = Rc<RefCell<Vec<(crangram_client::ChatId, Option<i64>)>>>;

struct KeyboardSearch {
    robot: support::Robot,
    time: Rc<TestScheduler>,
    updates: MutableStateFlow<crangram_client::AppSnapshot>,
    opened: OpenedResults,
}

fn keyboard_search(ids: impl IntoIterator<Item = i64>) -> KeyboardSearch {
    use crangram_client::GlobalHit;

    let mut snap = conversation();
    snap.active_chat = None;
    snap.dialogs[0].title = "Comet club".into();
    snap.dialog_search.query = "Comet".into();
    snap.search_results = snap.dialogs.clone();
    let mut dialog = snap.dialogs[0].clone();
    dialog.draft = None;
    snap.dialog_search.hits = ids
        .into_iter()
        .map(|message_id| {
            let mut hit = dialog.clone();
            hit.preview = format!("Comet result {message_id}");
            GlobalHit {
                dialog: hit,
                message_id,
            }
        })
        .collect::<Vec<_>>()
        .into();
    let opened = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&opened);
    let updates = MutableStateFlow::new(snap.clone());
    let observer = PreviewCommands::new(move |cmd| match cmd {
        ClientCommand::OpenSearchChat(id) => log.borrow_mut().push((id, None)),
        ClientCommand::OpenGlobalHit { chat, message_id } => {
            log.borrow_mut().push((chat, Some(message_id)));
        }
        _ => {}
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(snap.clone(), observer, Some(Rc::clone(&time)));
    robot.set_viewport(320, 568);
    robot.shell_mut().set_semantics_enabled(true);
    open_search(&mut robot);
    assert!(robot.shell_mut().on_paste("Comet"));
    time.advance_until_idle();
    robot.wait_for_motion();
    KeyboardSearch {
        robot,
        time,
        updates,
        opened,
    }
}

#[test]
fn search_submission_opens_only_the_first_current_match() {
    use cranpose::prelude::{ImeAction, Key, KeyEvent};

    let KeyboardSearch {
        mut robot,
        time,
        updates,
        opened,
    } = keyboard_search([19]);
    let mut snap = updates.value();
    let chat = snap.dialogs[0].id;
    robot.find_by_text("Comet club").assert_exists();
    robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_down(Key::Enter, ""));
    time.run_current();
    assert_eq!(&*opened.borrow(), &[(chat, None)]);
    snap.search_results.clear();
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Comet result 19").assert_exists();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Search));
    time.run_current();
    assert_eq!(&*opened.borrow(), &[(chat, None), (chat, Some(19))]);
    assert!(robot.shell_mut().on_paste(" changed"));
    robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_down(Key::NumPadEnter, ""));
    time.advance_until_idle();
    robot.wait_for_motion();
    robot.shell_mut().on_ime_action(ImeAction::Search);
    time.run_current();
    assert_eq!(opened.borrow().len(), 2, "a stale match must not open");
}

#[test]
fn keyboard_search_keeps_the_chosen_message_visible_and_stable_across_result_updates() {
    use cranpose::prelude::{ImeAction, Key, KeyEvent};

    let KeyboardSearch {
        mut robot,
        time,
        updates,
        opened,
    } = keyboard_search(1..=15);
    let mut snap = updates.value();
    let chat = snap.dialogs[0].id;
    let tag = format!("global-hit-{}-14", chat.stable_key());
    assert!(!robot.find_by_tag(&tag).exists());
    for _ in 0..16 {
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::DirectionDown, ""));
        time.run_current();
        robot.wait_for_motion();
    }
    robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_down(Key::DirectionUp, ""));
    time.run_current();
    robot.wait_for_motion();
    let result = robot.find_by_tag(&tag).bounds().expect("chosen message");
    let field = robot
        .find_by_tag("dialog-search-input")
        .bounds()
        .expect("field");
    assert!(result.y >= field.y + field.height && result.y + result.height <= 568.0);
    let tree = cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("screen");
    assert_eq!(tree.find_by_tag(&tag).expect("hit").selected, Some(true));
    assert!(opened.borrow().is_empty());
    snap.search_results.clear();
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Search));
    time.run_current();
    assert_eq!(&*opened.borrow(), &[(chat, Some(14))]);
    std::sync::Arc::make_mut(&mut snap.dialog_search.hits).retain(|hit| hit.message_id != 14);
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_down(Key::Enter, ""));
    time.run_current();
    assert_eq!(
        opened.borrow().len(),
        1,
        "a replacement must not inherit selection"
    );
    assert!(robot.shell_mut().on_paste(" club"));
    time.advance_until_idle();
    robot.wait_for_motion();
    robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_down(Key::NumPadEnter, ""));
    time.run_current();
    assert_eq!(&*opened.borrow(), &[(chat, Some(14)), (chat, None)]);
}

#[test]
fn a_keyboard_result_stays_visible_after_rotation_with_large_text() {
    use cranpose::prelude::{Key, KeyEvent};

    let KeyboardSearch {
        mut robot,
        time,
        updates,
        opened,
    } = keyboard_search(1..=24);
    let mut snap = updates.value();
    snap.appearance_prefs.text_scale_percent = 130;
    let chat = snap.dialogs[0].id;
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    for _ in 0..15 {
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::DirectionDown, ""));
        time.run_current();
        robot.wait_for_motion();
    }
    let tag = format!("global-hit-{}-14", chat.stable_key());
    for (width, height) in [(320, 568), (568, 320), (320, 568)] {
        robot.set_viewport(width, height);
        time.run_current();
        robot.wait_for_motion();
        let selected = robot
            .find_by_tag(&tag)
            .bounds()
            .unwrap_or_else(|| panic!("selected row at {width} by {height}"));
        let field = robot
            .find_by_tag("dialog-search-input")
            .bounds()
            .expect("field");
        assert!(
            selected.y >= field.y + field.height && selected.y + selected.height <= height as f32,
            "selected {selected:?} under field {field:?} at {width} by {height}"
        );
    }
    robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_down(Key::Enter, ""));
    time.run_current();
    assert_eq!(&*opened.borrow(), &[(chat, Some(14))]);
}

#[test]
fn a_new_channel_in_remote_search_opens_from_the_matching_query() {
    open_directory_result(false);
}

#[test]
fn promoted_search_results_disclose_the_sponsor_before_a_click_or_report() {
    open_directory_result(true);
}

fn open_directory_result(promoted: bool) {
    use crangram_client::{
        ChatId, SponsoredAction as Action, SponsoredKey, SponsoredPeer, SponsoredTarget,
    };
    let mut snapshot = conversation();
    snapshot.active_chat = None;
    let current = MutableStateFlow::new(snapshot.clone());
    let events = Rc::new(RefCell::new(Vec::new()));
    let trace = Rc::clone(&events);
    let preview = PreviewCommands::new(move |event| trace.borrow_mut().push(event))
        .with_snapshots(current.as_state_flow());
    let clock = Rc::new(TestScheduler::new());
    let mut robot = render_commands(snapshot.clone(), preview, Some(Rc::clone(&clock)));
    open_search(&mut robot);
    assert!(robot.shell_mut().on_paste("@studio"));
    clock.advance_until_idle();
    robot.wait_for_motion();
    let mut channel = snapshot.dialogs[0].clone();
    channel.id = ChatId::Channel(222);
    channel.title = "Studio news".into();
    channel.username = Some("studio".into());
    channel.preview = "@studio".into();
    channel.draft = None;
    channel.is_channel = true;
    snapshot.dialog_search.query = "@studio".into();
    snapshot.dialog_search.phase = SearchPhase::Ready;
    snapshot.dialog_search.directory = Some(SearchPhase::Loading);
    current.set(snapshot.clone());
    clock.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Searching…").assert_exists();
    assert!(!robot.find_by_text("No matching chats found").exists());
    let key = SponsoredKey {
        chat: channel.id,
        random_id: std::sync::Arc::from([5, 12]),
    };
    if promoted {
        snapshot.dialog_search.placements = std::sync::Arc::new(vec![SponsoredPeer {
            key: key.clone(),
            sponsor: Some("Exhibitors".into()),
            additional: Some("Weekend".into()),
        }]);
    }
    snapshot.search_results = vec![channel];
    snapshot.dialog_search.directory = Some(SearchPhase::Ready);
    current.set(snapshot);
    clock.advance_until_idle();
    robot.wait_for_motion();
    let actions = || {
        events
            .borrow()
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::Sponsored(id, action) if *id == key => Some(*action),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(robot.find_by_text("Sponsored").exists(), promoted);
    if promoted {
        assert_eq!(actions(), [Action::Viewed]);
        assert!(robot.find_by_tag("sponsored-info").click());
        robot.wait_for_motion();
        robot.find_by_text("Exhibitors").assert_exists();
        robot.find_by_text("Weekend").assert_exists();
        assert!(robot.find_by_tag("sponsored-info-close").click());
        robot.wait_for_motion();
        assert!(robot.find_by_tag("sponsored-report").click());
        robot.wait_for_motion();
        assert_eq!(actions(), [Action::Viewed, Action::Report]);
    }
    assert!(robot.find_by_text("Studio news").click());
    clock.run_current();
    robot.wait_for_motion();
    if promoted {
        assert_eq!(
            actions(),
            [
                Action::Viewed,
                Action::Report,
                Action::Open(SponsoredTarget::Link)
            ]
        );
    } else {
        assert!(actions().is_empty());
    }
    assert!(
        events
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenSearchChat(ChatId::Channel(222))))
    );
}
