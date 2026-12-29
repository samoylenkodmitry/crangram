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
    let time = Rc::new(TestScheduler::new());
    let mut robot = support::render_with_scheduler(
        snapshot,
        move |cmd| {
            if let ClientCommand::JumpToMessage { message_id, .. } = cmd {
                log.borrow_mut().push(message_id);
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
    assert!(robot.shell_mut().on_paste(query));
    time.run_current();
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
        time.run_current();
        robot.wait_for_motion();
        if tag == "search-prev" {
            // The visible results can precede the debounced query dispatch.
            time.advance_until_idle();
            robot.wait_for_motion();
        }
    }
    assert_eq!(*calls.borrow(), [22, 23]);
    robot.find_by_tag("composer").assert_exists();
}

#[test]
fn pinned_list_opens_from_banner_pages_unpins_item_and_jumps() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.pinned_messages = vec![
        PinnedMessageSummary {
            message_id: 20,
            sender_name: "Alice".into(),
            preview: "Release checklist".into(),
        },
        PinnedMessageSummary {
            message_id: 10,
            sender_name: "Bob".into(),
            preview: "Design notes".into(),
        },
    ];
    snap.pinned_list = crangram_client::PinnedListState {
        total_count: 4,
        phase: crangram_client::SearchPhase::Ready,
        next_offset: core::num::NonZeroI32::new(10),
        can_pin: true,
        banner_dismissed: false,
        unpinning_all: false,
        error: None,
    };

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_text("Pinned message 1 of 4").assert_exists();

    assert!(robot.find_by_tag("pinned-list-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("pinned-list-dialog").assert_exists();
    robot.find_by_text("Showing 2 of 4").assert_exists();
    robot.find_by_tag("pinned-row-20").assert_exists();
    robot.find_by_tag("pinned-row-10").assert_exists();

    assert!(robot.find_by_tag("pinned-load-older").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadOlderPinnedMessages { chat: CHAT })),
        "expected LoadOlderPinnedMessages, got: {:?}",
        commands.borrow()
    );

    assert!(robot.find_by_tag("pinned-row-unpin-10").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::UpdateMessagePin {
                chat: CHAT,
                message_id: 10,
                action: MessagePinAction::Unpin,
            }
        )),
        "expected per-row UpdateMessagePin(Unpin), got: {:?}",
        commands.borrow()
    );

    assert!(robot.find_by_tag("pinned-row-jump-20").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("pinned-list-dialog").exists());
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::JumpToMessage {
                chat: CHAT,
                message_id: 20,
            }
        )),
        "expected JumpToMessage(20), got: {:?}",
        commands.borrow()
    );
}

#[test]
fn read_only_chat_hides_unpin_controls_and_supports_local_dismiss_and_menu_restore() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.pinned_messages = vec![
        PinnedMessageSummary {
            message_id: 1,
            sender_name: "Channel".into(),
            preview: "Weekly schedule".into(),
        },
        PinnedMessageSummary {
            message_id: 2,
            sender_name: "Channel".into(),
            preview: "Rules".into(),
        },
    ];
    snap.pinned_list = crangram_client::PinnedListState {
        total_count: 2,
        phase: crangram_client::SearchPhase::Ready,
        next_offset: None,
        can_pin: false,
        banner_dismissed: false,
        unpinning_all: false,
        error: None,
    };

    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);

    robot.find_by_tag("pinned-banner").assert_exists();
    assert!(!robot.find_by_tag("unpin-banner-btn").exists());
    robot
        .find_by_tag("dismiss-pinned-banner-btn")
        .assert_exists();

    assert!(robot.find_by_tag("dismiss-pinned-banner-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DismissPinnedBanner { chat: CHAT })),
        "expected DismissPinnedBanner, got: {:?}",
        commands.borrow()
    );
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::UpdateMessagePin { .. })),
        "read-only dismiss must never send UpdateMessagePin"
    );

    snap.pinned_list.banner_dismissed = true;
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("pinned-banner").exists());

    // Message actions also respect real can_pin == false.
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Pin").exists());
    assert!(!robot.find_by_text("Unpin").exists());
    assert!(robot.find_by_text("Copy").click());
    robot.wait_for_motion();

    // Pinned messages remain accessible via ChatMenu even after dismissing the banner.
    assert!(robot.find_by_tag("chat-menu-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Pinned messages").click());
    robot.wait_for_motion();
    robot.find_by_tag("pinned-list-dialog").assert_exists();
    assert!(!robot.find_by_tag("pinned-unpin-all-btn").exists());
    assert!(!robot.find_by_tag("pinned-row-unpin-1").exists());
    robot.find_by_text("Show banner").assert_exists();

    assert!(robot.find_by_tag("pinned-toggle-banner-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::RestorePinnedBanner { chat: CHAT })),
        "expected RestorePinnedBanner, got: {:?}",
        commands.borrow()
    );
}

#[test]
fn unpin_all_requires_confirmation_and_recovers_on_narrow_screen() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.pinned_messages = vec![
        PinnedMessageSummary {
            message_id: 30,
            sender_name: "Admin".into(),
            preview: "Launch schedule".into(),
        },
        PinnedMessageSummary {
            message_id: 20,
            sender_name: "Admin".into(),
            preview: "Checklist".into(),
        },
    ];
    snap.pinned_list = crangram_client::PinnedListState {
        total_count: 2,
        phase: crangram_client::SearchPhase::Ready,
        next_offset: None,
        can_pin: true,
        banner_dismissed: false,
        unpinning_all: false,
        error: None,
    };

    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("pinned-list-btn").click());
    robot.wait_for_motion();
    let unpin_bounds = robot
        .find_by_tag("pinned-unpin-all-btn")
        .bounds()
        .expect("unpin all button");
    assert!(
        unpin_bounds.x >= 0.0
            && unpin_bounds.x + unpin_bounds.width <= 320.0
            && unpin_bounds.y + unpin_bounds.height <= 640.0,
        "unpin all button clipped: {unpin_bounds:?}"
    );

    assert!(robot.find_by_tag("pinned-unpin-all-btn").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::UnpinAllMessages { .. })),
        "unpin all must require explicit confirmation"
    );
    assert!(robot.find_by_tag("pinned-unpin-all-cancel").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::UnpinAllMessages { .. })),
        "canceling confirmation must not dispatch UnpinAllMessages"
    );

    assert!(robot.find_by_tag("pinned-unpin-all-btn").click());
    robot.wait_for_motion();
    let confirm_bounds = robot
        .find_by_tag("pinned-unpin-all-confirm")
        .bounds()
        .expect("confirm unpin all button");
    assert!(
        confirm_bounds.x >= 0.0
            && confirm_bounds.x + confirm_bounds.width <= 320.0
            && confirm_bounds.y + confirm_bounds.height <= 640.0,
        "confirm button clipped: {confirm_bounds:?}"
    );
    assert!(robot.find_by_tag("pinned-unpin-all-confirm").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::UnpinAllMessages { chat: CHAT })),
        "expected UnpinAllMessages after confirmation, got: {:?}",
        commands.borrow()
    );

    snap.pinned_list.phase = crangram_client::SearchPhase::Failed;
    snap.pinned_list.error = Some("You don't have permission to unpin messages here".into());
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("pinned-list-error").assert_exists();
    assert!(robot.find_by_tag("pinned-list-retry").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::RefreshPinnedMessages { chat: CHAT })),
        "expected RefreshPinnedMessages on retry, got: {:?}",
        commands.borrow()
    );
}
