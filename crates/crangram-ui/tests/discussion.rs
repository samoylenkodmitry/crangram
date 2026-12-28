//! Channel and comment actions through the offline chat screen.

#![cfg(feature = "preview")]

#[path = "support/header_blur.rs"]
mod header_blur;
#[path = "support/selection.rs"]
mod selection;
mod support;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use crangram_client::{
    AppSnapshot, ChatId, ChatMessage, ClientCommand, DeliveryState, Discussion, DiscussionAction,
    DiscussionStatus, DiscussionTarget, MessageAttachment, PostComments,
};
use cranpose::prelude::ImeAction;
use support::{SENT, conversation, render};

const GROUP: i64 = 91;
const THREAD: DiscussionTarget = DiscussionTarget {
    channel_id: 45,
    post_id: Some(1),
};

fn sample_comment(id: i64, author: &str, text: &str, time: &str) -> ChatMessage {
    ChatMessage {
        id,
        sender_id: None,
        sender_name: author.into(),
        outgoing: false,
        text: text.into(),
        entities: Vec::new(),
        date: 1_700_000_000 + id as i32,
        time_label: time.into(),
        edited: false,
        pinned: false,
        protected: false,
        comments: None,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: Vec::new(),
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
    }
}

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
        group_id: GROUP,
        count: 0,
    });
    snapshot
}

fn with_comments(status: DiscussionStatus) -> AppSnapshot {
    let mut snapshot = channel();
    let mut root_post = snapshot.active_messages[0].clone();
    root_post.comments = None;
    snapshot.discussion = Some(Arc::new(Discussion {
        target: THREAD,
        group_chat: Some(ChatId::Channel(GROUP)),
        root_chat: Some(ChatId::Channel(THREAD.channel_id)),
        root_id: Some(32),
        title: "Study group".into(),
        avatar_bytes: None,
        post: Some(SENT.into()),
        root_messages: vec![root_post],
        messages: vec![sample_comment(71, "Alex", "Example reply", "12:05")],
        can_send: true,
        needs_join: false,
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
fn join_to_send_discussion_offers_join_button() {
    let joined = Rc::new(RefCell::new(false));
    let sink = Rc::clone(&joined);
    let mut snapshot = with_comments(DiscussionStatus::Ready);
    let disc = Arc::make_mut(snapshot.discussion.as_mut().expect("discussion"));
    disc.can_send = false;
    disc.needs_join = true;
    let mut robot = render(snapshot, move |cmd| {
        if let ClientCommand::Discussion(target, DiscussionAction::JoinGroup) = cmd
            && target == THREAD
        {
            *sink.borrow_mut() = true;
        }
    });
    assert!(
        robot.find_by_tag("discussion-join-btn").click(),
        "{:?}",
        robot.get_all_text()
    );
    assert!(*joined.borrow());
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
    assert!(robot.find_by_tag("discussion-refresh").click());
    assert!(robot.find_by_text("Load older").click());
    assert_eq!(
        calls.borrow().as_slice(),
        [(THREAD, "refresh"), (THREAD, "older")]
    );
}

#[test]
fn comment_media_cards_render_and_play_files_and_reply() {
    let plays = Rc::new(RefCell::new(Vec::new()));
    let replies = Rc::new(RefCell::new(Vec::new()));
    let play_sink = Rc::clone(&plays);
    let rep_sink = Rc::clone(&replies);

    let mut snapshot = with_comments(DiscussionStatus::Ready);
    let disc = Arc::make_mut(snapshot.discussion.as_mut().expect("discussion"));
    let mut photo_comment = sample_comment(72, "D NeverAsk", "", "11:33");
    photo_comment.attachment = Some(MessageAttachment::Photo {
        bytes: None,
        width: 800,
        height: 600,
        caption: "Diagram".into(),
        downloading: false,
    });
    let mut audio_comment = sample_comment(73, "D NeverAsk", "", "11:37");
    audio_comment.attachment = Some(MessageAttachment::Audio {
        title: "Why_Engineers_Overengineer_a_Traffic_Light.m4a".into(),
        performer: Some("Podcast".into()),
        mime_type: "audio/mp4".into(),
        duration_secs: 185,
        size_bytes: 2_400_000,
        downloaded: false,
        downloading: false,
    });
    disc.messages.push(photo_comment);
    disc.messages.push(audio_comment);

    let mut robot = render(snapshot, move |cmd| match cmd {
        ClientCommand::StreamMedia(stream) => {
            play_sink
                .borrow_mut()
                .push((stream.chat(), stream.message_id()));
        }
        ClientCommand::Discussion(
            target,
            DiscussionAction::SendRich {
                text, reply_to_id, ..
            },
        ) => {
            rep_sink.borrow_mut().push((target, text, reply_to_id));
        }
        _ => {}
    });

    // Real photo attachment & audio card render instead of placeholder "Audio: ..." strings.
    robot.find_by_text("Diagram").assert_exists();
    robot.find_by_text("Photo · 800×600").assert_exists();
    robot
        .find_by_text("Why_Engineers_Overengineer_a_Traffic_Light.m4a")
        .assert_exists();
    robot.find_by_text("Podcast").assert_exists();
    assert!(
        !robot
            .find_by_text("Audio: Why_Engineers_Overengineer_a_Traffic_Light.m4a")
            .exists()
    );

    // A tap on the audio card plays the file of the linked discussion group.
    assert!(
        robot
            .find_by_text("Why_Engineers_Overengineer_a_Traffic_Light.m4a")
            .click()
    );
    robot.wait_for_idle();
    assert_eq!(plays.borrow().as_slice(), [(ChatId::Channel(GROUP), 73)]);

    // Opening actions on a comment and replying routes SendRich with reply_to_id into the thread.
    assert!(robot.find_by_text("12:05").click());
    robot.wait_for_idle();
    assert!(robot.find_by_text("Reply").click());
    robot.wait_for_idle();
    assert!(robot.find_by_tag("discussion-input").click());
    assert!(robot.shell_mut().on_paste("Great point"));
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_idle();
    assert_eq!(
        replies.borrow().as_slice(),
        [(THREAD, "Great point".to_owned(), Some(71))]
    );
}

#[test]
fn discussion_header_opens_group_info_and_hides_scheduling() {
    let opened_info = Rc::new(RefCell::new(Vec::new()));
    let info_sink = Rc::clone(&opened_info);
    let mut robot = render(with_comments(DiscussionStatus::Ready), move |cmd| {
        if let ClientCommand::OpenChatInfo(chat) = cmd {
            info_sink.borrow_mut().push(chat);
        }
    });
    assert!(robot.find_by_text("Study group").click());
    robot.wait_for_idle();
    assert_eq!(opened_info.borrow().as_slice(), [ChatId::Channel(GROUP)]);

    // Scheduling buttons stay hidden inside discussion threads while regular attach options work.
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("composer-pick-date").exists());
    assert!(!robot.find_by_tag("composer-outbox").exists());
    robot.find_by_text("Photo").assert_exists();
}

#[test]
fn moving_selection_from_the_post_to_a_comment_quotes_only_that_comment() {
    let mut snapshot = with_comments(DiscussionStatus::Ready);
    let thread = Arc::make_mut(snapshot.discussion.as_mut().expect("thread"));
    thread.root_messages[0].text = "a message b".into();
    thread.messages[0].text = "a цитата b".into();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&commands);
    let mut robot = render(snapshot, move |cmd| record.borrow_mut().push(cmd));
    selection::hold_message(&mut robot, "a message b");
    selection::hold_message(&mut robot, "a цитата b");
    assert_eq!(
        robot
            .get_all_text()
            .iter()
            .filter(|t| t.as_str() == "Copy")
            .count(),
        1
    );
    assert!(robot.find_by_text("Quote").click());
    robot.wait_for_motion();
    let top = robot
        .find_by_text("Quoting")
        .bounds()
        .expect("quote header");
    let latest = robot
        .find_by_text("12:05")
        .bounds()
        .expect("latest message");
    assert!(
        latest.y + latest.height <= top.y,
        "Latest {latest:?} touches quote {top:?}"
    );
    assert!(!robot.find_by_text("Copy").exists());
    assert!(robot.shell_mut().on_paste("A comment"));
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_idle();
    assert!(commands.borrow().iter().any(|cmd| matches!(cmd, ClientCommand::Discussion(THREAD,DiscussionAction::SendRich{reply_to_id:Some(71),quote:Some(q),text,..}) if q.text()=="цитата" && q.offset()==2 && text=="A comment")));
}

#[test]
fn the_comment_header_keeps_the_frost_under_the_refresh_control() {
    for insets in header_blur::insets() {
        let mut robot = support::render_with_insets(
            with_comments(DiscussionStatus::Ready),
            crangram_ui::PreviewCommands::new(|_| {}),
            None,
            insets,
        );
        header_blur::check_header(&mut robot, "discussion-refresh", insets.top);
    }
}
