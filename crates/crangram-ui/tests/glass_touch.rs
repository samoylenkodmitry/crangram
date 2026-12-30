//! Every glass of the app answers a finger by itself.

#![cfg(feature = "preview")]

#[path = "support/glass.rs"]
mod glass;
mod support;

use crangram_client::{MessageAttachment, model::FolderTab};
use cranpose::{
    LayoutBox,
    prelude::{Point, PointerSource},
};
use glass::glass_number;
use support::{Robot, SENT, conversation, render};

const FRAME: u64 = 16_666_667;
// The slot of the strength of the light under a finger in the shader of a glass.
const TOUCH_LIGHT: usize = 120;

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

// How much wider than its place the content under `at` shows.
fn swell(robot: &mut Robot, at: Point) -> f32 {
    robot
        .shell_mut()
        .with_layout_tree(|tree| widest(tree.expect("a laid out screen").root(), at))
}

fn widest(node: &LayoutBox, at: Point) -> f32 {
    let own = node.node_data.modifier_slices().graphics_layer();
    let own = own
        .filter(|_| node.rect.contains(at.x, at.y))
        .map_or(1.0, |layer| layer.scale_x * layer.scale);
    let children = node.children.iter().map(|child| widest(child, at));
    children.fold(own, f32::max)
}

// The light and the size of a glass.
#[derive(Clone, Copy, Debug)]
struct Look {
    light: f32,
    swell: f32,
}

fn look(robot: &mut Robot, at: Point) -> Look {
    Look {
        light: glass_number(robot, at, TOUCH_LIGHT),
        swell: swell(robot, at),
    }
}

// The glass at `at` lights up and swells under a finger and rests again after the finger moved away.
fn assert_answers(robot: &mut Robot, at: Point, name: &str) {
    let rest = look(robot, at);
    robot.mouse_move(at.x, at.y);
    robot.mouse_down();
    for _ in 0..24 {
        robot.advance_time(FRAME);
    }
    let pressed = look(robot, at);
    robot.mouse_move(at.x, at.y + 300.0);
    robot.mouse_up();
    robot.wait_for_motion();
    let after = look(robot, at);
    assert!(rest.light < 0.01 && rest.swell < 1.001, "{name}: {rest:?}");
    assert!(pressed.light > 0.3, "{name}: {pressed:?}");
    assert!(pressed.swell > 1.005, "{name}: {pressed:?}");
    assert!(
        after.light < 0.01 && after.swell < 1.001,
        "{name}: {after:?}"
    );
}

#[test]
fn bars_bubbles_and_buttons_light_up_and_swell_under_a_finger() {
    let mut robot = app();
    for tag in ["open-search-btn", "chat-menu-btn", "chat-header-info"] {
        let at = robot.find_by_tag(tag).center().expect(tag);
        assert_answers(&mut robot, at, tag);
    }
    for text in ["Work", SENT] {
        let at = robot.find_by_text(text).center().expect(text);
        assert_answers(&mut robot, at, text);
    }
}

#[test]
fn message_and_album_glass_follow_the_sender_side_of_the_group() {
    let mut snapshot = conversation();
    let template = snapshot.active_messages.remove(0);
    for (id, text, outgoing, album) in [
        (1, "Incoming", false, false),
        (2, "Shared album", false, true),
        (3, "", false, true),
        (4, "First reply", true, false),
        (5, "Second reply", true, false),
    ] {
        let mut message = template.clone();
        message.id = id;
        message.text = text.into();
        message.outgoing = outgoing;
        if album {
            message.grouped_id = Some(1);
            message.attachment = Some(MessageAttachment::Photo {
                bytes: None,
                width: 800,
                height: 600,
                caption: String::new(),
                downloading: false,
                spoiler: false,
            });
        }
        snapshot.active_messages.push(message);
    }
    let mut robot = render(snapshot, |_| {});
    robot.set_viewport(390, 844);
    robot.wait_for_motion();
    for (text, expected) in [
        ("Incoming", [16.0, 16.0, 16.0, 4.0]),
        ("Shared album", [4.0, 16.0, 16.0, 4.0]),
        ("First reply", [16.0, 16.0, 4.0, 16.0]),
        ("Second reply", [16.0, 4.0, 4.0, 16.0]),
    ] {
        let at = robot.find_by_text(text).center().expect(text);
        let corners = glass::read_glass(&mut robot, at, |effect| {
            let (_, shape) = effect.placeholder_outline()?;
            Some(shape.radii().clockwise())
        });
        assert_eq!(corners, expected, "{text}");
    }
}
