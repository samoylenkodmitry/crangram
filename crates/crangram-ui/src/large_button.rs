// Large glass buttons for screens with few things on them.

use cranpose::{prelude::*, text::FontWeight};

use crate::{
    icons::{IconKind, VectorIcon},
    live_glass::{is_clear, label_ink},
    theme::{CrangramPalette, text_style},
    widgets::single_line_options,
};

/// What a large button shows. The main one of a screen is taller and wears the accent on tinted
/// glass.
#[derive(Clone, PartialEq)]
pub(crate) struct LargeButtonSpec {
    label: String,
    leading: Option<IconKind>,
    trailing: Option<IconKind>,
    is_main: bool,
    fills_width: bool,
    height: f32,
}

impl LargeButtonSpec {
    pub(crate) fn main(label: impl Into<String>, trailing: IconKind) -> Self {
        Self {
            label: label.into(),
            leading: None,
            trailing: Some(trailing),
            is_main: true,
            fills_width: true,
            height: 84.0,
        }
    }

    pub(crate) fn with_icon(label: impl Into<String>, leading: IconKind) -> Self {
        Self {
            label: label.into(),
            leading: Some(leading),
            trailing: None,
            is_main: false,
            fills_width: true,
            height: 64.0,
        }
    }

    /// A button over the end of a list, as wide as its label.
    pub(crate) fn floating(label: impl Into<String>, leading: IconKind) -> Self {
        Self {
            fills_width: false,
            height: 72.0,
            ..Self::with_icon(label, leading)
        }
    }

    fn colours(&self, palette: CrangramPalette) -> (Color, Color) {
        if is_clear() {
            (Color::TRANSPARENT, palette.text_primary)
        } else if self.is_main {
            (palette.accent, label_ink(palette.text_on_accent))
        } else {
            (palette.surface_elevated, palette.text_primary)
        }
    }
}

#[composable]
pub(crate) fn LargeButton(
    spec: LargeButtonSpec,
    enabled: bool,
    palette: CrangramPalette,
    modifier: Modifier,
    on_click: impl Fn() + 'static,
) {
    let (glass, ink) = spec.colours(palette);
    let ink = if enabled { ink } else { ink.with_alpha(0.55) };
    let place = modifier.height_in(spec.height, f32::INFINITY);
    let place = if spec.fills_width {
        place.fill_max_width()
    } else {
        place
    };
    let mut surface = crate::glass::pill(place, glass)
    .semantics(move |config| {
        config.role = Some(SemanticsWidgetRole::Button);
        config.enabled = enabled;
    });
    if enabled {
        surface = surface.clickable(move |_: Point| on_click());
    }
    Box(
        surface.padding_symmetric(24.0, 8.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let LargeButtonSpec {
                label,
                leading,
                trailing,
                is_main,
                fills_width,
                ..
            } = spec.clone();
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(if is_main || !fills_width {
                        12.0
                    } else {
                        20.0
                    }))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if let Some(icon) = leading {
                        VectorIcon(icon, ink, if fills_width { 32.0 } else { 26.0 });
                    }
                    TextWithOptions(
                        label.clone(),
                        Modifier::empty(),
                        text_style(20.0, FontWeight::SEMI_BOLD, ink),
                        single_line_options(),
                    );
                    if let Some(icon) = trailing {
                        VectorIcon(icon, ink, 24.0);
                    }
                },
            );
        },
    );
}
