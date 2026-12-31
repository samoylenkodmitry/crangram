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
}

impl LargeButtonSpec {
    pub(crate) fn main(label: impl Into<String>, trailing: IconKind) -> Self {
        Self {
            label: label.into(),
            leading: None,
            trailing: Some(trailing),
            is_main: true,
        }
    }

    pub(crate) fn with_icon(label: impl Into<String>, leading: IconKind) -> Self {
        Self {
            label: label.into(),
            leading: Some(leading),
            trailing: None,
            is_main: false,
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
    const MAIN_HEIGHT: f32 = 84.0;
    const HEIGHT: f32 = 64.0;
    let (glass, ink) = spec.colours(palette);
    let ink = if enabled { ink } else { ink.with_alpha(0.55) };
    let height = if spec.is_main { MAIN_HEIGHT } else { HEIGHT };
    let mut surface = crate::glass::pill(
        modifier.fill_max_width().height_in(height, f32::INFINITY),
        glass,
    )
    .semantics(move |config| {
        config.role = Some(cranpose::SemanticsWidgetRole::Button);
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
            } = spec.clone();
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(if is_main {
                        10.0
                    } else {
                        20.0
                    }))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if let Some(icon) = leading {
                        VectorIcon(icon, ink, 32.0);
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
