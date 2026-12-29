//! Exercises pinned messages banner, Pin/Unpin actions, and in-chat message search UI.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc, sync::Arc};

mod support;

use coroflow::TestScheduler;
use crangram_client::{
    ChatSearchHit, ClientCommand, InChatSearchState, MessagePinAction, PinnedMessageSummary,
};
use cranpose::prelude::{Key, KeyEvent};
use support::{CHAT, conversation, render};

#[test]
fn pinned_banner_shows_preview_and_unpins_on_button_tap() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.pinned_messages = vec![
        PinnedMessageSummary {
            message_id: 1,
            sender_name: "You".into(),
            preview: "Important announcement".into(),
        },
        PinnedMessageSummary {
            message_id: 2,
            sender_name: "Alice".into(),
            preview: "Second pinned note".into(),
        },
    ];

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_tag("pinned-banner").assert_exists();
    robot.find_by_text("Pinned message 1 of 2").assert_exists();
    robot
        .find_by_text("You: Important announcement")
        .assert_exists();

    assert!(robot.find_by_tag("unpin-banner-btn").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::UpdateMessagePin {
                chat: CHAT,
                message_id: 1,
                action: MessagePinAction::Unpin,
            }
        )),
        "expected UpdateMessagePin(Unpin), got: {:?}",
        commands.borrow()
    );
}

#[test]
fn message_actions_exposes_pin_and_dispatches_command() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Pin").click());
    robot.wait_for_motion();

    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::UpdateMessagePin {
                chat: CHAT,
                message_id: 1,
                action: MessagePinAction::Pin,
            }
        )),
        "expected UpdateMessagePin(Pin), got: {:?}",
        commands.borrow()
    );
}

#[test]
fn in_chat_search_opens_searches_navigates_and_closes_on_escape() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.in_chat_search = Some(InChatSearchState {
        query: "Earlier".into(),
        phase: crangram_client::SearchPhase::Ready,
        next_offset: None,
        hits: vec![ChatSearchHit {
            message_id: 1,
            sender_name: "You".into(),
            preview: "Earlier message".into(),
            time_label: "12:00".into(),
        }]
        .into(),
        total_count: 1,
    });

    let time = Rc::new(TestScheduler::new());
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, Some(Rc::clone(&time)));
    assert!(robot.find_by_tag("chat-search-btn").click());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("in-chat-search-bar").assert_exists();
    assert!(!robot.find_by_tag("search-next").exists());

    assert!(robot.find_by_tag("in-chat-search-input").click());
    assert!(robot.shell_mut().on_paste("leetcode"));
    time.run_current();
    robot.wait_for_motion();
    assert!(
        !commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SearchChatMessages {
                chat: CHAT,
                query,
            } if query.text == "leetcode"
        )),
        "search query must wait for debounce before dispatching"
    );

    time.advance_until_idle();
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SearchChatMessages {
                chat: CHAT,
                query,
            } if query.text == "leetcode"
        )),
        "expected debounced SearchChatMessages(leetcode), got: {:?}",
        commands.borrow()
    );

    assert!(!robot.find_by_tag("search-next").exists());
    let mut results = snap.in_chat_search.take().expect("loaded page");
    results.query = "leetcode".into();
    Arc::make_mut(&mut results.hits)[0].message_id = 90;
    results.total_count = 2;
    results.next_offset = core::num::NonZeroI32::new(90);
    snap.in_chat_search = Some(results.clone());
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("search-next").assert_exists();
    robot.find_by_tag("search-hit-90").assert_exists();
    assert!(robot.find_by_tag("search-prev").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::LoadOlderSearchMatches {chat:CHAT,query} if query.text=="leetcode")));
    Arc::make_mut(&mut results.hits).push(ChatSearchHit {
        message_id: 42,
        sender_name: "Author".into(),
        preview: "Older match".into(),
        time_label: "11:00".into(),
    });
    results.next_offset = None;
    snap.in_chat_search = Some(results);
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("search-hit-42").assert_exists();
    assert!(!robot.find_by_tag("search-more").exists());
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::JumpToMessage {
            chat: CHAT,
            message_id: 42
        }
    )));
    assert!(robot.find_by_tag("in-chat-search-input").click());
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("in-chat-search-bar").exists());
    let log = commands.borrow();
    let last_query = log.iter().rev().find_map(|cmd| match cmd {
        ClientCommand::SearchChatMessages { chat: CHAT, query } => Some(query.text.as_str()),
        _ => None,
    });
    assert_eq!(last_query, Some(""));
}

#[test]
fn local_search_preserves_recency_for_secret_ids_and_includes_all_matches() {
    let mut sample = conversation().active_messages.remove(0);
    sample.text = "Match".into();
    let mut messages: Vec<_> = (1..=75)
        .map(|id| {
            let mut message = sample.clone();
            message.id = -id;
            message
        })
        .collect();
    sample.is_service = true;
    messages.push(sample);
    let result = InChatSearchState::local("  MATCH ", &messages);
    assert_eq!(result.total_count, 75);
    assert_eq!(result.hits[0].message_id, -75);
    assert_eq!(result.hits[74].message_id, -1);
    assert!(result.next_offset.is_none());
}

#[test]
fn timeline_consumes_each_request_to_open_the_same_post_once() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    let id = snap.active_messages[0].id;
    let time = Rc::new(TestScheduler::new());
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, Some(Rc::clone(&time)));
    for (target, count) in [(Some(id), 1), (None, 1), (Some(id), 2)] {
        snap.jump_target_message_id = target;
        updates.set(snap.clone());
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(commands.borrow().iter().filter(|cmd| matches!(cmd, ClientCommand::AcknowledgeJump { chat: CHAT, message_id } if *message_id == id)).count(), count);
    }
}

#[test]
fn a_long_result_count_keeps_the_query_and_navigation_usable_on_a_phone() {
    let mut snapshot = conversation();
    let query = "community";
    snapshot.in_chat_search = Some(InChatSearchState {
        query: query.into(),
        phase: crangram_client::SearchPhase::Ready,
        next_offset: core::num::NonZeroI32::new(22),
        hits: [23, 22]
            .into_iter()
            .map(|message_id| ChatSearchHit {
                message_id,
                sender_name: "Editor".into(),
                preview: "Community schedule".into(),
                time_label: "10:00".into(),
            })
            .collect::<Vec<_>>()
            .into(),
        total_count: 123_456,
    });
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&calls);
    let mut robot = render(snapshot, move |cmd| {
        if let ClientCommand::JumpToMessage { message_id, .. } = cmd {
            log.borrow_mut().push(message_id);
        }
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("chat-search-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("in-chat-search-input").click());
    assert!(robot.shell_mut().on_paste(query));
    robot.wait_for_motion();
    let field = robot
        .find_by_tag("in-chat-search-input")
        .bounds()
        .expect("query field");
    assert!(field.width >= 120.0, "{field:?}");
    assert!(!robot.find_by_tag("composer").exists());
    robot.set_viewport(320, 240);
    robot.wait_for_motion();
    let more = robot.find_by_tag("search-more").bounds().expect("paging");
    assert!(more.y + more.height <= 240.0, "{more:?}");
    for tag in ["search-prev", "search-next", "in-chat-search-close"] {
        let bounds = robot.find_by_tag(tag).bounds().expect("search action");
        assert!(
            bounds.width >= 44.0 && bounds.height >= 44.0 && bounds.x + bounds.width <= 320.0,
            "{tag} {bounds:?}"
        );
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_motion();
    }
    assert_eq!(*calls.borrow(), [22, 23]);
    robot.find_by_tag("composer").assert_exists();
}
