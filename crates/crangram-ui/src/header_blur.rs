//! The backdrop of floating headers.

use cranpose::{
    liquid::LiquidScrollEdge,
    prelude::{Alignment, Box, BoxSpec, Brush, Dp, LazyListState, Modifier, composable},
};
use cranpose_animation::animateFloatAsState;
use cranpose_ui_graphics::{GradientBlurDirection, GradientBlurLevels, GradientBlurProfile};

use crate::{live_glass::is_clear, motion::colour_shift, theme::CrangramPalette};

const BAR_BLUR: Dp = Dp(12.0);

/// The measured height includes the safe area and any search or pinned rows.
/// Keep text out of the glass until the last control ends. The blur then
/// falls to zero over one radius, before the first line of content.
#[composable]
pub(crate) fn HeaderBlur(header_height: f32, palette: CrangramPalette) {
    BarBlur(LiquidScrollEdge::Top, header_height, 1.0, palette);
}

/// Which way a list grows from its first row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListGrows {
    Down,
    Up,
}

/// The backdrop of a bar over the end of `list`. Clear glass leaves the background alone until rows
/// slide under the bar.
#[composable]
pub(crate) fn ListVeil(
    list: LazyListState,
    grows: ListGrows,
    edge: LiquidScrollEdge,
    bar_height: f32,
    palette: CrangramPalette,
) {
    if !is_clear() {
        match edge {
            LiquidScrollEdge::Top => HeaderBlur(bar_height, palette),
            LiquidScrollEdge::Bottom => crate::glass::ScrollEdgeOverlay(edge, bar_height + 12.0),
        }
        return;
    }
    let is_start = (edge == LiquidScrollEdge::Top) == (grows == ListGrows::Down);
    let is_covered = if is_start {
        list.can_scroll_backward()
    } else {
        list.can_scroll_forward()
    };
    let strength = animateFloatAsState(f32::from(is_covered), colour_shift(), "list veil").get();
    if strength > 0.004 {
        BarBlur(edge, bar_height, strength, palette);
    }
}

/// The transition starts at the measured inner edge of the floating controls.
#[composable]
pub(crate) fn BarBlur(
    edge: LiquidScrollEdge,
    bar_height: f32,
    strength: f32,
    palette: CrangramPalette,
) {
    if bar_height <= 0.0 {
        return;
    }
    let height = bar_height + BAR_BLUR.0;
    let tint = palette.window_bg.with_alpha(strength);
    let clear = tint.with_alpha(0.0);
    let (alignment, direction, colors) = match edge {
        LiquidScrollEdge::Top => (
            Alignment::TOP_CENTER,
            GradientBlurDirection::TopToBottom,
            [tint, clear],
        ),
        LiquidScrollEdge::Bottom => (
            Alignment::BOTTOM_CENTER,
            GradientBlurDirection::BottomToTop,
            [clear, tint],
        ),
    };
    Box(
        Modifier::empty()
            .fill_max_width()
            .height(height)
            .align(alignment)
            .hide_from_accessibility()
            .backdrop_gradient_blur(
                Dp(BAR_BLUR.0 * strength),
                Dp(0.0),
                direction,
                GradientBlurProfile {
                    ramp_start: bar_height / height,
                    ramp_end: 1.0,
                    levels: GradientBlurLevels::SharpAndHalf,
                },
            )
            .draw_behind(move |scope| {
                scope.draw_rect(Brush::vertical_gradient(
                    colors.to_vec(),
                    0.0,
                    scope.size().height,
                ));
            }),
        BoxSpec::default(),
        || {},
    );
}
