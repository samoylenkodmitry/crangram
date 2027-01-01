// A sheet of the app's glass at the bottom of the window.

use std::rc::Rc;

use cranpose::{
    liquid::{LiquidModalBottomSheetWithSurface, LiquidSheetState, rememberLiquidSheetState},
    prelude::*,
    text::FontWeight,
};

use crate::{
    live_glass::{Ground, is_clear, provide_ground},
    theme::{CrangramPalette, text_style},
    widgets::single_line_options,
};

const RADIUS: f32 = 42.0;

/// Slides up with a title and a Done button over `content`. A drag down, a tap beside it and Done
/// close it, and then it calls `on_dismiss`.
#[composable]
pub(crate) fn GlassSheet(
    title: &'static str,
    tag: &'static str,
    palette: CrangramPalette,
    on_dismiss: impl Fn() + 'static,
    content: impl Fn() + 'static,
) {
    let sheet = rememberLiquidSheetState(false);
    Sheet(sheet, tag, palette, on_dismiss, move |sheet| {
        SheetTitle(title, palette, sheet);
        content();
    });
}

/// Slides up with the rows that `content` makes. It gets the sheet, which a row sends away. All rows
/// show at once. They scroll on a screen that is too low for them.
#[composable]
pub(crate) fn MenuSheet(
    tag: &'static str,
    palette: CrangramPalette,
    on_dismiss: impl Fn() + 'static,
    content: impl Fn(LiquidSheetState) + 'static,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|scroll| *scroll);
    let content = Rc::new(content);
    Sheet(
        rememberLiquidSheetState(true),
        tag,
        palette,
        on_dismiss,
        move |sheet| {
            let content = Rc::clone(&content);
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .vertical_scroll(scroll, false)
                    .padding_each(0.0, 4.0, 0.0, 10.0),
                ColumnSpec::new(),
                move || content(sheet.clone()),
            );
        },
    );
}

#[composable]
fn Sheet(
    sheet: LiquidSheetState,
    tag: &'static str,
    palette: CrangramPalette,
    on_dismiss: impl Fn() + 'static,
    content: impl Fn(LiquidSheetState) + 'static,
) {
    let closing = sheet.clone();
    LiquidModalBottomSheetWithSurface(
        sheet,
        move |place| {
            crate::glass::sheet(place, RADIUS, palette)
                .test_tag(tag)
                .padding_each(0.0, 8.0, 0.0, 0.0)
        },
        if is_clear() {
            Color::BLACK.with_alpha(0.12)
        } else {
            palette.scrim.with_alpha(0.3)
        },
        on_dismiss,
        move || {
            provide_ground(Ground::Glass, || content(closing.clone()));
        },
    );
}

#[composable]
fn SheetTitle(title: &'static str, palette: CrangramPalette, sheet: LiquidSheetState) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_each(24.0, 8.0, 12.0, 8.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                title,
                Modifier::empty().weight(1.0),
                text_style(25.0, FontWeight::BOLD, palette.text_primary),
                single_line_options(),
            );
            let sheet = sheet.clone();
            Box(
                Modifier::empty()
                    .test_tag("sheet-done")
                    .clickable_with_indication(
                        crate::glass::soft_indication(palette),
                        move |_: Point| sheet.hide(),
                    )
                    .minimum_interactive_component_size()
                    .padding_symmetric(12.0, 6.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        "Done",
                        Modifier::empty(),
                        text_style(20.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
        },
    );
}
