//! Headless UI tests for forum topic management controls (`G01`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    AppSnapshot, ChatId, ClientCommand, ForumManageState, ForumTopicSummary,
    GeneralTopicVisibility, PinnedTopicMove, TOPIC_ICON_COLORS, TopicClosedState, TopicHistory,
    TopicPinAction,
};
use crangram_ui::PreviewCommands;
use support::{conversation, render, render_commands};

const FORUM: ChatId = ChatId::Channel(700);

fn topic(id: i32, title: &str, pinned: bool, closed: bool) -> ForumTopicSummary {
    ForumTopicSummary {
        mute_override: Default::default(),
        snooze_until: None,
        unread_mentions_count: Default::default(),
        unread_reactions_count: Default::default(),
        muted: false,
        draft: None,
        id,
        title: title.into(),
        top_message: 90,
        unread_count: 0,
        pinned,
        closed,
        read_max_id: 90,
        colour: TOPIC_ICON_COLORS[0].cast_unsigned(),
        preview: format!("Alice: latest in {title}"),
        time_label: "12:15".into(),
    }
}

fn forum_snapshot() -> AppSnapshot {
    let mut snap = conversation();
    snap.dialogs[0].id = FORUM;
    snap.dialogs[0].title = "Rust Forum".into();
    snap.active_chat = Some(FORUM);
    snap.forum_topics = vec![
        topic(TopicHistory::GENERAL, "General", true, false),
        topic(42, "Releases", true, false),
        topic(61, "Support", false, false),
    ];
    snap
}

#[test]
fn new_topic_modal_validates_empty_title_picks_color_and_dispatches_create() {
    let snap = forum_snapshot();
    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let log = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| log.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("forum-new-topic-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("forum-topic-editor").assert_exists();

    // Empty title displays validation error without dispatching CreateForumTopic.
    assert!(robot.find_by_tag("forum-topic-editor-submit").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("forum-topic-editor-error")
        .assert_exists();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::CreateForumTopic(_)))
    );

    // Select icon color #2, type title, and submit.
    assert!(robot.find_by_tag("forum-topic-color-2").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("forum-topic-title-input").click());
    assert!(robot.shell_mut().on_paste("Design Review"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("forum-topic-editor-submit").click());
    robot.wait_for_motion();

    let created = sent.borrow().iter().find_map(|cmd| match cmd {
        ClientCommand::CreateForumTopic(draft) => Some(draft.clone()),
        _ => None,
    });
    let draft = created.expect("CreateForumTopic dispatched");
    assert_eq!(draft.chat, FORUM);
    assert_eq!(draft.title, "Design Review");
    assert_eq!(draft.icon_color, Some(TOPIC_ICON_COLORS[2]));
}

#[test]
fn topic_context_menu_supports_pin_reorder_close_hide_restore_general_and_confirmed_delete() {
    let snap = forum_snapshot();
    let server = MutableStateFlow::new(snap.clone());
    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let log = Rc::clone(&sent);
    let mut robot = render_commands(
        snap,
        PreviewCommands::new(move |cmd| log.borrow_mut().push(cmd))
            .with_snapshots(server.as_state_flow()),
        None,
    );
    robot
        .shell_mut()
        .set_pointer_source(cranpose::prelude::PointerSource::Touch);

    // Move pinned topic 42 up.
    assert!(robot.find_by_tag("forum-topic-42").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Move pinned up").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::MovePinnedForumTopic {
            chat: FORUM,
            topic_id: 42,
            direction: PinnedTopicMove::Up,
        }
    )));

    // Pin non-pinned topic 61 and close it.
    assert!(robot.find_by_tag("forum-topic-61").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Pin topic").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::PinForumTopic {
            chat: FORUM,
            topic_id: 61,
            action: TopicPinAction::Pin,
        }
    )));

    assert!(robot.find_by_tag("forum-topic-61").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Close topic").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditForumTopic(draft)
            if draft.chat == FORUM
                && draft.topic_id == 61
                && draft.closed == Some(TopicClosedState::Close)
    )));

    // Delete topic requires confirmation: cancel leaves no DeleteForumTopic, confirm sends it.
    assert!(robot.find_by_tag("forum-topic-61").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Delete topic").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("forum-delete-confirm-dialog")
        .assert_exists();
    assert!(robot.find_by_tag("forum-delete-cancel-btn").click());
    robot.wait_for_motion();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteForumTopic { .. }))
    );

    assert!(robot.find_by_tag("forum-topic-61").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Delete topic").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("forum-delete-confirm-btn").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteForumTopic {
            chat: FORUM,
            topic_id: 61,
        }
    )));

    // Hide General from its row menu, then restore it from the floating Restore General pill.
    assert!(robot.find_by_tag("forum-topic-1").long_press());
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Delete topic").exists());
    assert!(robot.find_by_text("Hide General").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditForumTopic(draft)
            if draft.chat == FORUM
                && draft.topic_id == TopicHistory::GENERAL
                && draft.hidden == Some(GeneralTopicVisibility::Hide)
    )));

    let mut hidden_snap = server.value();
    hidden_snap
        .forum_topics
        .retain(|t| t.id != TopicHistory::GENERAL);
    hidden_snap.forum_manage = ForumManageState {
        busy: false,
        general_hidden: true,
        posting_restriction: Some("General is hidden."),
        status_message: Some("General topic hidden.".into()),
        error: None,
    };
    server.set(hidden_snap);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("forum-restore-general-btn").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditForumTopic(draft)
            if draft.chat == FORUM
                && draft.topic_id == TopicHistory::GENERAL
                && draft.hidden == Some(GeneralTopicVisibility::Restore)
    )));
}
