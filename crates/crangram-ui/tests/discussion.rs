//! Channel and comment actions through the offline chat screen.

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use crangram_client::{
    AppSnapshot, ChatId, ClientCommand, Discussion, DiscussionAction, DiscussionMessage,
    DiscussionStatus, DiscussionTarget, PostComments,
};
use cranpose::prelude::ImeAction;
use support::{SENT, conversation, render};

const THREAD: DiscussionTarget = DiscussionTarget {
    channel_id: 45,
    post_id: Some(1),
};

fn channel() -> AppSnapshot {
    let mut snapshot = conversation();
    snapshot.active_chat = Some(ChatId::Channel(THREAD.channel_id));
    snapshot.has_discussion = true;
    let dialog = &mut snapshot.dialogs[0];
    dialog.id = ChatId::Channel(THREAD.channel_id);
    dialog.is_channel = true;
    dialog.can_post = false;
    dialog.draft = None;
    let post = &mut snapshot.active_messages[0];
    post.outgoing = false;
    post.comments = Some(PostComments {
        group_id: 91,
        count: 0,
    });
    snapshot
}

fn with_comments(status: DiscussionStatus) -> AppSnapshot {
    let mut snapshot = channel();
    snapshot.discussion = Some(Arc::new(Discussion {
        target: THREAD,
        title: "Study group".into(),
        post: Some(SENT.into()),
        messages: vec![DiscussionMessage {
            id: 71,
            author: "Alex".into(),
            text: "Example reply".into(),
            time: "12:05".into(),
            outgoing: false,
        }],
        can_send: true,
        has_more: true,
        sent: 0,
        status,
    }));
    snapshot
}

#[test]
fn header_and_footer_open_different_destinations() {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let mut robot = render(channel(), move |cmd| {
        if let ClientCommand::Discussion(target, DiscussionAction::Open) = cmd {
            sink.borrow_mut().push(target);
        }
    });
    assert!(
        robot.find_by_text("Discuss").click(),
        "{:?}",
        robot.get_all_text()
    );
    assert!(
        robot.find_by_text("Leave a comment").click(),
        "{:?}",
        robot.get_all_text()
    );
    assert_eq!(
        actions.borrow().as_slice(),
        [
            DiscussionTarget {
                post_id: None,
                ..THREAD
            },
            THREAD
        ]
    );
}

#[test]
fn channel_without_discussion_omits_both_actions() {
    let mut snapshot = channel();
    snapshot.has_discussion = false;
    snapshot.active_messages[0].comments = None;
    let mut robot = render(snapshot, |_| {});
    robot.find_by_text(SENT).assert_exists();
    assert!(!robot.find_by_text("Discuss").exists());
    assert!(!robot.find_by_text("Leave a comment").exists());
}

#[test]
fn a_comment_uses_the_thread_and_never_the_channel_composer() {
    let posted = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&posted);
    let mut robot = render(
        with_comments(DiscussionStatus::Ready),
        move |cmd| match cmd {
            ClientCommand::Discussion(target, DiscussionAction::Send(text)) => {
                sink.borrow_mut().push((target, text));
            }
            ClientCommand::SendText { .. } => panic!("comments must not be sent as channel posts"),
            _ => {}
        },
    );
    robot.find_by_text("Example reply").assert_exists();
    assert!(robot.find_by_tag("discussion-input").click());
    assert!(robot.shell_mut().on_paste("A comment"));
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_idle();
    assert_eq!(
        posted.borrow().as_slice(),
        [(THREAD, "A comment".to_owned())]
    );
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("draft").text,
        "A comment"
    );
}

#[test]
fn read_only_discussion_has_no_composer() {
    let mut snapshot = with_comments(DiscussionStatus::Ready);
    Arc::make_mut(snapshot.discussion.as_mut().expect("discussion")).can_send = false;
    let mut robot = render(snapshot, |_| {});
    robot.find_by_text("Example reply").assert_exists();
    assert!(!robot.find_by_tag("discussion-input").exists());
}

#[test]
fn closing_a_thread_leaves_the_channel_open() {
    let closed = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&closed);
    let mut robot = render(
        with_comments(DiscussionStatus::Ready),
        move |cmd| match cmd {
            ClientCommand::Discussion(target, DiscussionAction::Close) => {
                sink.borrow_mut().push(target);
            }
            ClientCommand::OpenChat(None) => panic!("dismissal closed the underlying channel"),
            _ => {}
        },
    );
    robot.find_by_text("Example reply").assert_exists();
    assert!(
        robot
            .shell_mut()
            .on_key_event(&cranpose::prelude::KeyEvent::key_down(
                cranpose::prelude::Key::Escape,
                ""
            ))
    );
    robot.wait_for_motion();
    assert_eq!(closed.borrow().as_slice(), [THREAD]);
}

#[test]
fn retry_and_older_page_keep_the_original_target() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&calls);
    let mut robot = render(
        with_comments(DiscussionStatus::Failed("Unavailable".into())),
        move |cmd| {
            if let ClientCommand::Discussion(target, action) = cmd {
                match action {
                    DiscussionAction::Refresh => sink.borrow_mut().push((target, "refresh")),
                    DiscussionAction::Older => sink.borrow_mut().push((target, "older")),
                    _ => {}
                }
            }
        },
    );
    robot.find_by_text("Unavailable").assert_exists();
    assert!(robot.find_by_text("Refresh").click());
    assert!(robot.find_by_text("Load older").click());
    assert_eq!(
        calls.borrow().as_slice(),
        [(THREAD, "refresh"), (THREAD, "older")]
    );
}
