//! Common controls for the business settings pages.
use cranpose::{
    prelude::{Modifier, Text, composable},
    text::FontWeight,
};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[composable]
pub(super) fn Choice(
    label: String,
    tag: &'static str,
    selected: bool,
    p: CrangramPalette,
    action: impl Fn() + 'static,
) {
    PillButton(
        label,
        if selected { p.accent } else { p.surface },
        if selected {
            p.text_on_accent
        } else {
            p.accent_text
        },
        Modifier::empty().fill_max_width().test_tag(tag),
        action,
    );
}

#[composable]
pub(super) fn Hint(label: impl Into<String>, p: CrangramPalette) {
    Text(
        label.into(),
        Modifier::empty(),
        text_style(14.0, FontWeight::NORMAL, p.text_secondary),
    );
}
