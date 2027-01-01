//! A labeled radio option for filters and preferences.

use cranpose::{
    prelude::{
        Color, Modifier, Row, RowSpec, SemanticsWidgetRole, TextWithOptions, VerticalAlignment,
        composable,
    },
    text::FontWeight,
};

use crate::{
    icons::{IconKind, VectorIcon},
    theme::{CrangramPalette, text_style},
    widgets::single_line_options,
};

#[composable]
pub(crate) fn RadioRow(
    label: String,
    tag: String,
    selected: bool,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    Row(
        Modifier::empty()
            .test_tag(tag)
            .fill_max_width()
            .height_in(44.0, f32::INFINITY)
            .background(if selected {
                palette.accent_soft
            } else {
                Color::TRANSPARENT
            })
            .rounded_corners(12.0)
            .content_description(label.clone())
            .selectable(selected, Some(SemanticsWidgetRole::RadioButton), on_click)
            .padding_symmetric(12.0, 6.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                label.clone(),
                Modifier::empty().weight(1.0),
                text_style(
                    15.0,
                    FontWeight::MEDIUM,
                    if selected {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    },
                ),
                single_line_options(),
            );
            if selected {
                VectorIcon(IconKind::Check, palette.accent_text, 18.0);
            }
        },
    );
}
