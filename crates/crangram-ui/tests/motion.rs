//! Exercises what moves when a chat rises in the list and when a message reaches the server.

#![cfg(feature = "preview")]

mod support;

use coroflow::MutableStateFlow;
use crangram_client::{AppSnapshot, ChatId, ChatMessage, DeliveryState, DialogSummary};
use crangram_ui::PreviewCommands;
use support::{Robot, SENT, conversation, render, render_commands};

const FRAME: u64 = 16_666_667;

fn live(snapshot: &AppSnapshot) -> (Robot, MutableStateFlow<AppSnapshot>) {
    let updates = MutableStateFlow::new(snapshot.clone());
    let commands = PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    (render_commands(snapshot.clone(), commands, None), updates)
}

fn top(robot: &mut Robot, text: &str) -> f32 {
    let bounds = robot.find_by_text(text).bounds();
    bounds.unwrap_or_else(|| panic!("no {text} on screen")).y
}

fn chats(count: i32) -> AppSnapshot {
    let mut snapshot = conversation();
    let model = snapshot.dialogs.remove(0);
    snapshot.active_chat = None;
    snapshot.dialogs = (0..count)
        .map(|id| DialogSummary {
            id: ChatId::User(100 + i64::from(id)),
            title: format!("Chat {id:02}"),
            draft: None,
            last_date: count - id,
            ..model.clone()
        })
        .collect();
    snapshot
}

fn raise(snapshot: &mut AppSnapshot, index: usize) {
    let mut chat = snapshot.dialogs.remove(index);
    chat.last_date = 1_000;
    snapshot.dialogs.insert(0, chat);
}

#[test]
fn a_chat_that_rises_from_below_shows_at_the_top_of_the_list() {
    let mut snapshot = chats(30);
    let (mut robot, updates) = live(&snapshot);
    let first_row = top(&mut robot, "Chat 00");
    raise(&mut snapshot, 25);
    updates.set(snapshot);
    robot.wait_for_motion();
    let risen = top(&mut robot, "Chat 25");
    assert!(
        (risen - first_row).abs() < 1.0,
        "the risen chat is at {risen} and the first row at {first_row}"
    );
}

#[test]
fn every_row_glides_to_its_new_place_when_a_chat_rises() {
    let mut snapshot = chats(8);
    let (mut robot, updates) = live(&snapshot);
    let titles = ["Chat 00", "Chat 01", "Chat 02", "Chat 03", "Chat 04"];
    let before = titles.map(|title| top(&mut robot, title));
    let row = before[1] - before[0];
    raise(&mut snapshot, 5);
    updates.set(snapshot);
    robot.advance_time(FRAME);
    // One look at the screen: a finder lets time pass before it looks.
    let rows = robot.get_all_rects();
    for (title, before) in titles.into_iter().zip(before) {
        let now = rows.iter().find(|(_, text)| text.as_deref() == Some(title));
        let moved = now.expect("a row on screen").0.y - before;
        assert!(moved < row * 0.5, "{title} jumped by {moved} at once");
    }
    robot.wait_for_motion();
    for (title, before) in titles.into_iter().zip(before) {
        let moved = top(&mut robot, title) - before;
        assert!(
            (moved - row).abs() < 1.0,
            "{title} came to rest {moved} lower"
        );
    }
}

fn sent(id: i64, delivery: DeliveryState, snapshot: &AppSnapshot) -> ChatMessage {
    ChatMessage {
        id,
        text: "Shipping it tonight".into(),
        date: 5,
        time_label: "12:05".into(),
        delivery,
        ..snapshot.active_messages[0].clone()
    }
}

#[test]
fn a_sent_message_rises_once_and_holds_still_when_the_server_confirms_it() {
    let mut snapshot = conversation();
    let (mut robot, updates) = live(&snapshot);
    let bottom = top(&mut robot, SENT);
    let pending = sent(-7_000_000_000, DeliveryState::Pending, &snapshot);
    snapshot.active_messages.push(pending);
    updates.set(snapshot.clone());
    robot.advance_time(FRAME);
    let start = top(&mut robot, "Shipping it tonight");
    robot.wait_for_motion();
    let rest = top(&mut robot, "Shipping it tonight");
    assert_eq!(rest, bottom, "the message rests above the composer");
    assert!(
        start > rest + 1.0,
        "the message rose from {start} to {rest}"
    );

    let confirmed = sent(2, DeliveryState::Sent, &snapshot);
    snapshot.active_messages[1] = confirmed;
    updates.set(snapshot);
    for _ in 0..12 {
        robot.advance_time(FRAME);
        let now = top(&mut robot, "Shipping it tonight");
        assert!(
            (now - rest).abs() < 0.5,
            "the message moved from {rest} to {now}"
        );
    }
}

#[test]
fn a_message_confirmed_while_it_rises_goes_on_rising() {
    let mut snapshot = conversation();
    let (mut robot, updates) = live(&snapshot);
    let place = |robot: &mut Robot| {
        let rects = robot.get_all_rects();
        let sent =
            |(_, text): &&(_, Option<String>)| text.as_deref() == Some("Shipping it tonight");
        rects.iter().find(sent).expect("the message on screen").0.y
    };
    let bottom = top(&mut robot, SENT);
    let pending = sent(-7_000_000_000, DeliveryState::Pending, &snapshot);
    snapshot.active_messages.push(pending);
    updates.set(snapshot.clone());
    for _ in 0..3 {
        robot.advance_time(FRAME);
    }
    let before = place(&mut robot);
    assert!(before > bottom + 4.0, "the message rises at {before}");
    let confirmed = sent(2, DeliveryState::Sent, &snapshot);
    snapshot.active_messages[1] = confirmed;
    updates.set(snapshot);
    robot.advance_time(FRAME);
    let after = place(&mut robot);
    assert!(
        after > bottom + 1.0 && after <= before,
        "the message went from {before} to {after} on its way to {bottom}"
    );
}

#[test]
fn the_tray_folds_away_when_its_button_is_pressed_again() {
    let mut robot = render(conversation(), |_| {});
    let field = robot.find_by_tag("composer").bounds();
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("composer-pick-date").assert_exists();
    let message = top(&mut robot, SENT);
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("composer-pick-date").exists());
    assert_eq!(robot.find_by_tag("composer").bounds(), field);
    assert!(
        top(&mut robot, SENT) > message,
        "the chat takes the room back"
    );
}
