//! A round picture inside a drop of glass.

use cranpose::prelude::*;

use crate::{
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

// Glass stands out over the edge of the picture by this much.
fn rim(size: f32) -> f32 {
    if is_clear() { size * 0.045 } else { 0.0 }
}
