//! The backdrop of floating headers.

use coroflow::FlowExt;
use cranpose::prelude::{
    Alignment, Box, BoxSpec, Dp, LazyListState, Modifier, MutableState, composable,
};
use cranpose_animation::animateFloatAsState;
use cranpose_coroflow::{CollectFlow, snapshotFlow};
use cranpose_ui_graphics::{GradientBlurDirection, GradientBlurLevels, GradientBlurProfile};

use crate::motion::colour_shift;

const BLUR: Dp = Dp(14.0);
// The blur fades over this much room under the words, so it ends in no visible line.
const FADES: f32 = 46.0;
const GONE: f32 = 0.004;

/// Which way a list grows from its first row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListGrows {
    Down,
    Up,
}

/// Where the words of a header lie that have no glass under them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HeaderWords {
    /// Where the controls start, under the system bar.
    pub(crate) controls_top: f32,
    /// How far the words reach below that.
    pub(crate) height: f32,
}

impl HeaderWords {
    /// One line, as the names of the folders.
    pub(crate) fn line(controls_top: f32) -> Self {
        Self {
            controls_top,
            height: 32.0,
        }
    }

    /// The name of a chat with a line under it.
    pub(crate) fn title(controls_top: f32) -> Self {
        Self {
            controls_top,
            height: 50.0,
        }
    }
}

/// The backdrop of a header over `list`. It comes in when rows slide under the header.
#[composable]
pub(crate) fn ListVeil(list: LazyListState, grows: ListGrows, words: HeaderWords) {
    let is_covered = match grows {
        ListGrows::Down => list.can_scroll_backward(),
        ListGrows::Up => list.can_scroll_forward(),
    };
    HeaderVeil(is_covered, words);
}

/// Tells `is_covered` whether rows of `list` lie under the header. Lists that take turns under one
/// header share its veil.
#[composable]
pub(crate) fn ReportCover(list: LazyListState, is_covered: MutableState<bool>) {
    CollectFlow(
        (),
        snapshotFlow(move || list.can_scroll_backward()).distinct_until_changed(),
        move |covered| is_covered.set(covered),
    );
}

/// Blurs what passes under the status bar and the header. The blur is whole under the status bar
/// and grows thin towards its lower end.
#[composable]
pub(crate) fn HeaderVeil(is_covered: bool, words: HeaderWords) {
    let strength = animateFloatAsState(f32::from(is_covered), colour_shift(), "header veil").get();
    if strength < GONE {
        return;
    }
    let HeaderWords {
        controls_top,
        height,
    } = words;
    let blurred = controls_top + height + FADES;
    Box(
        Modifier::empty()
            .fill_max_width()
            .align(Alignment::TOP_CENTER)
            .hide_from_accessibility()
            .height(blurred)
            .backdrop_gradient_blur(
                Dp(BLUR.0 * strength),
                Dp(0.0),
                GradientBlurDirection::TopToBottom,
                GradientBlurProfile {
                    ramp_start: controls_top / blurred,
                    ramp_end: 1.0,
                    levels: GradientBlurLevels::Gaussian,
                },
            ),
        BoxSpec::default(),
        || {},
    );
}
