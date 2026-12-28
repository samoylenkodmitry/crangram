//! The backdrop of floating headers.

use cranpose::prelude::{Alignment, Box, BoxSpec, Brush, Dp, Modifier, composable};
use cranpose_ui_graphics::{GradientBlurDirection, GradientBlurLevels, GradientBlurProfile};

use crate::theme::CrangramPalette;

const HEADER_BLUR: Dp = Dp(12.0);

/// The measured height includes the safe area and any search or pinned rows.
/// Keep text out of the glass until the last control ends. The blur then
/// falls to zero over one radius, before the first line of content.
#[composable]
pub(crate) fn HeaderBlur(header_height: f32, palette: CrangramPalette) {
    if header_height <= 0.0 {
        return;
    }
    let height = header_height + HEADER_BLUR.0;
    let tint = palette.window_bg;
    Box(
        Modifier::empty()
            .fill_max_width()
            .height(height)
            .align(Alignment::TOP_CENTER)
            .hide_from_accessibility()
            .backdrop_gradient_blur(
                HEADER_BLUR,
                Dp(0.0),
                GradientBlurDirection::TopToBottom,
                GradientBlurProfile {
                    ramp_start: header_height / height,
                    ramp_end: 1.0,
                    levels: GradientBlurLevels::SharpAndHalf,
                },
            )
            .draw_behind(move |scope| {
                scope.draw_rect(Brush::vertical_gradient(
                    vec![tint, tint.with_alpha(0.0)],
                    0.0,
                    scope.size().height,
                ));
            }),
        BoxSpec::default(),
        || {},
    );
}
