//! A single checkbox target includes both its mark and its label.

use cranpose::{
    SemanticsWidgetRole,
    prelude::{
        Alignment, Box, BoxSpec, Color, LinearArrangement, Modifier, RoundedCornerShape, Row,
        RowSpec, Text, VerticalAlignment, composable,
    },
    text::FontWeight,
};

use crate::{
    icons::{IconKind, VectorIcon},
    theme::text_style,
};

#[composable]
pub(crate) fn CheckPill(
    label: String,
    checked: bool,
    bg: Color,
    fg: Color,
    modifier: Modifier,
    on_toggle: impl Fn() + 'static,
) {
    Row(
        crate::glass::pill(modifier.height_in(44.0, f32::INFINITY), bg)
            .toggleable(
                checked,
                Some(label.clone()),
                Some(SemanticsWidgetRole::Checkbox),
                move |_| on_toggle(),
            )
            .padding_symmetric(14.0, 8.0),
        RowSpec::new()
            .vertical_alignment(VerticalAlignment::CenterVertically)
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            CheckMark(checked, fg);
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, fg),
            );
        },
    );
}

#[composable]
pub(crate) fn CheckMark(checked: bool, color: Color) {
    Box(
        Modifier::empty().size_points(18.0, 18.0).border(
            1.5,
            color,
            RoundedCornerShape::uniform(5.0),
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if checked {
                VectorIcon(IconKind::Check, color, 14.0);
            }
        },
    );
}
