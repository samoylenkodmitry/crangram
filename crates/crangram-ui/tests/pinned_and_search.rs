//! Exercises pinned messages banner, Pin/Unpin actions, and in-chat message search UI.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use coroflow::TestScheduler;
use crangram_client::{
    ChatSearchHit, ClientCommand, InChatSearchState, MessagePinAction, PinnedMessageSummary,
};
use cranpose::prelude::{Key, KeyEvent};
use support::{CHAT, conversation, render, render_with_scheduler};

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
        loading: false,
        hits: vec![ChatSearchHit {
            message_id: 1,
            sender_name: "You".into(),
            preview: "Earlier message".into(),
            time_label: "12:00".into(),
        }],
        total_count: 1,
    });

    let time = Rc::new(TestScheduler::new());
    let mut robot = render_with_scheduler(
        snap,
        move |cmd| sink.borrow_mut().push(cmd),
        Some(Rc::clone(&time)),
    );
    assert!(robot.find_by_tag("chat-search-btn").click());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("in-chat-search-bar").assert_exists();
    robot.find_by_tag("search-next").assert_exists();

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
            } if query == "leetcode"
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
            } if query == "leetcode"
        )),
        "expected debounced SearchChatMessages(leetcode), got: {:?}",
        commands.borrow()
    );

    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("in-chat-search-bar").exists());
}
