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
            downloading: false,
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
