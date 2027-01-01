//! Exercises the choice of the background and of the glass colour, and the tiles that a tap turns.

#![cfg(feature = "preview")]

#[path = "support/glass.rs"]
mod glass;
#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{rc::Rc, sync::Arc};

use coroflow::{MutableStateFlow, TestScheduler};
use crangram_ui::PreviewCommands;
use cranpose::{LayoutBox, prelude::Point};
use cranpose_ui_graphics::{RenderEffect, RuntimeShader};
use glass::glass_number;
use naga::{
    ShaderStage,
    back::glsl,
    proc::BoundsCheckPolicies,
    valid::{Capabilities, ValidationFlags, Validator},
};
use scroll::scroll_to;
use support::{Robot, SENT, conversation, render, render_commands};

const FRAME: u64 = 16_666_667;
const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 800.0;

const BACKGROUNDS: [&str; 17] = [
    "water",
    "silk",
    "marble",
    "mercury",
    "pearl",
    "walnut",
    "leather",
    "sand",
    "amethyst",
    "ice",
    "lava",
    "rain",
    "tiles",
    "mosaic",
    "snow",
    "christmas",
    "lake",
];

// Where a wallpaper counts the taps on its squares: five in a row, each 80 points wide here.
const FIRST_SQUARE: usize = 24;
const SQUARE: f32 = 80.0;

// The slots of the tint in the shader of a glass.
const GLASS_TINT: [usize; 3] = [14, 15, 16];

struct Screen {
    robot: Robot,
    saved: MutableStateFlow<String>,
    time: Rc<TestScheduler>,
}

/// A phone with an open chat. The app starts with the look of `saved`.
fn app(saved: &str) -> Screen {
    let saved = MutableStateFlow::new(saved.to_owned());
    let time = Rc::new(TestScheduler::new());
    let commands = PreviewCommands::new(|_| {}).with_appearance(saved.clone());
    let mut robot = render_commands(conversation(), commands, Some(Rc::clone(&time)));
    robot.set_viewport(WIDTH as u32, HEIGHT as u32);
    let mut screen = Screen { robot, saved, time };
    screen.settle();
    screen
}

impl Screen {
    fn tap(&mut self, tag: &str) {
        assert!(self.robot.find_by_tag(tag).click(), "no {tag} on screen");
        self.settle();
    }

    /// Opens the settings and taps `tag` there, however far down it lies.
    fn choose(&mut self, tag: &str) {
        self.tap("chat-back");
        self.tap("open-menu-btn");
        self.tap("open-settings-btn");
        scroll_to(&mut self.robot, tag, HEIGHT * 0.75);
        self.tap(tag);
    }

    fn wallpaper(&mut self) -> Arc<RuntimeShader> {
        wallpaper(&mut self.robot)
    }

    /// The squares that taps changed, with their counts.
    fn turned(&mut self) -> Vec<(usize, f32)> {
        let shader = self.wallpaper();
        let squares = shader.uniforms().iter().skip(FIRST_SQUARE).take(80);
        squares
            .copied()
            .enumerate()
            .filter(|(_, taps)| *taps > 0.0)
            .collect()
    }

    fn bubble_tint(&mut self) -> [f32; 3] {
        let at = self.robot.find_by_text(SENT).center().expect("a message");
        GLASS_TINT.map(|slot| glass_number(&mut self.robot, at, slot))
    }

    fn settle(&mut self) {
        for _ in 0..600 {
            self.time.advance_until_idle();
            self.robot.advance_time(FRAME);
            if !self.robot.shell_mut().has_active_animations() {
                return;
            }
        }
        panic!("the app still moves after ten seconds");
    }
}

/// The shader of the wallpaper behind the open page.
fn wallpaper(robot: &mut Robot) -> Arc<RuntimeShader> {
    let mut found = Vec::new();
    robot.shell_mut().with_layout_tree(|tree| {
        collect(tree.expect("a laid out screen").root(), &mut found);
    });
    let first = Arc::clone(found.first().expect("a wallpaper"));
    assert!(
        found.iter().all(|other| other.source() == first.source()),
        "one background at a time"
    );
    first
}

// The wallpapers that fill the window. The small pictures in the settings are not among them.
fn collect(node: &LayoutBox, found: &mut Vec<Arc<RuntimeShader>>) {
    let layer = node.node_data.modifier_slices().graphics_layer();
    if let Some(RenderEffect::Shader { shader }) = layer
        .as_ref()
        .and_then(|layer| layer.render_effect.as_ref())
        && shader.source().contains("fn surface(place: Place)")
        && node.rect.width >= WIDTH
    {
        found.push(Arc::clone(shader));
    }
    for child in &node.children {
        collect(child, found);
    }
}

#[test]
fn a_chosen_background_shows_at_once_and_after_a_restart() {
    for name in ["marble", "lake"] {
        let mut screen = app("");
        let shipped = screen.wallpaper();
        screen.choose(&format!("backdrop-{name}"));
        let chosen = screen.wallpaper();
        assert_ne!(chosen.source(), shipped.source());
        let saved = screen.saved.value();
        assert_eq!(
            saved,
            format!("backdrop = {name}\ntint = blue\nswipe_right = menu\nswipe_left = archive\n")
        );
        drop(screen);
        assert_eq!(app(&saved).wallpaper().source(), chosen.source());
    }
}

#[test]
fn a_tint_colours_the_glass_and_stays_after_a_restart() {
    let [red, _, blue] = app("").bubble_tint();
    assert!(blue > red, "the shipped glass is blue");

    let mut screen = app("backdrop = sand");
    screen.choose("glass-tint-coral");
    let saved = screen.saved.value();
    assert_eq!(
        saved,
        "backdrop = sand\ntint = coral\nswipe_right = menu\nswipe_left = archive\n"
    );
    drop(screen);
    let [red, _, blue] = app(&saved).bubble_tint();
    assert!(red > blue, "coral glass is red");
}

#[test]
fn custom_swipe_choices_survive_a_tint_change() {
    let mut screen = app("backdrop = sand\nswipe_right = pin\nswipe_left = mute\n");
    screen.choose("glass-tint-coral");
    let saved = screen.saved.value();
    assert_eq!(
        saved,
        "backdrop = sand\ntint = coral\nswipe_right = pin\nswipe_left = mute\n"
    );
    drop(screen);
    let [red, _, blue] = app(&saved).bubble_tint();
    assert!(red > blue, "coral glass is red");
}

#[test]
fn an_unknown_background_leaves_the_known_tint() {
    let shipped = wallpaper(&mut render(conversation(), |_| {}));
    let rose = app("tint = rose").bubble_tint();
    let mut screen = app("backdrop = plasma\ntint = rose\nwords");
    assert_eq!(screen.wallpaper().source(), shipped.source());
    assert_eq!(screen.bubble_tint(), rose);
}

#[test]
fn a_tap_on_a_free_tile_turns_this_tile_alone() {
    let mut screen = app("backdrop = tiles");
    assert_eq!(screen.turned(), []);
    // The third tile of the fifth row.
    let tile = Point::new(2.5 * SQUARE, 4.5 * SQUARE);
    screen.robot.click_at(tile.x, tile.y);
    screen.settle();
    assert_eq!(screen.turned(), [(22, 1.0)]);
    screen.robot.click_at(tile.x, tile.y);
    screen.robot.click_at(tile.x, tile.y);
    screen.settle();
    assert_eq!(screen.turned(), [(22, 3.0)]);
}

#[test]
fn a_button_and_a_scroll_turn_no_tile() {
    let mut screen = app("backdrop = tiles");
    screen.robot.drag(200.0, 360.0, 200.0, 240.0);
    screen.settle();
    assert_eq!(screen.turned(), [], "a scroll");
    screen.tap("chat-menu-btn");
    assert_eq!(screen.turned(), [], "a button");
}

#[test]
fn a_tap_on_a_message_turns_no_tile() {
    let mut screen = app("backdrop = tiles");
    assert!(screen.robot.find_by_text(SENT).click(), "no message");
    screen.settle();
    assert_eq!(screen.turned(), [], "a message");
}

#[test]
fn a_tap_on_a_blank_part_of_a_page_turns_no_tile() {
    let mut screen = app("backdrop = tiles");
    let title = screen.robot.find_by_text("Chat").bounds().expect("a title");
    screen
        .robot
        .click_at(title.x + title.width + 4.0, title.y + title.height * 0.5);
    screen.settle();
    assert_eq!(screen.turned(), [], "the bar of the chat");

    screen.tap("chat-back");
    screen.tap("open-menu-btn");
    screen.tap("open-settings-btn");
    scroll_to(&mut screen.robot, "glass-tint-blue", HEIGHT * 0.75);
    let caption = screen.robot.find_by_text("Glass colour").bounds();
    let caption = caption.expect("a caption");
    let middle = caption.y + caption.height * 0.5;
    for x in [caption.x + 4.0, WIDTH * 0.6] {
        screen.robot.click_at(x, middle);
        screen.settle();
        assert!(screen.robot.find_by_text("Glass colour").exists());
        assert_eq!(screen.turned(), [], "the settings at {x}");
    }
    let sheet = screen
        .robot
        .find_by_tag("settings-sheet")
        .bounds()
        .expect("settings overlay");
    assert!(sheet.y > 0.0);
    screen.robot.click_at(WIDTH * 0.5, sheet.y * 0.5);
    screen.settle();
    assert!(!screen.robot.find_by_tag("settings-sheet").exists());
    assert_eq!(screen.turned(), [], "dismissing settings");
}

#[test]
fn a_wide_window_turns_the_tile_under_the_pointer() {
    let mut screen = app("backdrop = tiles");
    screen.robot.set_viewport(1100, 800);
    screen.settle();
    // The tiles are 160 points wide here and their rows run along the width.
    screen.robot.click_at(5.5 * 160.0, 2.5 * 160.0);
    screen.settle();
    assert_eq!(screen.turned(), [(27, 1.0)]);
}

// The app draws with Vulkan, Metal, Direct3D or OpenGL. The last one refuses most.
#[test]
fn every_background_is_a_shader_that_opengl_takes() {
    for name in BACKGROUNDS {
        let shader = app(&format!("backdrop = {name}")).wallpaper();
        let module = naga::front::wgsl::parse_str(shader.source())
            .unwrap_or_else(|error| panic!("{name}: {}", error.emit_to_string(shader.source())));
        let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let options = glsl::Options {
            version: glsl::Version::new_gles(300),
            ..glsl::Options::default()
        };
        let entry = glsl::PipelineOptions {
            shader_stage: ShaderStage::Fragment,
            entry_point: "effect_fs".into(),
            multiview: None,
        };
        let mut text = String::new();
        glsl::Writer::new(
            &mut text,
            &module,
            &info,
            &options,
            &entry,
            BoundsCheckPolicies::default(),
        )
        .and_then(|mut writer| writer.write())
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(text.contains("void main"), "{name}");
    }
}
