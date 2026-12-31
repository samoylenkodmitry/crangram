//! The backdrop of floating headers.

use cranpose::{
    liquid::LiquidScrollEdge,
    prelude::{Alignment, Box, BoxSpec, Brush, Dp, Modifier, composable},
};
use cranpose_ui_graphics::{GradientBlurDirection, GradientBlurLevels, GradientBlurProfile};

use crate::theme::CrangramPalette;

const BAR_BLUR: Dp = Dp(12.0);

/// The measured height includes the safe area and any search or pinned rows.
/// Keep text out of the glass until the last control ends. The blur then
/// falls to zero over one radius, before the first line of content.
#[composable]
pub(crate) fn HeaderBlur(header_height: f32, palette: CrangramPalette) {
    BarBlur(LiquidScrollEdge::Top, header_height, palette);
}

/// The transition starts at the measured inner edge of the floating controls.
#[composable]
pub(crate) fn BarBlur(edge: LiquidScrollEdge, bar_height: f32, palette: CrangramPalette) {
    if bar_height <= 0.0 {
        return;
    }
    let height = bar_height + BAR_BLUR.0;
    let tint = palette.window_bg;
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
                BAR_BLUR,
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
