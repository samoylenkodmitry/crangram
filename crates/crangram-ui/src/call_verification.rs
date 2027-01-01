//! Call participants compare the same ordered symbols on their own devices.
use cranpose::{
    prelude::*,
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};

use crate::{motion::rememberTouch, theme::centered_text_style};

/// A new set of symbols always starts at the compact size.
#[composable]
pub(crate) fn VerificationCard(
    emojis: [&'static str; 4],
    prompt: &'static str,
    place: Modifier,
    tint: Color,
    ink: Color,
) {
    key(emojis, move || {
        let enlarged = rememberMutableStateOf(|| false);
        let large = enlarged.get();
        let action = if large {
            "Show smaller symbols"
        } else {
            "Enlarge symbols"
        };
        let touch = rememberTouch();
        let card = crate::glass::panel(place, 22.0, tint);
        let surface = touch.wash(card, 22.0, ink.with_alpha(0.12));
        Column(
            touch
                .clickable(surface, move |_: Point| enlarged.update(|v| *v = !*v))
                .merge_descendants()
                .semantics(|config| config.role = Some(SemanticsWidgetRole::Button))
                .content_description(format!("{prompt}. {}. {action}", emojis.join(", ")))
                .live_region(cranpose::LiveRegionMode::Polite)
                .padding_symmetric(16.0, 12.0),
            ColumnSpec::new()
                .vertical_arrangement(LinearArrangement::SpacedBy(6.0))
                .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
            move || {
                FlowRow(
                    Modifier::empty().test_tag(if large {
                        "call-symbols-large"
                    } else {
                        "call-symbols-compact"
                    }),
                    FlowSpec::new()
                        .main_axis_spacing(10.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        for glyph in emojis {
                            Text(
                                glyph,
                                Modifier::empty(),
                                centered_text_style(
                                    if large { 44.0 } else { 28.0 },
                                    FontWeight::NORMAL,
                                    ink,
                                ),
                            );
                        }
                    },
                );
                Text(
                    prompt,
                    Modifier::empty(),
                    centered_text_style(13.0, FontWeight::MEDIUM, ink),
                );
                Text(
                    action,
                    Modifier::empty(),
                    centered_text_style(12.0, FontWeight::SEMI_BOLD, ink),
                );
            },
        );
    });
}
