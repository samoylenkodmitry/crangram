//! Every glass of the app answers a finger by itself.

#![cfg(feature = "preview")]

#[path = "support/glass.rs"]
mod glass;
mod support;

use crangram_client::model::FolderTab;
use cranpose::prelude::{Point, PointerSource};
use glass::{SATURATION, glass_number};
use support::{Robot, SENT, conversation, render};

const FRAME: u64 = 16_666_667;

fn app() -> Robot {
    let mut snapshot = conversation();
    snapshot.dialogs[0].unread_count = 0;
    snapshot.folders = vec![
        FolderTab {
            id: 0,
            title: "All".to_owned(),
            unread_count: 0,
        },
        FolderTab {
            id: 7,
            title: "Work".to_owned(),
            unread_count: 0,
        },
    ];
    let mut robot = render(snapshot, |_| {});
    robot.set_viewport(1100, 800);
    robot.wait_for_motion();
    robot.shell_mut().set_pointer_source(PointerSource::Touch);
    robot
}

// The colour of the glass at `at`: at rest, under a finger and after the finger moved away.
fn touched(robot: &mut Robot, at: Point) -> [f32; 3] {
    let rest = glass_number(robot, at, SATURATION);
    robot.mouse_move(at.x, at.y);
    robot.mouse_down();
    for _ in 0..12 {
        robot.advance_time(FRAME);
    }
    let pressed = glass_number(robot, at, SATURATION);
    robot.mouse_move(at.x, at.y + 300.0);
    robot.mouse_up();
    robot.wait_for_motion();
    [rest, pressed, glass_number(robot, at, SATURATION)]
}

#[test]
fn bars_bubbles_and_buttons_grow_richer_in_colour_under_a_finger() {
    let mut robot = app();
    for tag in ["open-search-btn", "chat-menu-btn", "chat-header-info"] {
        let at = robot.find_by_tag(tag).center().expect(tag);
        let [rest, pressed, after] = touched(&mut robot, at);
        assert!(pressed > rest + 0.1, "{tag}: {rest} to {pressed}");
        assert!(
            (after - rest).abs() < 0.01,
            "{tag}: {rest} and then {after}"
        );
    }
    for text in ["Work", SENT] {
        let at = robot.find_by_text(text).center().expect(text);
        let [rest, pressed, after] = touched(&mut robot, at);
        assert!(pressed > rest + 0.1, "{text}: {rest} to {pressed}");
        assert!(
            (after - rest).abs() < 0.01,
            "{text}: {rest} and then {after}"
        );
    }
}
