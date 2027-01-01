//! Exercises the glass panel: what a slider changes, what is saved and what the app draws.

#![cfg(feature = "preview")]

#[path = "support/glass.rs"]
mod glass;
#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::rc::Rc;

use coroflow::{MutableStateFlow, TestScheduler};
use crangram_client::ClientCommand;
use crangram_ui::PreviewCommands;
use cranpose::{
    LayoutBox,
    prelude::{Key, KeyEvent},
};
use cranpose_ui_graphics::RenderEffect;
use glass::glass_number;
use scroll::scroll_to;
use support::{DRAFT, Robot, SENT, conversation, render, render_commands};

// The slot of the dispersion in the shader of a glass in Cranpose.
const DISPERSION: usize = 95;

// The slot of the saturation in the shader of a glass.
const SATURATION: usize = 18;

// The shipped values of all surfaces.
const SHIPPED_SATURATION: f32 = 1.6;
const SHIPPED_DISPERSION: f32 = 0.2;

// The value of clear glass.
const CLEAR_SATURATION: f32 = 1.05;

const FRAME: u64 = 16_666_667;

struct Screen {
    robot: Robot,
    saved: MutableStateFlow<String>,
    time: Rc<TestScheduler>,
}

/// A wide window with an open chat. The app starts with the glass of `saved`.
fn app(saved: &str) -> Screen {
    let saved = MutableStateFlow::new(saved.to_owned());
    let time = Rc::new(TestScheduler::new());
    let commands = PreviewCommands::new(|_| {}).with_glass(saved.clone());
    let mut robot = render_commands(conversation(), commands, Some(Rc::clone(&time)));
    robot.set_viewport(1100, 800);
    let mut screen = Screen { robot, saved, time };
    screen.settle();
    screen
}

impl Screen {
    fn tap(&mut self, tag: &str) {
        assert!(self.robot.find_by_tag(tag).click(), "no {tag} on screen");
        self.settle();
    }

    fn open_panel(&mut self) {
        self.tap("open-menu-btn");
        self.tap("open-settings-btn");
        scroll_to(&mut self.robot, "settings-tune-glass", 600.0);
        self.tap("settings-tune-glass");
    }

    /// Closes the open dialog.
    fn leave(&mut self) {
        let escape = KeyEvent::key_down(Key::Escape, "");
        assert!(self.robot.shell_mut().on_key_event(&escape));
        self.settle();
    }

    fn choose(&mut self, surface: &str) {
        assert!(self.robot.find_by_text(surface).click(), "no {surface} tab");
        self.settle();
    }

    /// Pulls the thumb of a slider from the share `from` of its track to the right end.
    fn pull_to_end(&mut self, tag: &str, from: f32) {
        let track = self.robot.find_by_tag(tag).bounds().expect("a slider");
        let half_thumb = 18.5;
        let y = track.y + track.height * 0.5;
        let start = track.x + half_thumb + (track.width - 2.0 * half_thumb) * from;
        self.robot.drag(start, y, track.x + track.width, y);
        self.settle();
    }

    /// One number of the smallest glass under `text`.
    fn drawn(&mut self, text: &str, slot: usize) -> f32 {
        let at = self.robot.find_by_text(text).center().expect("text");
        glass_number(&mut self.robot, at, slot)
    }

    /// One number of the glass of the search button, which is a bar.
    fn drawn_by_bar(&mut self, slot: usize) -> f32 {
        let button = self.robot.find_by_tag("open-search-btn").center();
        glass_number(&mut self.robot, button.expect("the button"), slot)
    }

    // Runs the frames and the view models until both rest. A touch stirs the wallpaper for about
    // three seconds.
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

// The blur of every glass. The lens itself may smooth two pixels.
fn collect_blurs(node: &LayoutBox, blurs: &mut Vec<f32>) {
    let layer = node.node_data.modifier_slices().graphics_layer();
    if let Some(effect) = layer
        .as_ref()
        .and_then(|layer| layer.backdrop_effect.as_ref())
    {
        blurs.push(blur(effect));
    }
    for child in &node.children {
        collect_blurs(child, blurs);
    }
}

fn blur(effect: &RenderEffect) -> f32 {
    match effect {
        RenderEffect::Blur { radius_x, .. } => *radius_x,
        RenderEffect::Chain { first, second } => blur(first).max(blur(second)),
        _ => 0.0,
    }
}

#[test]
fn a_slider_changes_the_glass_of_the_chosen_surface_and_the_app_keeps_it() {
    let mut screen = app("");
    let bar = screen.drawn_by_bar(DISPERSION);
    screen.open_panel();
    assert!(!screen.robot.find_by_tag("settings-tune-glass").exists());
    screen.choose("Bubbles");
    screen.pull_to_end("glass-dispersion", SHIPPED_DISPERSION);
    assert_eq!(screen.drawn(SENT, DISPERSION), 1.0);
    assert_eq!(screen.drawn_by_bar(DISPERSION), bar);
    assert_eq!(screen.saved.value(), "bubbles.dispersion = 1.000\n");
}

#[test]
fn the_shipped_glass_blurs_nothing() {
    let mut screen = app("");
    let mut blurs = Vec::new();
    screen.robot.shell_mut().with_layout_tree(|tree| {
        collect_blurs(tree.expect("a laid out screen").root(), &mut blurs);
    });
    assert!(blurs.len() > 6, "bars, bubbles and buttons are on screen");
    assert!(blurs.iter().all(|blur| *blur <= 2.0), "{blurs:?}");
}

#[test]
fn all_surfaces_take_the_value_of_one_slider() {
    let mut screen = app("");
    screen.open_panel();
    screen.pull_to_end("glass-dispersion", SHIPPED_DISPERSION);
    assert_eq!(screen.drawn(SENT, DISPERSION), 1.0);
    assert_eq!(screen.drawn_by_bar(DISPERSION), 1.0);
    assert_eq!(screen.saved.value().lines().count(), 5);
}

#[test]
fn the_app_starts_with_the_saved_glass_and_skips_what_it_cannot_read() {
    let mut screen = app(
        "bubbles.saturation = 2.5\nbars.saturation = NaN\nbubbles.colour = 4\nwords\n\
         cards.saturation = 99",
    );
    assert_eq!(screen.drawn(SENT, SATURATION), 2.5);
    assert_eq!(screen.drawn_by_bar(SATURATION), SHIPPED_SATURATION);
    screen.open_panel();
    screen.choose("Cards");
    assert!(
        screen.robot.find_by_text("3.00").exists(),
        "a value stays in range"
    );
}

#[test]
fn compare_shows_the_original_glass_and_changes_no_value() {
    let mut screen = app("bubbles.saturation = 2.5");
    screen.open_panel();
    screen.tap("glass-compare");
    assert_eq!(screen.drawn(SENT, SATURATION), SHIPPED_SATURATION);
    screen.tap("glass-panel-close");
    assert_eq!(screen.drawn(SENT, SATURATION), 2.5);
    assert_eq!(screen.saved.value(), "bubbles.saturation = 2.5");
}

#[test]
fn a_value_and_then_a_whole_surface_go_back_to_the_original() {
    let mut screen = app("bubbles.dispersion = 0.9\nbubbles.saturation = 2.5\nbars.blur = 20");
    screen.open_panel();
    screen.choose("Bubbles");
    screen.tap("glass-restore-dispersion");
    assert_eq!(screen.drawn(SENT, DISPERSION), SHIPPED_DISPERSION);
    assert_eq!(screen.drawn(SENT, SATURATION), 2.5);
    screen.tap("glass-reset");
    assert_eq!(screen.drawn(SENT, SATURATION), SHIPPED_SATURATION);
    assert_eq!(screen.saved.value(), "bars.blur = 20.000\n");
}

#[test]
fn clear_glass_keeps_the_numbers_of_tinted_glass_and_stays_after_a_restart() {
    let mut screen = app("bubbles.saturation = 2.500\n");
    screen.tap("open-menu-btn");
    screen.tap("open-settings-btn");
    scroll_to(&mut screen.robot, "settings-tune-glass", 600.0);
    screen.choose("Water drops");
    screen.leave();
    assert_eq!(screen.drawn_by_bar(SATURATION), CLEAR_SATURATION);
    let saved = screen.saved.value();
    assert_eq!(saved, "bubbles.saturation = 2.500\nstyle = clear\n");
    drop(screen);

    let mut screen = app(&saved);
    assert_eq!(screen.drawn(SENT, SATURATION), CLEAR_SATURATION);
    screen.tap("open-menu-btn");
    screen.tap("open-settings-btn");
    scroll_to(&mut screen.robot, "settings-tune-glass", 600.0);
    screen.choose("Liquid glass");
    screen.leave();
    assert_eq!(screen.drawn_by_bar(SATURATION), SHIPPED_SATURATION);
    assert_eq!(screen.saved.value(), "bubbles.saturation = 2.500\n");
}

#[test]
fn the_sliders_change_the_glass_in_use_alone() {
    let mut screen = app("style = clear");
    screen.open_panel();
    screen.choose("Bubbles");
    screen.pull_to_end("glass-dispersion", SHIPPED_DISPERSION);
    assert_eq!(screen.drawn(SENT, DISPERSION), 1.0);
    assert_eq!(
        screen.saved.value(),
        "clear.bubbles.dispersion = 1.000\nstyle = clear\n"
    );
    screen.tap("glass-reset");
    assert_eq!(screen.drawn(SENT, DISPERSION), SHIPPED_DISPERSION);
    assert_eq!(screen.saved.value(), "style = clear\n");
}

#[test]
fn the_panel_covers_the_whole_width_of_a_phone() {
    let mut screen = app("");
    screen.open_panel();
    let beside = screen.robot.find_by_tag("glass-panel").bounds();
    assert_eq!(beside.expect("a panel").width, 400.0);
    screen.robot.set_viewport(440, 956);
    screen.settle();
    let panel = screen.robot.find_by_tag("glass-panel").bounds();
    assert_eq!(panel.expect("a panel").width, 432.0);
}

#[test]
fn the_panel_folds_and_escape_closes_it() {
    let commands = Rc::new(std::cell::RefCell::new(Vec::<ClientCommand>::new()));
    let sent = Rc::clone(&commands);
    let mut robot = render(conversation(), move |command| {
        sent.borrow_mut().push(command);
    });
    robot.set_viewport(1100, 800);
    robot.wait_for_motion();
    assert!(robot.find_by_text(DRAFT).exists());
    for tag in [
        "open-menu-btn",
        "open-settings-btn",
        "settings-tune-glass",
        "glass-panel-fold",
    ] {
        scroll_to(&mut robot, tag, 600.0);
        assert!(robot.find_by_tag(tag).click(), "no {tag} on screen");
        robot.wait_for_motion();
    }
    assert!(!robot.find_by_tag("glass-dispersion").exists());
    assert!(robot.find_by_tag("glass-panel").exists());
    commands.borrow_mut().clear();
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("glass-panel").exists());
    assert_eq!(commands.borrow().len(), 0, "the chat stays open");
}
