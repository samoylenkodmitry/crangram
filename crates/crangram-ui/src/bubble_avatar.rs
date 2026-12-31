//! A round picture inside a drop of glass.

use cranpose::prelude::*;

use crate::{
    icons::{IconKind, VectorIcon},
    line_icons::LineIcon,
    live_glass::is_clear,
    theme::CrangramPalette,
    widgets::{Avatar, AvatarSpec, OnlineDot, dot_size},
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
                online: false,
                ..spec.clone()
            };
            let AvatarSpec {
                online, ring_color, ..
            } = spec;
            Avatar(title.clone(), inside, palette);
            crate::glass::Bubble(size, palette);
            // The dot lies on the glass, which would bend it.
            Box(
                Modifier::empty().align(Alignment::BOTTOM_END),
                BoxSpec::new(),
                move || OnlineDot(online, dot_size(size), ring_color, palette.secret_green),
            );
        },
    );
}

/// The picture of the chat of the user with themselves.
#[composable]
pub(crate) fn SavedAvatar(size: f32) {
    const TOP: Color = Color(0.24, 0.72, 0.95, 1.0);
    const BOTTOM: Color = Color(0.11, 0.55, 0.86, 1.0);
    Box(
        Modifier::empty()
            .size_points(size, size)
            .test_tag("saved-avatar")
            .draw_behind(move |scope| {
                scope.draw_round_rect(
                    Brush::vertical_gradient(vec![TOP, BOTTOM], 0.0, size),
                    CornerRadii::uniform(size * 0.5),
                );
            }),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || VectorIcon(IconKind::Line(LineIcon::Bookmark), Color::WHITE, size * 0.5),
    );
}

// Glass stands out over the edge of the picture by this much.
fn rim(size: f32) -> f32 {
    if is_clear() { size * 0.045 } else { 0.0 }
}
