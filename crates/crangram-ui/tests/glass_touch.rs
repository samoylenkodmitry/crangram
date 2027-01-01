//! Every glass of the app answers a finger by itself, and its water swings with a moving list.

#![cfg(feature = "preview")]

#[path = "support/glass.rs"]
mod glass;
mod support;

use coroflow::MutableStateFlow;
use crangram_client::{AppSnapshot, ChatMessage, MessageAttachment};
use crangram_ui::PreviewCommands;
use cranpose::{
    LayoutBox,
    prelude::{Point, PointerSource},
};
use cranpose_ui_graphics::GLASS_SLOSH_UNIFORMS;
use glass::glass_number;
use support::{Robot, SENT, conversation, render, render_commands};

const FRAME: u64 = 16_666_667;
const WIDTH: u32 = 390;
// The slot of the strength of the light under a finger in the shader of a glass.
const TOUCH_LIGHT: usize = 120;

fn app() -> Robot {
    let mut snapshot = conversation();
    snapshot.dialogs[0].unread_count = 0;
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
    let at = robot.find_by_text(SENT).center().expect(SENT);
    assert_answers(&mut robot, at, SENT);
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
                still: crangram_client::PhotoStill::Preview,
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

fn long_chat() -> AppSnapshot {
    let mut snapshot = conversation();
    let sample = snapshot.active_messages.remove(0);
    snapshot.active_messages = (1..=40)
        .map(|id| ChatMessage {
            id,
            text: format!("History item {id}."),
            outgoing: id % 2 == 0,
            ..sample.clone()
        })
        .collect();
    snapshot
}

fn clear_chat() -> Robot {
    let saved = MutableStateFlow::new("style = clear".to_owned());
    let commands = PreviewCommands::new(|_| {}).with_glass(saved);
    let mut robot = render_commands(long_chat(), commands, None);
    robot.set_viewport(WIDTH, 844);
    robot.shell_mut().set_pointer_source(PointerSource::Touch);
    robot.wait_for_motion();
    robot
}

// How far the water in the bubble of message `id` ran from its place, with its speed.
fn swing(robot: &mut Robot, id: i64) -> f32 {
    let text = format!("History item {id}.");
    let at = robot.find_by_text(&text).center().expect("a message");
    GLASS_SLOSH_UNIFORMS
        .map(|slot| glass_number(robot, at, slot).abs())
        .into_iter()
        .sum()
}

// Drags the chat down by 12 dp a frame. Returns the largest swing of the bubble of message `id`.
fn drag(robot: &mut Robot, id: i64) -> f32 {
    let x = WIDTH as f32 / 2.0;
    robot.mouse_move(x, 300.0);
    robot.mouse_down();
    let mut most = 0.0_f32;
    for step in 1..=12_u8 {
        robot.mouse_move(x, 300.0 + 12.0 * f32::from(step));
        robot.advance_time(FRAME);
        most = most.max(swing(robot, id));
    }
    robot.mouse_up();
    most
}

#[test]
fn a_bubble_swings_with_the_list_and_rests_after_it() {
    let mut robot = clear_chat();
    assert!(swing(&mut robot, 36) < 0.001, "still water at rest");
    let most = drag(&mut robot, 36);
    assert!(most > 0.2, "the water runs with the list: {most}");
    robot.wait_for_motion();
    let left = swing(&mut robot, 36);
    assert!(left < 0.001, "the water settles: {left}");
}
