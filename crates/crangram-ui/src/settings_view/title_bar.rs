//! The title of a page of the settings and the way back.

use cranpose::{prelude::*, text::FontWeight};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    theme::{CrangramPalette, text_style},
};

pub(super) const BUTTON: f32 = 42.0;

#[composable]
pub(super) fn TitleBar(
    title: &'static str,
    back_tag: &'static str,
    place: Modifier,
    palette: CrangramPalette,
    on_back: impl Fn() + Clone + 'static,
) {
    Box(
        place.fill_max_width().height(BUTTON + 4.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                title,
                Modifier::empty(),
                text_style(21.0, FontWeight::BOLD, palette.text_primary),
            );
            VectorIconButtonWithModifier(
                IconKind::Back,
                IconButtonSpec::round(palette.surface, palette.text_primary, BUTTON),
                Modifier::empty()
                    .align(Alignment::CENTER_START)
                    .test_tag(back_tag),
                on_back.clone(),
            );
        },
    );
}
