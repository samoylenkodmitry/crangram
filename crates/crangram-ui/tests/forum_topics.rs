//! A forum opens on the list of its topics.

#![cfg(feature = "preview")]

#[path = "support/header_blur.rs"]
mod header_blur;
mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    AppSnapshot, ChatId, ClientCommand, ForumPaging, ForumTopicSummary, TopicHistory,
};
use crangram_ui::PreviewCommands;
use cranpose::prelude::EdgeInsets;
use support::{Robot, SENT, conversation, render, render_with_insets};

const FORUM: ChatId = ChatId::Channel(700);

fn topic(id: i32, title: &str) -> ForumTopicSummary {
    ForumTopicSummary {
        mute_override: false,
        snooze_until: None,
        muted: false,
        draft: None,
        id,
        title: title.into(),
        top_message: 90,
        unread_count: 0,
        unread_mentions_count: 0,
        unread_reactions_count: 0,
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
    open_with_insets(snapshot, EdgeInsets::default())
}

fn open_with_insets(snapshot: AppSnapshot, insets: EdgeInsets) -> Forum {
    let server = MutableStateFlow::new(snapshot.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let (replies, log) = (server.clone(), Rc::clone(&sent));
    let commands = PreviewCommands::new(move |command| {
        if let ClientCommand::SelectForumTopic { topic_id, .. } = command {
            let mut state = replies.value();
            state.active_forum_topic_id = topic_id;
            replies.set(state);
        }
        if let ClientCommand::LoadMoreForumTopics(FORUM) = command {
            let mut state = replies.value();
            state.forum_paging = ForumPaging::Loading;
            replies.set(state);
        }
        log.borrow_mut().push(command);
    })
    .with_snapshots(server.as_state_flow());
    let robot = render_with_insets(snapshot, commands, None, insets);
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
fn topic_rows_hide_draft_spoilers_and_link_destinations() {
    let mut snapshot = forum();
    let source = "[Plan ||予定||](https://example.org/plan)";
    snapshot.forum_topics[1].draft = Some(source.into());
    let mut robot = render(snapshot, |_| {});
    robot.find_by_text("Plan ••").assert_exists();
    assert!(!robot.find_by_text(source).exists());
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
fn reply_trail_leaves_no_return_arrow_in_general_or_all_messages() {
    let mut snapshot = forum();
    let template = snapshot.active_messages[0].clone();
    snapshot.active_messages = (1..=40)
        .map(|id| {
            let mut row = template.clone();
            row.id = id;
            row.text = format!("Update {id}");
            if id == 39 {
                row.reply_to_id = Some(12);
                row.reply_preview = Some("Earlier release".into());
            }
            row
        })
        .collect();
    let mut forum = open(snapshot);
    for next in ["forum-topic-1", "forum-topic-all"] {
        forum.tap("forum-topic-42");
        assert!(forum.robot.find_by_text("Earlier release").click());
        forum.robot.wait_for_motion();
        forum.robot.find_by_text("Update 12").assert_exists();
        forum.robot.find_by_tag("scroll-to-newest").assert_exists();
        forum.tap("chat-back");
        assert!(forum.shows_topics());
        forum.tap(next);
        forum.robot.find_by_text("Update 40").assert_exists();
        assert!(!forum.robot.find_by_tag("scroll-to-newest").exists());
        forum.tap("chat-back");
    }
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

fn long_forum() -> AppSnapshot {
    let mut snapshot = forum();
    snapshot.forum_topics = (1..=40)
        .map(|id| topic(id, &format!("Topic {id}")))
        .collect();
    snapshot
}

#[test]
fn back_from_a_topic_preserves_the_position_in_a_long_forum() {
    let mut forum = open(long_forum());
    let (upper, lower) = scroll_topics(&mut forum);
    let (tag, before) = (1..=40)
        .find_map(|id| {
            let tag = format!("forum-topic-{id}");
            let rect = forum.robot.find_by_tag(&tag).bounds()?;
            (rect.y > upper && rect.y < lower).then_some((tag, rect))
        })
        .expect("visible topic");
    assert!(
        !forum.robot.find_by_tag("forum-topic-all").exists(),
        "the list scrolled"
    );
    forum.tap(&tag);
    assert!(!forum.shows_topics());
    forum.tap("chat-back");
    let after = forum
        .robot
        .find_by_tag(&tag)
        .bounds()
        .expect("same topic is visible after Back");
    assert!(
        (before.y - after.y).abs() < 1.0,
        "{tag} moved from {} to {}",
        before.y,
        after.y
    );
}

fn page_requests(forum: &Forum) -> usize {
    forum
        .sent
        .borrow()
        .iter()
        .filter(|cmd| matches!(cmd, ClientCommand::LoadMoreForumTopics(FORUM)))
        .count()
}

#[test]
fn the_last_visible_row_requests_one_more_page_and_a_retry_is_explicit() {
    let mut snap = forum();
    snap.forum_paging = ForumPaging::More { after_topic: 61 };
    let mut view = open(snap.clone());
    assert_eq!(page_requests(&view), 1);
    snap = view.server.value();
    assert_eq!(snap.forum_paging, ForumPaging::Loading);
    snap.forum_topics[1].unread_count = 18;
    view.server.set(snap.clone());
    view.robot.wait_for_motion();
    view.robot
        .find_by_tag("loading-forum-topics")
        .assert_exists();
    snap.forum_paging = ForumPaging::Retry;
    view.server.set(snap.clone());
    view.robot.wait_for_motion();
    assert_eq!(page_requests(&view), 1);
    view.tap("retry-forum-topics");
    assert_eq!(page_requests(&view), 2);
    snap.forum_paging = ForumPaging::Complete;
    snap.forum_topics.push(topic(82, "Photos"));
    view.server.set(snap);
    view.robot.wait_for_motion();
    view.tap("forum-topic-82");
    view.robot.find_by_text("Photos").assert_exists();
    view.tap("chat-back");
    assert_eq!(page_requests(&view), 2);
    view.robot.find_by_tag("forum-topic-82").assert_exists();
}

#[test]
fn offscreen_pages_and_hidden_forum_lists_do_not_request_topics() {
    let mut snap = long_forum();
    snap.forum_paging = ForumPaging::More { after_topic: 40 };
    let mut view = open(snap.clone());
    assert_eq!(page_requests(&view), 0);
    view.tap("forum-topic-all");
    snap.forum_topics.truncate(2);
    view.server.set(snap);
    view.robot.wait_for_motion();
    assert_eq!(page_requests(&view), 0);
}

fn scroll_topics(forum: &mut Forum) -> (f32, f32) {
    let from = forum
        .robot
        .find_by_tag("forum-topic-6")
        .center()
        .expect("lower row");
    let to = forum
        .robot
        .find_by_tag("forum-topic-1")
        .center()
        .expect("upper row");
    forum.robot.drag(from.x, from.y, to.x, to.y);
    // A long fling runs for more than a second. The water in the glass comes to rest after it.
    (0..60).for_each(|_| forum.robot.advance_time(16_666_667));
    forum.robot.wait_for_motion();
    (to.y, from.y)
}

#[test]
fn scrolling_into_the_last_topic_requests_the_next_page_once() {
    let mut snap = long_forum();
    snap.forum_topics.truncate(14);
    snap.forum_paging = ForumPaging::More { after_topic: 14 };
    let mut view = open(snap);
    assert_eq!(page_requests(&view), 0);
    scroll_topics(&mut view);
    assert_eq!(page_requests(&view), 1);
    let mut reply = view.server.value();
    reply.forum_topics.push(topic(81, "Archive"));
    reply.forum_paging = ForumPaging::Complete;
    view.server.set(reply);
    view.robot.wait_for_motion();
    view.robot.find_by_tag("forum-topic-14").assert_exists();
    assert_eq!(page_requests(&view), 1);
}

#[test]
fn a_failed_first_page_still_offers_retry_and_all_messages() {
    let mut snap = forum();
    snap.forum_topics.clear();
    snap.forum_paging = ForumPaging::Retry;
    let mut view = open(snap);
    assert_eq!(page_requests(&view), 0);
    view.robot.find_by_tag("forum-topic-all").assert_exists();
    view.tap("retry-forum-topics");
    assert_eq!(page_requests(&view), 1);
    view.server.set(forum());
    view.robot.wait_for_motion();
    view.robot.find_by_tag("forum-topic-1").assert_exists();
}

#[test]
fn search_from_the_topic_list_returns_to_all_messages_after_viewing_a_thread() {
    let mut view = open(forum());
    view.tap("forum-topic-42");
    view.tap("chat-search-btn");
    assert_eq!(view.server.value().active_forum_topic_id, Some(42));
    view.tap("in-chat-search-close");
    view.tap("chat-back");
    assert!(view.shows_topics());
    view.tap("chat-search-btn");
    assert_eq!(view.server.value().active_forum_topic_id, None);
    view.robot.find_by_text("All messages").assert_exists();
    view.tap("search-calendar");
    view.robot.find_by_tag("history-calendar").assert_exists();
    view.tap("history-date-dismiss");
    view.robot
        .find_by_tag("in-chat-search-input")
        .assert_exists();
    view.tap("search-calendar");
    view.tap("history-date-apply");
    assert!(!view.robot.find_by_tag("in-chat-search-bar").exists());
    assert!(
        view.sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::JumpToDate { chat: FORUM, .. }))
    );
    view.tap("chat-back");
    assert!(view.shows_topics());
    let log = view.sent.borrow();
    let last_navigation = log.iter().rev().find(|cmd| {
        matches!(
            cmd,
            ClientCommand::JumpToDate { .. } | ClientCommand::CancelHistoryJump(_)
        )
    });
    assert!(matches!(
        last_navigation,
        Some(ClientCommand::CancelHistoryJump(FORUM))
    ));
}

#[test]
fn general_and_all_messages_select_different_histories() {
    let mut view = open(forum());
    view.tap("forum-topic-1");
    view.robot.find_by_text("General").assert_exists();
    view.tap("chat-back");
    view.tap("forum-topic-all");
    view.robot.find_by_text("All messages").assert_exists();
    let histories: Vec<_> = view
        .sent
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::SelectForumTopic {
                chat: FORUM,
                topic_id,
            } => Some(*topic_id),
            _ => None,
        })
        .collect();
    assert_eq!(histories, [Some(TopicHistory::GENERAL), None]);
}

#[test]
fn a_topic_announces_unread_count_and_the_state_of_its_icons() {
    use cranpose_testing::robot_assertions::semantics_contain_text;
    let mut snap = forum();
    let row = &mut snap.forum_topics[1];
    row.pinned = true;
    row.closed = true;
    row.unread_count = 17;
    let mut robot = render(snap, |_| {});
    robot.shell_mut().set_semantics_enabled(true);
    robot.wait_for_motion();
    let tree = robot.shell_mut().semantics_tree().expect("forum semantics");
    assert!(semantics_contain_text(
        tree.root(),
        "Releases, pinned, closed, 17 unread"
    ));
}

#[test]
fn the_header_blurs_a_scrolled_forum_and_leaves_its_short_thread_sharp() {
    for insets in header_blur::insets() {
        let mut view = open_with_insets(long_forum(), insets);
        scroll_topics(&mut view);
        header_blur::check_header(&mut view.robot, Some("chat-header-info"), insets.top);
        let middle = view.robot.viewport_size().1 as f32 / 2.0;
        let row = (1..=40)
            .map(|id| format!("forum-topic-{id}"))
            .find(|tag| {
                view.robot
                    .find_by_tag(tag)
                    .bounds()
                    .is_some_and(|bounds| bounds.y <= middle && middle < bounds.y + bounds.height)
            })
            .expect("a topic at the middle of the list");
        view.tap(&row);
        assert!(!view.shows_topics());
        header_blur::check_header(&mut view.robot, None, insets.top);
    }
}

#[test]
fn the_schedule_labels_its_topic_and_drops_stale_confirmation_on_switch() {
    use std::sync::Arc;

    use crangram_client::{
        OutboxStatus, ScheduleDate, ScheduledId, ScheduledMessage, ScheduledOutbox,
    };
    let mut view = open(forum());
    view.robot.set_viewport(320, 640);
    view.robot.wait_for_motion();
    view.tap("forum-topic-42");
    view.tap("composer-attach-btn");
    view.tap("composer-outbox");
    assert!(view.sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::Scheduled(FORUM, crangram_client::ScheduledAction::Open)
    )));
    for (id, label) in [
        (Some(42), Some("Topic · Releases")),
        (Some(1), Some("Topic · General")),
        (None, None),
    ] {
        let mut state = view.server.value();
        state.active_forum_topic_id = id;
        let mut queue = ScheduledOutbox::open_for(FORUM, id).expect("cloud forum");
        queue.status = OutboxStatus::Ready;
        queue.messages.push(ScheduledMessage {
            id: ScheduledId(6),
            context: Default::default(),
            original_offset: None,
            date: ScheduleDate::At(100),
            text: "Reminder".into(),
            body: None,
            repeat_period: None,
            album_id: None,
            invert_media: false,
        });
        queue.messages[0].context.topic_id = id.or(Some(42));
        queue.messages[0].context.reply = Some("A selected passage".into());
        state.outbox = Some(Arc::new(queue));
        view.server.set(state);
        view.robot.wait_for_motion();
        if let Some(label) = label {
            view.robot.find_by_text(label).assert_exists();
        } else {
            assert!(!view.robot.find_by_tag("scheduled-topic").exists());
            view.robot.find_by_tag("scheduled-topic-6").assert_exists();
            view.robot.find_by_text("Topic · Releases").assert_exists();
        }
        view.robot.find_by_tag("scheduled-reply-6").assert_exists();
        view.robot
            .find_by_text("A selected passage")
            .assert_exists();
        assert!(!view.robot.find_by_tag("scheduled-confirm").exists());
        view.tap("scheduled-delete-6");
        view.robot.find_by_tag("scheduled-confirm").assert_exists();
    }
}

#[test]
fn topic_snooze_uses_the_touched_topic_and_keeps_the_list_open() {
    use crangram_client::{SnoozeDuration, TopicAction};
    for (tag, duration) in [
        ("topic-snooze-1h", SnoozeDuration::OneHour),
        ("topic-snooze-8h", SnoozeDuration::EightHours),
        ("topic-snooze-2d", SnoozeDuration::TwoDays),
    ] {
        let mut snap = forum();
        let topic = &mut snap.forum_topics[1];
        topic.muted = true;
        topic.mute_override = true;
        topic.snooze_until =
            Some(SnoozeDuration::OneHour.mute_until(cranpose_services::unix_time_secs() as i32));
        let mut view = open(snap);
        view.robot.set_viewport(320, 640);
        view.robot.wait_for_motion();
        view.robot
            .shell_mut()
            .set_pointer_source(cranpose::prelude::PointerSource::Touch);
        assert!(view.robot.find_by_tag("forum-topic-42").long_press());
        view.robot.wait_for_motion();
        view.robot.find_by_tag("topic-snooze-badge").assert_exists();
        let pill = view.robot.find_by_tag(tag).bounds().expect("timed choice");
        assert!(pill.x >= 0.0 && pill.x + pill.width <= 320.0);
        assert!(view.robot.find_by_tag(tag).click());
        view.robot.wait_for_motion();
        assert!(view.shows_topics());
        assert!(!view.robot.find_by_tag("row-action-menu").exists());
        let sent = view.sent.borrow();
        let actions: Vec<_> = sent
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::TopicAction {
                    chat,
                    topic_id,
                    action,
                } => Some((*chat, *topic_id, *action)),
                _ => None,
            })
            .collect();
        assert_eq!(actions, [(FORUM, 42, TopicAction::Snooze(duration))]);
    }
}

#[test]
fn custom_topic_mute_cancels_without_writing_and_scopes_confirmation_to_the_topic() {
    use crangram_client::{SnoozeDuration, TopicAction};
    let mut view = open(forum());
    view.robot
        .shell_mut()
        .set_pointer_source(cranpose::prelude::PointerSource::Touch);
    assert!(view.robot.find_by_tag("forum-topic-42").long_press());
    view.robot.wait_for_motion();
    assert!(view.robot.find_by_tag("topic-snooze-custom").click());
    view.robot.wait_for_motion();
    assert!(view.robot.find_by_tag("topic-snooze-amount").click());
    assert!(view.robot.shell_mut().on_paste("0"));
    view.robot.wait_for_motion();
    view.robot.find_by_tag("topic-snooze-error").assert_exists();
    assert!(view.robot.find_by_tag("topic-snooze-cancel").click());
    view.robot.wait_for_motion();
    assert!(
        !view
            .sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::TopicAction { .. }))
    );
    assert!(view.robot.find_by_tag("topic-snooze-custom").click());
    view.robot.wait_for_motion();
    assert!(view.robot.find_by_tag("topic-snooze-hours").click());
    assert!(view.robot.find_by_tag("topic-snooze-amount").click());
    assert!(view.robot.shell_mut().on_paste("3"));
    view.robot.wait_for_motion();
    assert!(view.robot.find_by_tag("topic-snooze-confirm").click());
    view.robot.wait_for_motion();
    assert!(view.shows_topics());
    let actions: Vec<_> = view
        .sent
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::TopicAction {
                chat,
                topic_id,
                action: TopicAction::Snooze(SnoozeDuration::Custom(interval)),
            } => Some((*chat, *topic_id, interval.minutes())),
            _ => None,
        })
        .collect();
    assert_eq!(actions, [(FORUM, 42, 180)]);
}

#[test]
fn topic_alerts_announce_separate_sound_and_preview_choices() {
    use std::sync::Arc;

    use crangram_client::{NotifySound, TopicAction, notify_settings::TopicAlerts};
    let mut snap = forum();
    let mut prefs = TopicAlerts::default();
    prefs.show_previews = Some(false);
    prefs.sound = Some(NotifySound::None);
    Arc::make_mut(&mut snap.notify_settings.topic_alerts).insert((FORUM, 42), prefs);
    let mut view = open(snap);
    view.robot
        .shell_mut()
        .set_pointer_source(cranpose::prelude::PointerSource::Touch);
    assert!(view.robot.find_by_tag("forum-topic-42").long_press());
    view.robot.wait_for_motion();
    assert!(view.robot.find_by_text("Sound and previews").click());
    view.robot.wait_for_motion();
    let tree =
        cranpose_testing::placed_semantics_from_shell(view.robot.shell_mut()).expect("screen");
    for (tag, selected) in [
        ("topic-preview-hide", true),
        ("topic-preview-show", false),
        ("topic-preview-group", false),
        ("topic-sound-silent", true),
        ("topic-sound-system", false),
        ("topic-sound-group", false),
    ] {
        let row = tree.find_by_tag(tag).expect("choice");
        assert_eq!(
            row.widget_role,
            Some(cranpose::SemanticsWidgetRole::RadioButton)
        );
        assert_eq!(row.selected, Some(selected));
        assert!(row.focusable && row.clickable);
    }
    assert!(view.robot.find_by_tag("topic-preview-group").click());
    view.robot.wait_for_motion();
    assert!(view.sent.borrow().iter().any(|request| matches!(
        request,
        ClientCommand::TopicAction {
            chat: FORUM,
            topic_id: 42,
            action: TopicAction::Previews(None)
        }
    )));
}

#[test]
fn topic_actions_target_the_pressed_row_and_leave_the_list_open() {
    use crangram_client::TopicAction;
    for (topic_id, label, action) in [
        (1, "Mute topic", TopicAction::Mute),
        (42, "Unmute topic", TopicAction::Unmute),
        (42, "Mark as read", TopicAction::MarkRead),
        (42, "Use group settings", TopicAction::UseGroupSettings),
    ] {
        let mut snap = forum();
        snap.forum_topics[1].muted = true;
        snap.forum_topics[1].mute_override = true;
        snap.forum_topics[1].unread_count = 3;
        snap.forum_topics[1].read_max_id = 87;
        let mut view = open(snap);
        view.robot.set_viewport(320, 640);
        view.robot.wait_for_motion();
        view.robot
            .shell_mut()
            .set_pointer_source(cranpose::prelude::PointerSource::Touch);
        assert!(
            view.robot
                .find_by_tag(&format!("forum-topic-{topic_id}"))
                .long_press()
        );
        view.robot.wait_for_motion();
        let menu = view
            .robot
            .find_by_tag("row-action-menu")
            .bounds()
            .expect("row menu");
        assert!(
            menu.x > 0.0 && menu.x + menu.width < 320.0,
            "menu fits inside the narrow screen: {menu:?}"
        );
        assert_eq!(
            view.robot.find_by_text("Mark as read").exists(),
            topic_id == 42
        );
        assert_eq!(
            view.robot.find_by_text("Use group settings").exists(),
            topic_id == 42
        );
        assert!(view.robot.find_by_text(label).click(), "{label}");
        view.robot.wait_for_motion();
        assert!(!view.robot.find_by_text(label).exists());
        assert!(view.shows_topics());
        let sent = view.sent.borrow();
        assert!(
            !sent
                .iter()
                .any(|c| matches!(c, ClientCommand::SelectForumTopic { .. }))
        );
        let actions: Vec<_> = sent
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::TopicAction {
                    chat,
                    topic_id,
                    action,
                } => Some((*chat, *topic_id, *action)),
                _ => None,
            })
            .collect();
        assert_eq!(actions, [(FORUM, topic_id, action)]);
    }
}

#[test]
fn copying_a_topic_keeps_the_list_open_and_uses_the_root_instead_of_the_latest_post() {
    for (username, id, expected) in [
        (Some("test_group"), 42, "https://t.me/test_group/42"),
        (None, TopicHistory::GENERAL, "https://t.me/c/700/1"),
    ] {
        let mut snap = forum();
        snap.dialogs[0].username = username.map(str::to_owned);
        let mut view = open(snap);
        view.robot.set_viewport(320, 640);
        view.robot.wait_for_motion();
        view.robot
            .shell_mut()
            .set_pointer_source(cranpose::prelude::PointerSource::Touch);
        assert!(
            view.robot
                .find_by_tag(&format!("forum-topic-{id}"))
                .long_press()
        );
        view.robot.wait_for_motion();
        assert!(view.robot.find_by_text("Copy topic link").click());
        view.robot.wait_for_motion();
        assert!(view.shows_topics());
        assert!(!view.robot.find_by_tag("row-action-menu").exists());
        let copied = view
            .robot
            .shell_mut()
            .app_context()
            .enter(cranpose::clipboard_session::clipboard_read_text);
        assert_eq!(copied.as_deref(), Some(expected));
    }
}

#[test]
fn measured_forum_bars_leave_the_first_topic_visible_at_large_type() {
    use crangram_client::ForumTopicLayout;
    for layout in [
        ForumTopicLayout::VerticalList,
        ForumTopicLayout::TopTabs,
        ForumTopicLayout::BottomStrip,
    ] {
        let mut snap = forum();
        snap.forum_topic_layout = layout;
        let mut view = open(snap);
        view.robot.set_viewport(320, 568);
        view.robot.shell_mut().set_font_scale(1.3);
        view.robot.wait_for_motion();
        let mut bounds = |tag: &str| view.robot.find_by_tag(tag).bounds().expect("forum control");
        let order = bounds("topic-order");
        let first = bounds("forum-topic-all");
        assert!(
            order.height >= 44.0 && order.x + order.width <= 320.0,
            "{order:?}"
        );
        assert!(first.y >= order.y + order.height, "{order:?}, {first:?}");
        if layout == ForumTopicLayout::TopTabs {
            let tab = bounds("forum-strip-all");
            assert!(first.y >= tab.y + tab.height);
        }
        if layout == ForumTopicLayout::BottomStrip {
            let tab = bounds("forum-strip-all");
            let create = bounds("forum-new-topic-btn");
            assert!(create.y >= tab.y + tab.height);
        }
    }
}

#[test]
fn both_forum_strips_open_the_last_loaded_topic_and_return_to_the_list() {
    use crangram_client::ForumTopicLayout;
    for layout in [ForumTopicLayout::TopTabs, ForumTopicLayout::BottomStrip] {
        let mut snap = long_forum();
        snap.forum_topics.truncate(12);
        snap.forum_topic_layout = layout;
        let mut view = open(snap);
        view.robot.set_viewport(320, 568);
        view.robot.shell_mut().set_font_scale(1.3);
        view.robot.wait_for_motion();
        let bar = view
            .robot
            .find_by_tag(if layout == ForumTopicLayout::TopTabs {
                "forum-top-tabs-strip"
            } else {
                "forum-bottom-tabs-strip"
            })
            .bounds()
            .expect("topic strip");
        let y = bar.y + bar.height / 2.0;
        for _ in 0..12 {
            if view
                .robot
                .find_by_tag("forum-strip-topic-12")
                .bounds()
                .is_some_and(|b| b.x >= bar.x && b.x + b.width <= bar.x + bar.width)
            {
                break;
            }
            view.robot
                .drag(bar.x + bar.width * 0.85, y, bar.x + bar.width * 0.15, y);
            view.robot.wait_for_motion();
        }
        view.tap("forum-strip-topic-12");
        assert!(!view.shows_topics());
        assert!(view.sent.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SelectForumTopic {
                chat: FORUM,
                topic_id: Some(12)
            }
        )));
        view.tap("chat-back");
        assert!(view.shows_topics());
    }
}

#[test]
fn closing_the_visible_topic_keeps_history_and_offers_the_topic_list() {
    let mut initial = forum();
    initial.active_forum_topic_id = Some(42);
    let mut screen = open(initial);
    let mut closed = screen.server.value();
    closed.forum_topics[1].closed = true;
    closed.forum_manage.posting_restriction = Some("This topic is closed.");
    screen.server.set(closed);
    screen.robot.wait_for_motion();
    screen
        .robot
        .find_by_tag("forum-posting-restriction")
        .assert_exists();
    screen.robot.find_by_text(SENT).assert_exists();
    screen.tap("forum-choose-topic");
    assert!(screen.shows_topics());
}
