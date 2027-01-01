//! Channel and comment actions through the offline chat screen.

#![cfg(feature = "preview")]

#[path = "support/header_blur.rs"]
mod header_blur;
#[cfg(feature = "video")]
#[path = "support/ready_player.rs"]
mod ready_player;
#[path = "support/selection.rs"]
mod selection;
mod support;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use coroflow::MutableStateFlow;
use crangram_client::{
    AppSnapshot, ChatId, ChatMessage, ClientCommand, DeliveryState, Discussion, DiscussionAction,
    DiscussionStatus, DiscussionTarget, MessageAttachment, PostComments, Posting,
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
        fact_check: None,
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
        total: 2,
        has_older: true,
        has_newer: false,
        posting: Posting::Allowed,
        search: None,
        search_focus: None,
        sent: 0,
        status,
    }));
    snapshot
}

#[test]
fn original_post_navigation_belongs_only_to_a_post_thread() {
    for target in [
        THREAD,
        DiscussionTarget {
            post_id: None,
            ..THREAD
        },
    ] {
        let mut snap = with_comments(DiscussionStatus::Ready);
        let view = Arc::make_mut(snap.discussion.as_mut().expect("thread"));
        view.target = target;
        let opened = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&opened);
        let mut robot = render(snap, move |cmd| {
            if let ClientCommand::Discussion(chat, DiscussionAction::ShowOriginalPost) = cmd {
                sink.borrow_mut().push(chat);
            }
        });
        if target == THREAD {
            assert!(robot.find_by_tag("discussion-original-post").click());
            robot.wait_for_idle();
            assert_eq!(opened.borrow().as_slice(), [THREAD]);
        } else {
            assert!(!robot.find_by_tag("discussion-original-post").exists());
        }
    }
}

#[test]
fn a_narrow_post_keeps_the_time_and_comments_action_legible_with_a_long_signature() {
    let mut snapshot = channel();
    let post = &mut snapshot.active_messages[0];
    post.text = "The next reading group meeting is on Saturday.".into();
    post.post_author = Some("Reading group coordinator".into());
    post.time_label = "18:41".into();
    post.edited = true;
    post.views = Some(175_001);
    let opened = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&opened);
    let mut robot = render(snapshot, move |cmd| {
        if let ClientCommand::Discussion(target, DiscussionAction::Open) = cmd {
            log.borrow_mut().push(target);
        }
    });
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    let comment = robot
        .find_by_text("Leave a comment")
        .bounds()
        .expect("comments");
    let time = robot.find_by_text("18:41").bounds().expect("time");
    let author = robot
        .find_by_text("Reading group coordinator")
        .bounds()
        .expect("author");
    assert!(
        time.width > 0.0 && time.x + time.width <= 320.0,
        "time {time:?}"
    );
    assert!(
        time.y >= comment.y + comment.height,
        "time {time:?} comments {comment:?}"
    );
    assert!(author.height <= comment.height, "signature {author:?}");
    assert!(robot.find_by_text("Leave a comment").click());
    robot.wait_for_idle();
    assert_eq!(opened.borrow().as_slice(), &[THREAD]);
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
fn a_link_in_a_comment_only_uses_the_preview_from_that_post() {
    use crangram_client::{CardContent, ComposerCard, PageSummary, PreviewTarget};
    const URL: &str = "https://reading.example/guide";
    let snapshot = with_comments(DiscussionStatus::Ready);
    let updates = MutableStateFlow::new(snapshot.clone());
    let lookups = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&lookups);
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::PreviewLink {
            target,
            url: Some(url),
        } = cmd
        {
            assert_eq!(url, URL);
            sink.borrow_mut().push(target);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snapshot, commands, Some(Rc::clone(&time)));
    assert!(robot.find_by_tag("discussion-input").click());
    assert!(robot.shell_mut().on_paste(URL));
    robot.wait_for_motion();
    time.advance_until_idle();
    assert_eq!(*lookups.borrow(), [PreviewTarget::Discussion(THREAD)]);
    for target in [
        DiscussionTarget {
            post_id: Some(2),
            ..THREAD
        },
        THREAD,
    ] {
        let mut next = updates.value();
        next.composer_card = Some(ComposerCard {
            target: PreviewTarget::Discussion(target),
            url: URL.into(),
            content: CardContent::Ready(PageSummary {
                site: None,
                title: Some("Field guide".into()),
                description: None,
                thumbnail: None,
                large_media: false,
            }),
        });
        updates.set(next);
        time.advance_until_idle();
        robot.wait_for_motion();
        assert_eq!(robot.find_by_text("Field guide").exists(), target == THREAD);
    }
}

#[test]
fn comment_completion_keeps_the_keyboard_until_a_press_in_the_thread() {
    let mut robot = render(with_comments(DiscussionStatus::Ready), |_| {});
    assert!(robot.find_by_tag("discussion-input").click());
    assert!(robot.shell_mut().on_paste(":wave"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-suggest-0").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Hello"));
    robot.wait_for_idle();
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("comment").text,
        "👋 Hello"
    );
    assert!(robot.find_by_text("Example reply").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().ime_editor_state().is_none());
}

#[test]
fn read_only_discussion_has_no_composer() {
    let mut snapshot = with_comments(DiscussionStatus::Ready);
    Arc::make_mut(snapshot.discussion.as_mut().expect("discussion")).posting = Posting::Closed;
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
    disc.posting = Posting::AfterJoining;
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

fn audio_comment(title: &str) -> ChatMessage {
    let mut audio_comment = sample_comment(73, "Alex", "", "11:37");
    audio_comment.attachment = Some(MessageAttachment::Audio {
        title: title.into(),
        performer: Some("Podcast".into()),
        mime_type: "audio/mp4".into(),
        duration_secs: 185,
        size_bytes: 2_400_000,
        downloaded: false,
        downloading: false,
    });
    audio_comment
}

#[test]
fn the_audio_bar_returns_to_the_playing_comment_without_leaving_the_thread() {
    #[cfg(feature = "video")]
    ready_player::install();
    let mut snap = with_comments(DiscussionStatus::Ready);
    let view = thread(&mut snap);
    view.has_older = false;
    view.messages = vec![audio_comment("Island")];
    view.messages.extend(page(74..96));
    view.total = view.messages.len();
    let (mut robot, _, actions) = live(&snap);
    assert!(robot.find_by_text("Island").click());
    robot.wait_for_motion();
    let list = robot
        .find_by_tag("discussion-pane")
        .bounds()
        .expect("comments");
    let x = list.x + list.width / 2.0;
    robot.drag(
        x,
        list.y + list.height * 0.8,
        x,
        list.y + list.height * 0.25,
    );
    robot.wait_for_motion();
    assert!(top_now(&mut robot, "Island").is_none_or(|y| y < list.y));
    #[cfg(feature = "video")]
    assert!(robot.find_by_text("Island — Podcast").click());
    #[cfg(not(feature = "video"))]
    assert!(robot.find_by_tag("global-audio-bar-title").click());
    robot.wait_for_motion();
    let y = top_now(&mut robot, "Island").expect("playing comment");
    assert!(
        y >= list.y && y < list.y + list.height,
        "comment at {y} outside {list:?}"
    );
    robot.find_by_tag("discussion-input").assert_exists();
    assert!(
        !actions
            .borrow()
            .iter()
            .any(|action| matches!(action, DiscussionAction::Close))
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
        still: crangram_client::PhotoStill::Preview,
        spoiler: false,
    });
    let audio_comment = audio_comment("Why_Engineers_Overengineer_a_Traffic_Light.m4a");
    disc.messages.push(photo_comment);
    disc.messages.push(audio_comment);

    let mut robot = render(snapshot, move |cmd| match cmd {
        ClientCommand::PlayQueueTrack { stream, .. } => {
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
fn a_rejected_comment_keeps_the_quote_and_a_late_receipt_keeps_new_text() {
    let mut snapshot = with_comments(DiscussionStatus::Ready);
    thread(&mut snapshot).messages[0].text = "a цитата b".into();
    let (mut robot, updates, actions) = live(&snapshot);
    selection::hold_message(&mut robot, "a цитата b");
    assert!(robot.find_by_text("Quote").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("My reply"));
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    thread(&mut snapshot).status = DiscussionStatus::Failed("Please retry".into());
    updates.set(snapshot.clone());
    robot.wait_for_idle();
    robot.find_by_text("Quoting").assert_exists();
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("draft").text,
        "My reply"
    );
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    assert_eq!(actions.borrow().iter().filter(|a| matches!(a,
        DiscussionAction::SendRich { reply_to_id: Some(71), quote: Some(q), .. } if q.text() == "цитата"
    )).count(), 2);
    assert!(robot.shell_mut().on_paste(" updated"));
    thread(&mut snapshot).sent += 1;
    thread(&mut snapshot).status = DiscussionStatus::Ready;
    updates.set(snapshot);
    robot.wait_for_idle();
    robot.find_by_text("Quoting").assert_exists();
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("draft").text,
        "My reply updated"
    );
}

#[test]
fn the_comment_header_leaves_a_short_thread_sharp() {
    for insets in header_blur::insets() {
        let mut robot = support::render_with_insets(
            with_comments(DiscussionStatus::Ready),
            crangram_ui::PreviewCommands::new(|_| {}),
            None,
            insets,
        );
        header_blur::check_header(&mut robot, None, insets.top);
    }
}

const FRAME: u64 = 16_666_667;
const POST: &str = "The post of the day";

fn opening() -> AppSnapshot {
    let mut snapshot = with_comments(DiscussionStatus::Loading);
    let view = Arc::make_mut(snapshot.discussion.as_mut().expect("a thread"));
    view.root_messages[0].text = POST.into();
    view.root_id = None;
    view.messages.clear();
    view.total = 30;
    view.has_older = false;
    view.posting = Posting::Unknown;
    snapshot
}

fn thread(snapshot: &mut AppSnapshot) -> &mut Discussion {
    Arc::make_mut(snapshot.discussion.as_mut().expect("a thread"))
}

fn page(ids: std::ops::Range<i64>) -> Vec<ChatMessage> {
    ids.map(|id| sample_comment(id, "Alex", &format!("Comment {id}"), "12:05"))
        .collect()
}

type Actions = Rc<RefCell<Vec<DiscussionAction>>>;

/// Opens the thread of `snapshot` over its channel, as a tap on the comments does.
fn live(snapshot: &AppSnapshot) -> (support::Robot, MutableStateFlow<AppSnapshot>, Actions) {
    let mut before = snapshot.clone();
    before.discussion = None;
    let updates = MutableStateFlow::new(before.clone());
    let actions = Actions::default();
    let sink = Rc::clone(&actions);
    let commands = crangram_ui::PreviewCommands::new(move |command| {
        if let ClientCommand::Discussion(_, action) = command {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(before, commands, None);
    updates.set(snapshot.clone());
    settle(&mut robot);
    (robot, updates, actions)
}

// The ring of a page that loads never rests, so the time for the other motion is counted.
fn settle(robot: &mut support::Robot) {
    for _ in 0..60 {
        robot.advance_time(FRAME);
    }
}

// One look at the screen: a finder lets time pass before it looks.
fn top_now(robot: &mut support::Robot, text: &str) -> Option<f32> {
    robot
        .get_all_rects()
        .iter()
        .find(|(_, label)| label.as_deref() == Some(text))
        .map(|(rect, _)| rect.y)
}

#[test]
fn the_post_holds_still_while_its_comments_load() {
    let mut snapshot = opening();
    let (mut robot, updates, _) = live(&snapshot);
    let rest = top_now(&mut robot, POST).expect("the post");
    let input = robot.find_by_tag("discussion-input").bounds();
    let input = input.expect("the input is here from the start").y;
    let mut arrive = |robot: &mut support::Robot, step: &str, change: fn(&mut Discussion)| {
        change(thread(&mut snapshot));
        updates.set(snapshot.clone());
        for frame in 0..20 {
            robot.advance_time(FRAME);
            let now = top_now(robot, POST).expect("the post stays on screen");
            assert!(
                (now - rest).abs() < 0.5,
                "{step}, frame {frame}: the post jumped from {rest} to {now}"
            );
        }
        let now = robot.find_by_tag("discussion-input").bounds();
        assert_eq!(now.expect("the input").y, input, "{step}: the input moved");
    };
    arrive(&mut robot, "the group answers", |view| {
        view.root_id = Some(32);
        view.posting = Posting::Allowed;
    });
    arrive(&mut robot, "the comments come", |view| {
        view.messages = page(100..130);
        view.status = DiscussionStatus::Ready;
    });
    let comment = top_now(&mut robot, "Comment 100").expect("the first comment");
    assert!(comment > rest, "comments follow below the post");
}

#[test]
fn a_page_slides_in_and_stays_until_it_has_left() {
    let mut snapshot = channel();
    let (mut robot, updates, _) = live(&snapshot);
    snapshot.discussion = opening().discussion;
    updates.set(snapshot.clone());
    robot.advance_time(FRAME);
    robot.advance_time(FRAME);
    let x = |robot: &mut support::Robot| {
        let rects = robot.get_all_rects();
        let post = rects.iter().find(|(_, text)| text.as_deref() == Some(POST));
        post.map(|(rect, _)| rect.x)
    };
    let start = x(&mut robot).expect("the page is on its way");
    settle(&mut robot);
    let rest = x(&mut robot).expect("the page is open");
    assert!(start > rest + 4.0, "the page came from {start} to {rest}");

    snapshot.discussion = None;
    updates.set(snapshot);
    robot.advance_time(FRAME);
    robot.advance_time(FRAME);
    assert!(x(&mut robot).is_some(), "the page left at once");
    settle(&mut robot);
    assert!(x(&mut robot).is_none(), "the page is still here");
}

#[test]
fn a_draft_survives_the_answer_that_names_the_group() {
    let mut snapshot = opening();
    let view = thread(&mut snapshot);
    view.target.post_id = None;
    view.group_chat = None;
    let (mut robot, updates, _) = live(&snapshot);
    assert!(robot.find_by_tag("discussion-input").click());
    assert!(robot.shell_mut().on_paste("Written early"));
    robot.wait_for_idle();
    let view = thread(&mut snapshot);
    view.group_chat = Some(ChatId::Channel(GROUP));
    view.posting = Posting::Allowed;
    view.status = DiscussionStatus::Ready;
    updates.set(snapshot);
    settle(&mut robot);
    let draft = robot.shell_mut().ime_editor_state().expect("the draft");
    assert_eq!(draft.text, "Written early");
}

#[test]
fn a_long_thread_loads_on_while_it_is_read() {
    let mut snapshot = opening();
    let view = thread(&mut snapshot);
    view.messages = page(100..140);
    view.total = 90;
    view.has_newer = true;
    view.posting = Posting::Allowed;
    view.status = DiscussionStatus::Ready;
    let (mut robot, updates, actions) = live(&snapshot);
    assert!(actions.borrow().is_empty(), "{:?}", actions.borrow());

    let asked = |actions: &Actions, kind: fn(&DiscussionAction) -> bool| {
        actions
            .borrow()
            .iter()
            .filter(|action| kind(action))
            .count()
    };
    let is_newer = |action: &DiscussionAction| matches!(action, DiscussionAction::Newer);
    for _ in 0..12 {
        robot.drag(240.0, 640.0, 240.0, 120.0);
        settle(&mut robot);
    }
    assert_eq!(asked(&actions, is_newer), 1, "one page at a time");

    // The next page comes in below. The reader stays where they are.
    let last = top_now(&mut robot, "Comment 139").expect("the end of the page");
    let view = thread(&mut snapshot);
    view.messages.extend(page(140..180));
    updates.set(snapshot.clone());
    settle(&mut robot);
    let now = top_now(&mut robot, "Comment 139").expect("the comment is still on screen");
    assert!((now - last).abs() < 0.5, "it moved from {last} to {now}");
}

fn reply_to(rows: &mut [ChatMessage], from: i64, to: i64) {
    let row = rows.iter_mut().find(|m| m.id == from).expect("source");
    row.reply_to_id = Some(to);
    row.reply_preview = Some(format!("Excerpt {to}").into());
}

fn follow(robot: &mut support::Robot, id: i64) -> f32 {
    let excerpt = format!("Excerpt {id}");
    let y = robot.find_by_text(&excerpt).bounds().expect("excerpt").y;
    assert!(robot.find_by_text(&excerpt).click());
    robot.wait_for_motion();
    robot.find_by_text(&format!("Comment {id}")).assert_exists();
    y
}

fn return_to_excerpt(robot: &mut support::Robot, id: i64, y: f32) {
    assert!(robot.find_by_tag("scroll-to-newest").click());
    robot.wait_for_motion();
    let label = format!("Excerpt {id}");
    let now = robot
        .find_by_text(&label)
        .bounds()
        .expect("back at the reply");
    assert!((now.y - y).abs() < 1.0, "{label} moved from {y} to {now:?}");
}

#[test]
fn reply_trail_tracks_nested_quotes_across_incoming_messages() {
    let mut snapshot = conversation();
    snapshot.active_messages = page(1..61);
    reply_to(&mut snapshot.active_messages, 58, 36);
    reply_to(&mut snapshot.active_messages, 36, 14);
    let updates = MutableStateFlow::new(snapshot.clone());
    let commands =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snapshot.clone(), commands, None);
    let source = follow(&mut robot, 36);
    let middle = follow(&mut robot, 14);
    snapshot.active_messages.extend(page(61..65));
    updates.set(snapshot);
    robot.wait_for_motion();
    return_to_excerpt(&mut robot, 14, middle);
    return_to_excerpt(&mut robot, 36, source);
    assert!(robot.find_by_tag("scroll-to-newest").click());
    robot.wait_for_motion();
    robot.find_by_text("Comment 64").assert_exists();
}

#[test]
fn reply_trail_skips_a_deleted_stop_without_losing_the_earlier_one() {
    let mut snapshot = conversation();
    snapshot.active_messages = page(1..61);
    reply_to(&mut snapshot.active_messages, 58, 36);
    reply_to(&mut snapshot.active_messages, 36, 14);
    let updates = MutableStateFlow::new(snapshot.clone());
    let commands =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snapshot.clone(), commands, None);
    let source = follow(&mut robot, 36);
    follow(&mut robot, 14);
    snapshot.active_messages.retain(|row| row.id != 36);
    updates.set(snapshot);
    robot.wait_for_motion();
    return_to_excerpt(&mut robot, 36, source);
    assert!(!robot.find_by_tag("scroll-to-newest").exists());
}

#[test]
fn reply_trail_restores_the_scroll_offset_after_the_client_fetches_history() {
    let mut snapshot = conversation();
    snapshot.active_messages = page(80..121);
    reply_to(&mut snapshot.active_messages, 112, 48);
    let updates = MutableStateFlow::new(snapshot.clone());
    let requests = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&requests);
    let commands =
        crangram_ui::PreviewCommands::new(move |command| sink.borrow_mut().push(command))
            .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snapshot.clone(), commands, None);
    let excerpt = "Excerpt 48";
    let before = robot.find_by_text(excerpt).bounds().expect("reply");
    robot.drag(320.0, before.y, 320.0, before.y + 36.0);
    robot.wait_for_motion();
    let source = robot
        .find_by_text(excerpt)
        .bounds()
        .expect("scrolled reply");
    assert!(source.y > before.y);
    assert!(robot.find_by_text(excerpt).click());
    robot.wait_for_motion();
    assert!(requests.borrow().iter().any(|command| matches!(
        command,
        ClientCommand::JumpToMessage {
            chat: support::CHAT,
            message_id: 48
        }
    )));
    snapshot.active_messages.splice(..0, page(30..80));
    snapshot.jump_target_message_id = Some(48);
    updates.set(snapshot);
    robot.wait_for_motion();
    robot.find_by_text("Comment 48").assert_exists();
    assert!(requests.borrow().iter().any(|command| matches!(
        command,
        ClientCommand::AcknowledgeJump {
            chat: support::CHAT,
            message_id: 48
        }
    )));
    return_to_excerpt(&mut robot, 48, source.y);
}

#[test]
fn reply_trail_restores_the_post_end_of_a_downward_comment_list() {
    let mut snapshot = opening();
    let view = thread(&mut snapshot);
    view.messages = page(100..160);
    view.total = 60;
    view.status = DiscussionStatus::Ready;
    reply_to(&mut view.messages, 102, 128);
    reply_to(&mut view.messages, 128, 150);
    let (mut robot, _, actions) = live(&snapshot);
    let source = follow(&mut robot, 128);
    let middle = follow(&mut robot, 150);
    return_to_excerpt(&mut robot, 150, middle);
    return_to_excerpt(&mut robot, 128, source);
    assert!(actions.borrow().is_empty());
}

#[test]
fn the_arrow_brings_the_newest_page_and_goes_to_its_end() {
    let mut snapshot = opening();
    let view = thread(&mut snapshot);
    view.messages = page(100..140);
    view.total = 200;
    view.has_newer = true;
    view.posting = Posting::Allowed;
    view.status = DiscussionStatus::Ready;
    let (mut robot, updates, actions) = live(&snapshot);
    assert!(robot.find_by_tag("scroll-to-newest").click());
    settle(&mut robot);
    assert!(
        matches!(actions.borrow().as_slice(), [DiscussionAction::Latest]),
        "{:?}",
        actions.borrow()
    );
    let view = thread(&mut snapshot);
    view.messages = page(260..300);
    (view.has_older, view.has_newer) = (true, false);
    updates.set(snapshot);
    robot.wait_for_motion();
    assert!(top_now(&mut robot, "Comment 299").is_some(), "the end");
    assert!(top_now(&mut robot, "Comment 100").is_none());
    assert_eq!(actions.borrow().len(), 1, "{:?}", actions.borrow());
}

#[test]
fn comment_and_channel_post_with_the_same_id_keep_their_own_permissions() {
    let mut snap = with_comments(DiscussionStatus::Ready);
    let thread = Arc::make_mut(snap.discussion.as_mut().expect("thread"));
    thread.root_messages[0].time_label = "12:03".into();
    thread.messages[0].id = thread.root_messages[0].id;
    thread.root_messages[0].protected = true;
    let mut robot = render(snap, |_| {});
    assert!(robot.find_by_text("12:03").click());
    robot.wait_for_motion();
    robot.find_by_tag("action-preview").assert_exists();
    assert!(!robot.find_by_text("Copy").exists());
    assert!(!robot.find_by_text("Forward").exists());
    assert!(robot.find_by_text("Select").click());
    robot.wait_for_motion();
    robot.find_by_tag("selection-bar").assert_exists();
    assert!(!robot.find_by_tag("selection-copy").exists());
    assert!(!robot.find_by_tag("selection-forward").exists());
    assert!(!robot.find_by_tag("selection-delete").exists());
}

#[test]
fn search_comments_keeps_the_channel_query_and_draft_separate() {
    use coroflow::TestScheduler;
    use crangram_client::model::InChatSearchState;
    let mut snap = with_comments(DiscussionStatus::Ready);
    let time = Rc::new(TestScheduler::new());
    let updates = MutableStateFlow::new(snap.clone());
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let commands = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, Some(Rc::clone(&time)));
    assert!(robot.find_by_tag("discussion-input").click());
    assert!(robot.shell_mut().on_paste("Draft comment"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("discussion-search").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("search-calendar").exists());
    assert!(!robot.find_by_tag("discussion-input").exists());
    assert!(robot.find_by_tag("in-chat-search-input").click());
    assert!(robot.shell_mut().on_paste("reply"));
    time.run_current();
    robot.wait_for_motion();
    assert!(!actions.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::Discussion(_, DiscussionAction::Search(_))
    )));
    time.advance_until_idle();
    robot.wait_for_motion();
    assert!(actions.borrow().iter().any(|cmd| matches!(cmd, ClientCommand::Discussion(THREAD, DiscussionAction::Search(query)) if query.text=="reply")));
    let view = thread(&mut snap);
    view.search = Some(InChatSearchState::filtered(
        "reply".into(),
        &view.messages,
        None,
    ));
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("search-results-scrollbar").exists());
    robot.find_by_tag("comment-search-status").assert_exists();
    assert!(!robot.find_by_tag("search-filters").exists());
    assert!(robot.find_by_tag("search-hit-71").click());
    time.run_current();
    assert!(actions.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::Discussion(THREAD, DiscussionAction::ShowMatch(71))
    )));
    thread(&mut snap).search_focus = Some(71);
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    time.advance_until_idle();
    robot.wait_for_motion();
    robot.find_by_tag("discussion-search").assert_exists();
    assert!(robot.find_by_tag("discussion-input").click());
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("draft").text,
        "Draft comment"
    );
    assert!(actions.borrow().iter().any(|cmd| matches!(cmd, ClientCommand::Discussion(THREAD, DiscussionAction::Search(query)) if query.is_empty())));
    assert!(!actions.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SearchChatMessages { .. }
            | ClientCommand::JumpToMessage { .. }
            | ClientCommand::Discussion(_, DiscussionAction::Close)
    )));
}

fn comment_for_external_quote() -> AppSnapshot {
    let mut snapshot = with_comments(DiscussionStatus::Ready);
    let thread = Arc::make_mut(snapshot.discussion.as_mut().expect("thread"));
    thread.messages[0].text = "a цитата b".into();
    let mut target = snapshot.dialogs[0].clone();
    target.id = ChatId::User(88);
    target.title = "Reading circle".into();
    target.is_channel = false;
    target.can_post = true;
    snapshot.dialogs.push(target);
    snapshot
}

#[test]
fn a_selected_comment_opens_the_destination_composer_without_sending() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&commands);
    let mut robot = render(comment_for_external_quote(), move |cmd| {
        if matches!(
            cmd,
            ClientCommand::ComposeQuotedReply { .. }
                | ClientCommand::ReplyInChat { .. }
                | ClientCommand::SendText { .. }
        ) {
            record.borrow_mut().push(cmd);
        }
    });
    selection::hold_message(&mut robot, "a цитата b");
    assert!(robot.find_by_text("Reply in…").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Reading circle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("compose-quote").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("quote-dialog").exists());
    let log = commands.borrow();
    let [
        ClientCommand::ComposeQuotedReply {
            destination,
            selection,
        },
    ] = log.as_slice()
    else {
        panic!("one composer request")
    };
    assert_eq!(*destination, ChatId::User(88));
    assert_eq!(selection.source, ChatId::Channel(GROUP));
    assert_eq!(selection.message_id, 71);
    assert_eq!(selection.excerpt.text(), "цитата");
}

#[test]
fn external_replies_use_the_actual_comment_instead_of_the_post_or_thread_root() {
    let snapshot = comment_for_external_quote();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&commands);
    let mut robot = render(snapshot, move |cmd| {
        if let ClientCommand::ReplyInChat {
            destination,
            selection,
            response,
        } = cmd
        {
            record.borrow_mut().push((destination, selection, response));
        }
    });
    selection::hold_message(&mut robot, "a цитата b");
    assert!(robot.find_by_text("Reply in…").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Reading circle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("quote-response").click());
    assert!(robot.shell_mut().on_paste("Reply"));
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("quote-dialog").exists());
    let log = commands.borrow();
    let [(destination, selection, response)] = log.as_slice() else {
        panic!("one quote reply")
    };
    assert_eq!(*destination, ChatId::User(88));
    assert_eq!(selection.source, ChatId::Channel(GROUP));
    assert_eq!(selection.message_id, 71);
    assert_eq!(selection.excerpt.text(), "цитата");
    assert_eq!(response.text, "Reply");
}

#[test]
fn a_comment_album_opens_in_the_thread() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(with_comments(DiscussionStatus::Ready), move |cmd| {
        sink.borrow_mut().push(cmd);
    });
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-album").click());
    robot.wait_for_motion();
    let sent = commands.borrow();
    assert!(sent.iter().any(|cmd| matches!(
        cmd,
        ClientCommand::Discussion(THREAD, DiscussionAction::OpenAlbum { reply: None })
    )));
    assert!(!sent.iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenAlbumComposer { .. } | ClientCommand::ComposeAlbum { .. }
    )));
}

#[test]
fn a_remote_reply_reloads_the_reading_position_after_the_window_changes() {
    let mut snapshot = opening();
    let view = thread(&mut snapshot);
    view.messages = page(100..140);
    view.total = 110;
    view.status = DiscussionStatus::Ready;
    reply_to(&mut view.messages, 102, 48);
    let (mut robot, updates, actions) = live(&snapshot);
    let label = "Excerpt 48";
    let y = robot.find_by_text(label).bounds().expect("source").y;
    assert!(robot.find_by_text(label).click());
    robot.wait_for_motion();
    assert!(
        matches!(
            actions.borrow().as_slice(),
            [DiscussionAction::ShowReply(48)]
        ),
        "{:?}",
        actions.borrow()
    );

    thread(&mut snapshot).messages = page(30..70);
    updates.set(snapshot.clone());
    robot.wait_for_motion();
    robot.find_by_text("Comment 48").assert_exists();
    assert!(
        !robot.get_all_text().iter().any(|label| label == "1"),
        "page replacement created an unread badge"
    );
    assert!(robot.find_by_tag("scroll-to-newest").click());
    robot.wait_for_motion();
    assert!(
        matches!(
            actions.borrow().last(),
            Some(DiscussionAction::ShowReply(100..=103))
        ),
        "{:?}",
        actions.borrow()
    );

    let view = thread(&mut snapshot);
    view.messages = page(100..140);
    reply_to(&mut view.messages, 102, 48);
    updates.set(snapshot.clone());
    robot.wait_for_motion();
    let after = robot
        .find_by_text(label)
        .bounds()
        .expect("back at the quote");
    assert!((after.y - y).abs() < 1.0, "from {y} to {after:?}");
    assert_eq!(actions.borrow().len(), 2);
    assert!(
        !robot
            .get_all_text()
            .iter()
            .any(|text| text == "1" || text == "2"),
        "returning to the original page created an unread badge"
    );

    thread(&mut snapshot).messages.extend(page(140..141));
    updates.set(snapshot);
    robot.wait_for_motion();
    assert!(
        robot.get_all_text().iter().any(|text| text == "1"),
        "an incoming comment should count while the reader is away from the end"
    );
}

#[test]
fn a_failed_remote_quote_can_be_retried_from_the_same_excerpt() {
    let mut snapshot = opening();
    let view = thread(&mut snapshot);
    view.messages = page(100..140);
    view.status = DiscussionStatus::Ready;
    reply_to(&mut view.messages, 102, 48);
    let (mut robot, updates, actions) = live(&snapshot);
    assert!(robot.find_by_text("Excerpt 48").click());
    robot.wait_for_motion();
    thread(&mut snapshot).status = DiscussionStatus::Loading;
    updates.set(snapshot.clone());
    settle(&mut robot);
    thread(&mut snapshot).status = DiscussionStatus::Failed("Unavailable".into());
    updates.set(snapshot.clone());
    robot.wait_for_motion();
    assert!(matches!(
        actions.borrow().as_slice(),
        [DiscussionAction::ShowReply(48)]
    ));
    assert!(robot.find_by_text("Excerpt 48").click());
    robot.wait_for_motion();
    assert!(matches!(
        actions.borrow().as_slice(),
        [
            DiscussionAction::ShowReply(48),
            DiscussionAction::ShowReply(48)
        ]
    ));
    let view = thread(&mut snapshot);
    view.status = DiscussionStatus::Ready;
    view.messages = page(30..70);
    updates.set(snapshot);
    robot.wait_for_motion();
    robot.find_by_text("Comment 48").assert_exists();
}

#[test]
fn a_narrow_discussion_keeps_the_full_comment_count_between_the_actions() {
    let mut snapshot = with_comments(DiscussionStatus::Ready);
    thread(&mut snapshot).total = 200;
    let (mut robot, _, _) = live(&snapshot);
    let mut width = |w| {
        robot.set_viewport(w, 640);
        robot.wait_for_motion();
        let title = robot.find_by_text("200 comments").bounds().expect("count");
        let search = robot
            .find_by_tag("discussion-search")
            .bounds()
            .expect("search");
        assert!(title.x + title.width <= search.x);
        title.width
    };
    let natural = width(480);
    let narrow = width(320);
    assert!(
        narrow >= natural - 1.0,
        "the count shrank from {natural} to {narrow}"
    );
}
