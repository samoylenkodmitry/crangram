//! The menu of an open chat and the ways to turn its notifications on again.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use coroflow::MutableStateFlow;
use crangram_client::{
    AppSnapshot, CalendarPage, CalendarSource, CalendarStatus, ClientCommand, HistoryDay,
    SharedBytes,
};
use crangram_ui::PreviewCommands;
use support::{Robot, conversation, render, render_commands};

// A chat that the client mutes and unmutes. The second value holds what it was asked for.
fn chat(can_post: bool, muted: bool) -> (Robot, Rc<RefCell<Vec<bool>>>) {
    let mut snapshot: AppSnapshot = conversation();
    snapshot.dialogs[0].can_post = can_post;
    snapshot.dialogs[0].is_channel = !can_post;
    snapshot.dialogs[0].muted = muted;
    let updates = MutableStateFlow::new(snapshot.clone());
    let asked = Rc::new(RefCell::new(Vec::new()));
    let (sink, client) = (Rc::clone(&asked), updates.clone());
    let commands = PreviewCommands::new(move |command| {
        assert!(
            !matches!(command, ClientCommand::OpenChatInfo(_)),
            "no button opens the info of the chat"
        );
        if let ClientCommand::MuteDialog { muted, .. } = command {
            sink.borrow_mut().push(muted);
            let mut snapshot = client.value();
            snapshot.dialogs[0].muted = muted;
            client.set(snapshot);
        }
    })
    .with_snapshots(updates.as_state_flow());
    (render_commands(snapshot, commands, None), asked)
}

#[test]
fn a_chat_is_muted_from_its_menu_and_unmuted_with_one_tap() {
    for can_post in [true, false] {
        let (mut robot, asked) = chat(can_post, false);
        assert!(!robot.find_by_tag("chat-unmute").exists());
        for label in ["MUTE", "UNMUTE", "Mute"] {
            assert!(!robot.find_by_text(label).exists(), "{label} is hidden");
        }

        assert!(robot.find_by_tag("chat-menu-btn").click());
        robot.wait_for_motion();
        assert!(robot.find_by_text("Mute").click());
        robot.wait_for_motion();
        assert_eq!(*asked.borrow(), [true]);
        assert!(!robot.find_by_tag("chat-menu").exists(), "the menu closed");

        assert!(robot.find_by_tag("chat-unmute").click(), "always there");
        robot.wait_for_motion();
        assert_eq!(*asked.borrow(), [true, false]);
        assert!(!robot.find_by_tag("chat-unmute").exists());
    }
}

#[test]
fn a_tap_beside_the_menu_closes_it() {
    let mut robot = render(conversation(), |command| {
        assert!(!matches!(command, ClientCommand::MuteDialog { .. }));
    });
    assert!(robot.find_by_tag("chat-menu-btn").click());
    robot.wait_for_motion();
    let menu = robot.find_by_tag("chat-menu").bounds().expect("the menu");
    assert!(menu.x >= 0.0 && menu.x + menu.width <= 480.0, "{menu:?}");
    robot.click_at(60.0, 500.0);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("chat-menu").exists());
}

#[test]
fn a_narrow_header_keeps_search_and_moves_the_call_controls_into_the_menu() {
    use crangram_voip::protocol::CallMedia;
    for (label, media) in [
        ("Voice call", CallMedia::Audio),
        ("Video call", CallMedia::Video),
    ] {
        let mut snap = conversation();
        let peer = &mut snap.dialogs[0];
        peer.title = "Community".to_owned();
        peer.supports_calls = true;
        peer.muted = true;
        let calls = Rc::new(RefCell::new(Vec::new()));
        let captured = Rc::clone(&calls);
        let mut robot = render(snap, move |cmd| {
            if let ClientCommand::StartCall { user_id, media, .. } = cmd {
                captured.borrow_mut().push((user_id, media));
            }
        });
        robot.set_viewport(320, 640);
        robot.wait_for_motion();
        let info = robot
            .find_by_tag("chat-header-info")
            .bounds()
            .expect("information");
        let search = robot
            .find_by_tag("chat-search-btn")
            .bounds()
            .expect("search");
        let menu = robot.find_by_tag("chat-menu-btn").bounds().expect("menu");
        assert!(
            info.width > 0.5 * 320.0
                && info.x + info.width <= search.x
                && search.x + search.width <= menu.x,
            "{info:?} {search:?} {menu:?}"
        );
        assert!(robot.find_by_tag("chat-menu-btn").click());
        robot.wait_for_motion();
        robot.find_by_text("Unmute").assert_exists();
        assert!(robot.find_by_text(label).click(), "{label}");
        robot.wait_for_motion();
        assert_eq!(*calls.borrow(), [(support::CHAT.stable_key(), media)]);
        assert!(!robot.find_by_tag("chat-menu").exists());
    }
}

#[test]
fn the_date_divider_opens_the_history_calendar() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&calls);
    let mut snapshot = conversation();
    snapshot.active_messages[0].date = 1_700_000_000;
    let mut robot = render(snapshot, move |cmd| {
        if let ClientCommand::JumpToDate { chat, day } = cmd {
            sink.borrow_mut().push((chat, day.unix_days()));
        }
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("history-day").click());
    robot.wait_for_motion();
    robot.find_by_text("Jump to date").assert_exists();
    robot.find_by_text("2023-11-14 UTC").assert_exists();
    assert!(robot.find_by_text("15").click());
    robot.wait_for_motion();
    robot.find_by_text("2023-11-15 UTC").assert_exists();
    assert!(robot.find_by_tag("history-date-apply").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("history-calendar").exists());
    assert_eq!(*calls.borrow(), [(support::CHAT, 19676)]);
}

#[test]
fn calendar_marks_days_retries_and_releases_its_window_on_dismissal() {
    let mut snapshot = conversation();
    snapshot.active_messages[0].date = 1_700_000_000;
    let updates = MutableStateFlow::new(snapshot.clone());
    let counts = Rc::new(RefCell::new((0, 0)));
    let (calls, client) = (Rc::clone(&counts), updates.clone());
    let source = CalendarSource::History(support::CHAT, None);
    let commands = PreviewCommands::new(move |command| match command {
        ClientCommand::LoadCalendar(window) => {
            assert_eq!(window.source, source);
            assert_eq!(
                (window.first.unix_days(), window.last.unix_days()),
                (19662, 19691)
            );
            calls.borrow_mut().0 += 1;
            let mut value = client.value();
            let day = HistoryDay::from_unix_days(19676).expect("date");
            value.calendar = Some(std::sync::Arc::new(CalendarPage {
                window,
                days: [(day, Some(SharedBytes::new(vec![1, 2, 3])))].into(),
                status: if calls.borrow().0 == 1 {
                    CalendarStatus::Failed
                } else {
                    CalendarStatus::Complete
                },
            }));
            client.set(value);
        }
        ClientCommand::CloseCalendar(owner) => {
            assert_eq!(owner, source);
            calls.borrow_mut().1 += 1;
        }
        ClientCommand::JumpToDate { .. } => panic!("dismissal must not move the timeline"),
        _ => {}
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = render_commands(snapshot, commands, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("history-day").click());
    robot.wait_for_motion();
    robot.find_by_tag("calendar-day-19676").assert_exists();
    robot.find_by_tag("calendar-preview-19676").assert_exists();
    assert!(robot.find_by_tag("calendar-continue").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("calendar-continue").exists());
    assert!(robot.find_by_text("15").click());
    robot.wait_for_motion();
    robot.find_by_text("2023-11-15 UTC").assert_exists();
    assert!(robot.find_by_tag("history-date-dismiss").click());
    robot.wait_for_motion();
    assert_eq!(*counts.borrow(), (2, 1));
}

#[test]
fn leaving_the_calendar_from_the_menu_does_not_navigate() {
    let mut robot = render(conversation(), |cmd| {
        assert!(!matches!(cmd, ClientCommand::JumpToDate { .. }));
    });
    assert!(robot.find_by_tag("chat-menu-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Jump to date").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("chat-menu").exists());
    assert!(robot.find_by_tag("history-date-dismiss").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("history-calendar").exists());
}

#[test]
fn the_linked_group_stays_available_in_a_narrow_channel() {
    use crangram_client::{ChatId, DiscussionAction, DiscussionTarget};
    let mut snap = conversation();
    let channel_id = 45;
    snap.active_chat = Some(ChatId::Channel(channel_id));
    snap.dialogs[0].id = ChatId::Channel(channel_id);
    snap.dialogs[0].is_channel = true;
    snap.dialogs[0].title = "Local community".into();
    snap.has_discussion = true;
    let actions = Rc::new(RefCell::new(Vec::new()));
    let captured = Rc::clone(&actions);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::Discussion(target, DiscussionAction::Open) = cmd {
            captured.borrow_mut().push(target);
        }
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Discuss").exists());
    assert!(robot.find_by_tag("chat-menu-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Discuss").click());
    assert_eq!(
        *actions.borrow(),
        [DiscussionTarget {
            channel_id,
            post_id: None
        }]
    );
}

fn covers_chat(node: &cranpose::LayoutBox, width: f32, height: f32) -> bool {
    use cranpose_ui_graphics::RenderEffect;
    let slices = node.node_data.modifier_slices();
    let layer = slices.graphics_layer();
    let effect = layer
        .as_ref()
        .and_then(|layer| layer.backdrop_effect.as_ref());
    (node.rect.width >= width
        && node.rect.height >= height
        && matches!(effect, Some(RenderEffect::Blur { radius_x, radius_y, .. }) if *radius_x > 0.0 && *radius_y > 0.0))
        || node
            .children
            .iter()
            .any(|child| covers_chat(child, width, height))
}

fn check_calendar_background(controls: &[&str], cancel: &str) {
    let mut robot = render(conversation(), |_| {});
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    for control in controls {
        assert!(robot.find_by_tag(control).click(), "{control}");
        robot.wait_for_motion();
    }
    robot.find_by_tag(cancel).assert_exists();
    assert!(
        robot.shell_mut().with_layout_tree(|tree| {
            let root = tree.expect("calendar layout").root();
            covers_chat(root, root.rect.width, root.rect.height)
        }),
        "chat text behind the calendar must be blurred"
    );
    assert!(robot.find_by_tag(cancel).click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag(cancel).exists());
}

#[test]
fn search_calendar_blurs_the_messages_behind_the_days() {
    check_calendar_background(
        &["chat-search-btn", "search-calendar"],
        "history-date-dismiss",
    );
}

#[test]
fn send_calendar_blurs_the_messages_behind_the_days() {
    check_calendar_background(
        &["composer-attach-btn", "composer-pick-date"],
        "schedule-dismiss",
    );
}
