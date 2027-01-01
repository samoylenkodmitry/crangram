//! Exercise chat search using synthetic timelines and the public screen.
#![cfg(feature = "preview")]
use std::{cell::RefCell, rc::Rc};

use coroflow::TestScheduler;
use crangram_client::{
    ChatId, ChatQuery, ClientCommand, InChatSearchState, MessageAttachment, SearchFilters,
    SearchKind, SearchPhase,
};

mod support;
use support::{conversation, render};

const FIRST: ChatId = ChatId::User(11);
const SECOND: ChatId = ChatId::User(12);

fn group() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    let chat = ChatId::Group(20);
    snap.active_chat = Some(chat);
    snap.dialogs[0].id = chat;
    let first = &mut snap.active_messages[0];
    first.sender_id = Some(FIRST);
    first.sender_name = "Editor".into();
    first.outgoing = false;
    first.text = "Собрание".into();
    let mut other = first.clone();
    other.id = 2;
    other.sender_id = Some(SECOND);
    snap.active_messages.push(other);
    snap
}

#[test]
fn type_without_text_retries_cancels_and_clears_on_a_phone() {
    let mut snap = conversation();
    let query = ChatQuery {
        text: String::new(),
        filters: SearchFilters {
            kind: SearchKind::Photos,
            sender: None,
            ..SearchFilters::default()
        },
    };
    let mut results = InChatSearchState::filtered(query.clone(), &[], None);
    results.phase = SearchPhase::Failed;
    snap.in_chat_search = Some(results);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&calls);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SearchChatMessages { query, .. } = cmd {
            log.borrow_mut().push(query);
        }
    });
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    for tag in [
        "chat-search-btn",
        "search-filters",
        "search-kind-photos",
        "search-filter-apply",
        "search-more",
        "search-filters",
        "search-kind-videos",
        "search-filter-cancel",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert_eq!(calls.borrow().as_slice(), &[query.clone(), query]);
    robot.find_by_text("Photos").assert_exists();
    assert!(robot.find_by_tag("search-filters").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("search-filter-tabs").exists());
    assert!(robot.find_by_tag("search-filter-reset").click());
    robot.wait_for_motion();
    assert!(calls.borrow().last().is_some_and(ChatQuery::is_empty));
    robot.find_by_tag("search-calendar").assert_exists();
}

#[test]
fn same_name_senders_stay_distinct_when_combined_with_text_and_type() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&calls);
    let time = Rc::new(TestScheduler::new());
    let mut snap = group();
    let mut query = ChatQuery {
        text: "notes".into(),
        filters: SearchFilters {
            kind: SearchKind::Files,
            sender: Some(SECOND),
            ..SearchFilters::default()
        },
    };
    let mut old = InChatSearchState::filtered(query.clone(), &[], None);
    old.phase = SearchPhase::Failed;
    snap.in_chat_search = Some(old);
    let mut robot = support::render_with_scheduler(
        snap,
        move |cmd| {
            if let ClientCommand::SearchChatMessages { query, .. } = cmd {
                log.borrow_mut().push(query);
            }
        },
        Some(Rc::clone(&time)),
    );
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("chat-search-btn").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("in-chat-search-input").click());
    assert!(robot.shell_mut().on_paste("notes"));
    time.advance_until_idle();
    robot.wait_for_motion();
    for (tag, sender) in [("search-sender-12", SECOND), ("search-sender-11", FIRST)] {
        assert!(robot.find_by_tag("search-filters").click());
        robot.wait_for_motion();
        assert!(robot.find_by_tag("search-kind-files").click());
        robot.wait_for_motion();
        assert!(robot.find_by_text("From").click());
        robot.wait_for_idle();
        robot.find_by_text("Editor · 11").assert_exists();
        robot.find_by_text("Editor · 12").assert_exists();
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_idle();
        assert!(robot.find_by_tag("search-filter-apply").click());
        time.run_current();
        robot.wait_for_motion();
        query.filters.sender = Some(sender);
        assert_eq!(calls.borrow().last(), Some(&query));
        assert_eq!(robot.find_by_tag("search-more").exists(), sender == SECOND);
    }
    assert!(robot.find_by_tag("in-chat-search-close").click());
    robot.wait_for_motion();
    assert!(calls.borrow().last().is_some_and(ChatQuery::is_empty));
}

#[test]
fn local_media_search_requires_the_same_author_and_keyword() {
    let mut messages = group().active_messages;
    for m in &mut messages {
        m.attachment = Some(MessageAttachment::Photo {
            bytes: None,
            width: 400,
            height: 200,
            caption: m.text.clone(),
            still: crangram_client::PhotoStill::Preview,
            spoiler: false,
        });
    }
    let mut text = messages[0].clone();
    text.attachment = None;
    text.id = 3;
    messages.push(text);
    let mut query = ChatQuery {
        text: "  СОБРАНИЕ  ".into(),
        filters: SearchFilters {
            kind: SearchKind::Media,
            sender: Some(FIRST),
            ..SearchFilters::default()
        },
    };
    let hits = InChatSearchState::filtered(query.clone(), &messages, None);
    assert_eq!(hits.total_count, 1);
    assert_eq!(hits.hits[0].message_id, 1);
    query.text.clear();
    query.filters.sender = None;
    assert_eq!(
        InChatSearchState::filtered(query.clone(), &messages, None).total_count,
        2
    );
    query.filters.kind = SearchKind::Videos;
    assert!(
        InChatSearchState::filtered(query, &messages, None)
            .hits
            .is_empty()
    );
}

fn member(chat: ChatId, name: &str) -> crangram_client::MemberDirectory {
    crangram_client::MemberDirectory {
        chat,
        query: name.into(),
        phase: SearchPhase::Ready,
        next: None,
        restricted: false,
        members: std::sync::Arc::new(vec![crangram_client::SearchMember {
            user_id: 70,
            name: "Reviewer".into(),
            username: Some("review_oak".into()),
        }]),
    }
}

#[test]
fn member_name_search_is_debounced_and_old_results_stay_hidden_until_the_matching_page() {
    let time = Rc::new(TestScheduler::new());
    let mut snap = group();
    let room = ChatId::Channel(20);
    snap.active_chat = Some(room);
    snap.dialogs[0].id = room;
    snap.member_directory = Some(member(room, "old"));
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&events);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let preview = crangram_ui::PreviewCommands::new(move |cmd| log.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), preview, Some(Rc::clone(&time)));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    for tag in ["chat-search-btn", "search-filters"] {
        assert!(robot.find_by_tag(tag).click());
        time.run_current();
        robot.wait_for_motion();
    }
    assert!(robot.find_by_text("From").click());
    time.run_current();
    robot.wait_for_idle();
    assert!(robot.find_by_tag("search-member-input").click());
    assert!(robot.shell_mut().on_paste("@review"));
    time.run_current();
    robot.wait_for_idle();
    assert!(
        !events
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::SearchMembers { .. }))
    );
    time.advance_until_idle();
    robot.wait_for_idle();
    assert!(events.borrow().iter().any(
        |c| matches!(c,ClientCommand::SearchMembers{chat,query} if *chat==room&&query=="@review")
    ));
    assert!(!robot.find_by_tag("search-sender-70").exists());
    let mut page = member(room, "review");
    page.next = core::num::NonZeroI32::new(1);
    snap.member_directory = Some(page.clone());
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_idle();
    assert!(robot.find_by_tag("member-more").click());
    assert!(events.borrow().iter().any(
        |c| matches!(c,ClientCommand::MoreMembers{chat,query} if *chat==room&&query=="@review")
    ));
    page.phase = SearchPhase::Failed;
    snap.member_directory = Some(page);
    updates.set(snap);
    time.run_current();
    robot.wait_for_idle();
    assert!(robot.find_by_tag("member-retry").click());
    assert_eq!(
        events
            .borrow()
            .iter()
            .filter(|c| matches!(c, ClientCommand::MoreMembers { .. }))
            .count(),
        2
    );
    robot.set_viewport(320, 300);
    robot.wait_for_idle();
    let first = robot
        .find_by_tag("search-sender-70")
        .bounds()
        .expect("first author");
    let apply = robot
        .find_by_tag("search-filter-apply")
        .bounds()
        .expect("apply");
    assert!(
        first.height >= 44.0 && first.y + first.height <= apply.y,
        "{first:?} {apply:?}"
    );
    assert!(robot.find_by_tag("search-sender-70").click());
    robot.wait_for_idle();
    assert!(robot.find_by_tag("search-filter-apply").click());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("From Reviewer").assert_exists();
    assert!(
        events
            .borrow()
            .iter()
            .any(|c| matches!(c,ClientCommand::CloseMemberSearch(chat) if *chat==room))
    );
    assert!(events.borrow().iter().any(|c|matches!(c,ClientCommand::SearchChatMessages{query,..} if query.filters.sender==Some(ChatId::User(70))&&query.text.is_empty())));
}

#[test]
fn basic_groups_filter_by_username_and_keep_posts_sent_as_a_channel() {
    let mut snap = group();
    let mut directory = member(ChatId::Group(20), "");
    std::sync::Arc::make_mut(&mut directory.members)[0].name = "Robin".into();
    snap.member_directory = Some(directory);
    snap.active_messages[0].sender_id = Some(ChatId::Channel(555));
    snap.active_messages[0].sender_name = "Review feed".into();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&calls);
    let mut robot = render(snap, move |cmd| log.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("chat-search-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("search-filters").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("From").click());
    robot.wait_for_idle();
    assert!(robot.find_by_tag("search-member-input").click());
    assert!(robot.shell_mut().on_paste("review"));
    robot.wait_for_idle();
    robot.find_by_text("Robin").assert_exists();
    robot.find_by_text("Review feed").assert_exists();
    assert!(!robot.find_by_tag("search-sender-12").exists());
    let channel = format!("search-sender-{}", ChatId::Channel(555).stable_key());
    assert!(robot.find_by_tag(&channel).click());
    robot.wait_for_idle();
    assert!(robot.find_by_tag("search-filter-apply").click());
    robot.wait_for_motion();
    assert!(calls.borrow().iter().any(|c|matches!(c,ClientCommand::SearchChatMessages{query,..} if query.filters.sender==Some(ChatId::Channel(555)))));
}

#[test]
fn date_only_search_includes_midnight_and_the_last_second_of_the_last_day() {
    use crangram_client::{HistoryDay, SearchDates};
    let dates = SearchDates {
        from: HistoryDay::from_unix_days(2),
        through: HistoryDay::from_unix_days(3),
    };
    let sample = conversation().active_messages.remove(0);
    let history = [2 * 86_400 - 1, 2 * 86_400, 4 * 86_400 - 1, 4 * 86_400].map(|date| {
        let mut msg = sample.clone();
        msg.date = date;
        msg.id = i64::from(date);
        msg
    });
    let mut query = ChatQuery::default();
    query.filters.dates = dates;
    let result = InChatSearchState::filtered(query.clone(), &history, None);
    assert_eq!(
        result
            .hits
            .iter()
            .map(|hit| hit.message_id)
            .collect::<Vec<_>>(),
        [4 * 86_400 - 1, 2 * 86_400]
    );
    query.filters.dates = SearchDates {
        from: dates.through,
        through: dates.from,
    };
    assert!(!query.filters.dates.valid());
    assert!(
        InChatSearchState::filtered(query, &history, None)
            .hits
            .is_empty()
    );
}

#[test]
fn day_picker_preserves_the_type_and_does_not_apply_an_unconfirmed_draft() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&calls);
    let mut robot = render(conversation(), move |cmd| {
        if let ClientCommand::SearchChatMessages { query, .. } = cmd {
            sink.borrow_mut().push(query);
        }
    });
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    for tag in [
        "chat-search-btn",
        "search-filters",
        "search-kind-photos",
        "chat-date-range",
        "search-date-from",
        "history-date-apply",
        "search-date-through",
        "history-date-apply",
        "search-dates-apply",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert!(calls.borrow().is_empty());
    assert!(robot.find_by_tag("search-filter-apply").click());
    robot.wait_for_motion();
    let calls = calls.borrow();
    assert_eq!(calls.len(), 1);
    let filters = calls[0].filters;
    assert_eq!(filters.kind, SearchKind::Photos);
    assert!(filters.dates.from.is_some());
    assert_eq!(filters.dates.from, filters.dates.through);
}
