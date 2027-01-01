//! A round picture inside a drop of glass.

use cranpose::prelude::*;
use cranpose_ui_graphics::{DrawScope, Stroke, TileMode};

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
            DotOver(online, size, ring_color, palette);
        },
    );
}

// The dot lies on the water, which would bend it or cover it.
#[composable]
fn DotOver(online: bool, size: f32, ring: Color, palette: CrangramPalette) {
    let dot = dot_size(size);
    // The middle of the dot lies on the outline of the picture, half a right angle from its foot.
    let inset = (size * 0.5 * (1.0 - std::f32::consts::FRAC_1_SQRT_2) - dot * 0.5).max(0.0);
    Box(
        Modifier::empty()
            .size_points(size, size)
            .padding_each(0.0, 0.0, inset, inset),
        BoxSpec::new().content_alignment(Alignment::BOTTOM_END),
        move || OnlineDot(online, dot, ring, palette.secret_green),
    );
}

/// The picture of a chat in a list.
#[composable]
pub(crate) fn ListAvatar(title: String, spec: AvatarSpec, palette: CrangramPalette) {
    if !is_clear() {
        Avatar(title, spec, palette);
        return;
    }
    let (online, size, ring) = (spec.online, spec.size, spec.ring_color);
    let under = AvatarSpec {
        online: false,
        ..spec
    };
    Box(
        Modifier::empty().size_points(size, size),
        BoxSpec::new(),
        move || {
            Avatar(title.clone(), under.clone(), palette);
            DrawnRim(size);
            DotOver(online, size, ring, palette);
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
        move || {
            VectorIcon(IconKind::Line(LineIcon::Bookmark), Color::WHITE, size * 0.5);
            DrawnRim(size);
        },
    );
}

// A rim of water around a round picture of `size` in a list. It is drawn, so a list of any length
// scrolls with no lens per row.
#[composable]
fn DrawnRim(size: f32) {
    if !is_clear() {
        return;
    }
    Box(
        Modifier::empty()
            .size_points(size, size)
            .hide_from_accessibility()
            .draw_behind(move |scope| draw_rim(scope, size)),
        BoxSpec::new(),
        || {},
    );
}

// The water darkens at the edge, holds light inside it and catches two lamps.
fn draw_rim(scope: &mut dyn DrawScope, size: f32) {
    const SHADE: Color = Color(0.02, 0.10, 0.16, 1.0);
    let middle = Point::new(size * 0.5, size * 0.5);
    let radius = size * 0.5;
    let light = |alpha: f32| Color::WHITE.with_alpha(alpha);
    scope.draw_circle(
        Brush::radial_gradient_stops(
            vec![
                (0.0, light(0.0)),
                (0.74, light(0.0)),
                (0.88, light(0.20)),
                (0.93, SHADE.with_alpha(0.16)),
                (1.0, SHADE.with_alpha(0.34)),
            ],
            middle,
            radius,
            TileMode::Clamp,
        ),
        middle,
        radius,
    );
    let line = size * 0.032;
    scope.draw_circle_stroked(
        Brush::sweep_gradient_stops(
            vec![
                (0.0, light(0.30)),
                (0.13, light(0.85)),
                (0.27, light(0.28)),
                (0.50, light(0.34)),
                (0.63, light(0.95)),
                (0.78, light(0.34)),
                (1.0, light(0.30)),
            ],
            middle,
        ),
        middle,
        radius - line * 0.5,
        Stroke::new(line),
    );
}

// Glass stands out over the edge of the picture by this much.
fn rim(size: f32) -> f32 {
    if is_clear() { size * 0.045 } else { 0.0 }
}
