//! A round picture inside a drop of glass.

use cranpose::prelude::*;

use crate::{
    icons::{IconKind, VectorIcon},
    line_icons::LineIcon,
    live_glass::is_clear,
    theme::CrangramPalette,
    widgets::{Avatar, AvatarSpec},
};

/// The picture of `spec`. Under clear glass a drop of the same size lies over it.
#[composable]
pub(crate) fn BubbleAvatar(title: String, spec: AvatarSpec, palette: CrangramPalette) {
    let size = spec.size;
    Box(
        Modifier::empty().size_points(size, size),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let inside = AvatarSpec {
                size: size - 2.0 * rim(size),
                ..spec.clone()
            };
            Avatar(title.clone(), inside, palette);
            crate::glass::Bubble(size, palette);
        },
    );
}

/// The sign of the chat of the user with themselves.
#[composable]
pub(crate) fn SavedAvatar(size: f32, palette: CrangramPalette) {
    const TOP: Color = Color(0.24, 0.72, 0.95, 1.0);
    const BOTTOM: Color = Color(0.11, 0.55, 0.86, 1.0);
    let disc = size - 2.0 * rim(size);
    Box(
        Modifier::empty().size_points(size, size),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Box(
                Modifier::empty()
                    .size_points(disc, disc)
                    .rounded_corners(disc * 0.5)
                    .draw_behind(move |scope| {
                        scope.draw_rect(Brush::vertical_gradient(vec![TOP, BOTTOM], 0.0, disc));
                    }),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || VectorIcon(IconKind::Line(LineIcon::Bookmark), Color::WHITE, disc * 0.5),
            );
            crate::glass::Bubble(size, palette);
        },
    );
}

// Glass stands out over the edge of the picture by this much.
fn rim(size: f32) -> f32 {
    if is_clear() { size * 0.045 } else { 0.0 }
}
