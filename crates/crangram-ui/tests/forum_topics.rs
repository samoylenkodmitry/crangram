//! A forum opens on the list of its topics.

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{AppSnapshot, ChatId, ClientCommand, ForumTopicSummary};
use crangram_ui::PreviewCommands;
use support::{Robot, SENT, conversation, render, render_commands};

const FORUM: ChatId = ChatId::Channel(700);

fn topic(id: i32, title: &str) -> ForumTopicSummary {
    ForumTopicSummary {
        draft: None,
        id,
        title: title.into(),
        top_message: 90,
        unread_count: 0,
        pinned: false,
        closed: false,
        read_max_id: 90,
        colour: 0x6F_B9_F0,
        preview: format!("Alice: last in {title}"),
        time_label: "12:05".into(),
    }
}

fn forum() -> AppSnapshot {
    let mut snapshot = conversation();
    snapshot.dialogs[0].id = FORUM;
    snapshot.dialogs[0].title = "Rust forum".into();
    snapshot.active_chat = Some(FORUM);
    snapshot.forum_topics = vec![
        topic(1, "General"),
        topic(42, "Releases"),
        topic(61, "Questions"),
    ];
    snapshot
}

struct Forum {
    robot: Robot,
    server: MutableStateFlow<AppSnapshot>,
    sent: Rc<RefCell<Vec<ClientCommand>>>,
}

// A forum whose server opens the topic that the client asks for.
fn open(snapshot: AppSnapshot) -> Forum {
    let server = MutableStateFlow::new(snapshot.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let (replies, log) = (server.clone(), Rc::clone(&sent));
    let commands = PreviewCommands::new(move |command| {
        if let ClientCommand::SelectForumTopic { topic_id, .. } = command {
            let mut state = replies.value();
            state.active_forum_topic_id = topic_id;
            replies.set(state);
        }
        log.borrow_mut().push(command);
    })
    .with_snapshots(server.as_state_flow());
    let robot = render_commands(snapshot, commands, None);
    Forum {
        robot,
        server,
        sent,
    }
}

impl Forum {
    fn tap(&mut self, tag: &str) {
        assert!(self.robot.find_by_tag(tag).click(), "{tag}");
        self.robot.wait_for_motion();
    }

    fn shows_topics(&mut self) -> bool {
        self.robot.find_by_tag("forum-topics").exists()
    }
}

#[test]
fn the_topics_lie_one_under_another_with_their_last_messages() {
    let mut robot = render(forum(), |_| {});
    let mut row = |tag: &str| {
        let bounds = robot.find_by_tag(tag).bounds();
        bounds.unwrap_or_else(|| panic!("no {tag}"))
    };
    let rows = ["all", "1", "42", "61"].map(|id| row(&format!("forum-topic-{id}")));
    for pair in rows.windows(2) {
        assert!((pair[0].x - pair[1].x).abs() < 0.5, "one column");
        assert!(pair[1].y >= pair[0].y + pair[0].height, "one under another");
    }
    assert!(rows[0].width > 440.0, "a row fills the screen");
    robot
        .find_by_text("Alice: last in Releases")
        .assert_exists();
    assert!(!robot.find_by_tag("composer").exists());
}

#[test]
fn a_topic_opens_with_its_name_in_the_header_and_back_returns_to_the_topics() {
    let mut forum = open(forum());
    forum.tap("forum-topic-42");
    assert!(!forum.shows_topics());
    forum.robot.find_by_text("Releases").assert_exists();
    forum.robot.find_by_text("Rust forum").assert_exists();
    forum.robot.find_by_text(SENT).assert_exists();
    forum.tap("chat-back");
    assert!(forum.shows_topics());
    let sent = forum.sent.borrow();
    assert!(sent.iter().any(|command| matches!(
        command,
        ClientCommand::SelectForumTopic {
            chat: FORUM,
            topic_id: Some(42),
        }
    )));
    assert!(
        sent.iter()
            .any(|command| matches!(command, ClientCommand::RefreshForumTopics(FORUM)))
    );
}

#[test]
fn the_messages_of_every_topic_open_from_the_first_row() {
    let mut forum = open(forum());
    forum.tap("forum-topic-all");
    assert!(!forum.shows_topics());
    forum.robot.find_by_text("All messages").assert_exists();
}

#[test]
fn a_link_to_a_topic_or_to_a_message_opens_the_messages() {
    let mut linked = forum();
    linked.active_forum_topic_id = Some(42);
    assert!(!open(linked).shows_topics());

    let mut forum = open(forum());
    let mut state = forum.server.value();
    state.jump_target_message_id = Some(1);
    forum.server.set(state);
    forum.robot.wait_for_motion();
    assert!(!forum.shows_topics());
}
