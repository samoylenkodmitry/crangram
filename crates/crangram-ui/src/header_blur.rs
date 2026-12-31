//! The backdrop of floating headers.

use cranpose::prelude::{Alignment, Box, BoxSpec, Brush, Dp, LazyListState, Modifier, composable};
use cranpose_animation::animateFloatAsState;
use cranpose_ui_graphics::{GradientBlurDirection, GradientBlurLevels, GradientBlurProfile};

use crate::{motion::colour_shift, theme::CrangramPalette};

const BLUR: Dp = Dp(12.0);
// The part of the status bar over which the blur stays whole.
const WHOLE: f32 = 0.4;
// The blur ends this far past the top of the controls, so the glass of a control bends sharp rows.
const BLURRED: f32 = 26.0;
// The shade keeps the plain words of a header readable. It is whole beside them and ends this far
// under them.
const SHADE_ENDS: f32 = 34.0;
const SHADE: f32 = 0.78;
const SHADE_STEPS: usize = 16;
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
pub(crate) fn ListVeil(
    list: LazyListState,
    grows: ListGrows,
    words: HeaderWords,
    palette: CrangramPalette,
) {
    let is_covered = match grows {
        ListGrows::Down => list.can_scroll_backward(),
        ListGrows::Up => list.can_scroll_forward(),
    };
    HeaderVeil(is_covered, words, palette);
}

/// Blurs what passes under the status bar and shades what passes under the controls.
#[composable]
pub(crate) fn HeaderVeil(is_covered: bool, words: HeaderWords, palette: CrangramPalette) {
    let strength = animateFloatAsState(f32::from(is_covered), colour_shift(), "header veil").get();
    if strength < GONE {
        return;
    }
    let HeaderWords {
        controls_top,
        height,
    } = words;
    let blurred = controls_top + BLURRED;
    let edge = Modifier::empty()
        .fill_max_width()
        .align(Alignment::TOP_CENTER)
        .hide_from_accessibility();
    Box(
        edge.clone().height(blurred).backdrop_gradient_blur(
            Dp(BLUR.0 * strength),
            Dp(0.0),
            GradientBlurDirection::TopToBottom,
            GradientBlurProfile {
                ramp_start: WHOLE * controls_top / blurred,
                ramp_end: 1.0,
                levels: GradientBlurLevels::Gaussian,
            },
        ),
        BoxSpec::default(),
        || {},
    );
    let shaded = controls_top + height;
    let shade = move |at: f32| {
        let way = ((at - shaded) / SHADE_ENDS).clamp(0.0, 1.0);
        // It eases out at both ends, so no line shows where it ends.
        let left = 1.0 - way * way * (3.0 - 2.0 * way);
        palette.window_bg.with_alpha(SHADE * strength * left)
    };
    Box(
        edge.height(shaded + SHADE_ENDS).draw_behind(move |scope| {
            let height = scope.size().height;
            let colors = (0..=SHADE_STEPS)
                .map(|step| shade(height * step as f32 / SHADE_STEPS as f32))
                .collect();
            scope.draw_rect(Brush::vertical_gradient(colors, 0.0, height));
        }),
        BoxSpec::default(),
        || {},
    );
}
