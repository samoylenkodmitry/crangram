// Application language & region settings dialog: Telegram langpack switching,
// CLDR plural rules, locale-aware date/time formatting, RTL direction, and glyph fallback (X01).

use crangram_client::{
    ClockFormat, LangPackLanguageEntry, LocalizationState, TextDirection, isolate_bidi_span,
    sanitize_display_text,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, Text, VerticalAlignment, composable, key, remember,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::LocalizationViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, CrangramVerticalScrollbar, PillButton, glass_modal_modifier},
};

const SAMPLE_DATE_UNIX: i32 = 1_765_432_800;
const SAMPLE_NOW_UNIX: i64 = 1_766_900_000;
const SAMPLE_TIME_SECS: i64 = 14 * 3_600 + 5 * 60;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LanguageRowState {
    Selected,
    Unselected,
}

#[composable]
pub(crate) fn LocalizationDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_dismiss: Callback,
) {
    let vm = viewModel("localization", move |scope| {
        LocalizationViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let dismiss_bg = on_dismiss.clone();

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let state = state.clone();
            let close = on_dismiss.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding_symmetric(8.0, 0.0)
                        .test_tag("localization-dialog")
                        .width_in(0.0, 440.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let state = state.clone();
                    let close_hdr = close.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            DialogHeader(palette, close_hdr.clone());
                            StatusFeedback(&state, palette);
                            ActiveLanguageCard(vm, &state, palette);
                            ClockFormatSection(vm, state.clock_format, palette);
                            LivePreviewCard(&state, palette);
                            LanguageCatalogSection(vm, &state, palette);
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn DialogHeader(palette: CrangramPalette, on_close: Callback) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                "App Language & Region",
                Modifier::empty().weight(1.0),
                text_style(17.0, FontWeight::BOLD, palette.text_primary),
            );
            let close = on_close.clone();
            VectorIconButton(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 34.0),
                move || close.call(),
            );
        },
    );
}

#[composable]
fn StatusFeedback(state: &LocalizationState, palette: CrangramPalette) {
    if let Some(err) = &state.error {
        let err = err.clone();
        Text(
            err,
            Modifier::empty().test_tag("localization-error"),
            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
        );
    } else if let Some(msg) = &state.status_message {
        let msg = msg.clone();
        Text(
            msg,
            Modifier::empty().test_tag("localization-status"),
            text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
        );
    }
}

#[composable]
fn ActiveLanguageCard(
    vm: Handle<LocalizationViewModel>,
    state: &LocalizationState,
    palette: CrangramPalette,
) {
    let dir_badge = if state.rtl {
        "RTL · Right-to-Left"
    } else {
        "LTR · Left-to-Right"
    };
    let summary = format!(
        "{} ({}) · {} · v{}",
        state.active_native_name, state.active_lang_code, dir_badge, state.lang_pack_version
    );
    let busy = state.loading_pack_code.is_some();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                summary.clone(),
                Modifier::empty().test_tag("localization-active-summary"),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if busy {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(16.0, 16.0),
                            palette.accent,
                            2.0,
                        );
                    }
                    PillButton(
                        if busy {
                            "Syncing Pack...".to_owned()
                        } else {
                            "Refresh Translations".to_owned()
                        },
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("localization-refresh-btn"),
                        move || vm.get().on_refresh_pack(),
                    );
                },
            );
        },
    );
}

#[composable]
fn ClockFormatSection(
    vm: Handle<LocalizationViewModel>,
    active: ClockFormat,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Time Format",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let is_24 = active == ClockFormat::Hour24;
                    PillButton(
                        "24-hour (14:05)".to_owned(),
                        if is_24 {
                            palette.accent
                        } else {
                            palette.surface
                        },
                        if is_24 {
                            palette.text_on_accent
                        } else {
                            palette.text_primary
                        },
                        Modifier::empty()
                            .weight(1.0)
                            .semantics(move |cfg| cfg.selected = Some(is_24))
                            .test_tag("localization-clock-24h"),
                        move || vm.get().on_set_clock_format(ClockFormat::Hour24),
                    );
                    let is_12 = active == ClockFormat::Hour12;
                    PillButton(
                        "12-hour (2:05 PM)".to_owned(),
                        if is_12 {
                            palette.accent
                        } else {
                            palette.surface
                        },
                        if is_12 {
                            palette.text_on_accent
                        } else {
                            palette.text_primary
                        },
                        Modifier::empty()
                            .weight(1.0)
                            .semantics(move |cfg| cfg.selected = Some(is_12))
                            .test_tag("localization-clock-12h"),
                        move || vm.get().on_set_clock_format(ClockFormat::Hour12),
                    );
                },
            );
        },
    );
}

#[composable]
fn LivePreviewCard(state: &LocalizationState, palette: CrangramPalette) {
    let plural_sample = format!(
        "{} · {} · {} · {}",
        state.format_plural_messages(0),
        state.format_plural_messages(1),
        state.format_plural_messages(2),
        state.format_plural_messages(5),
    );
    let date_sample = format!(
        "{} · {}",
        state.format_date_divider(SAMPLE_DATE_UNIX, SAMPLE_NOW_UNIX),
        state.format_time_of_day(SAMPLE_TIME_SECS),
    );
    let bidi_sample = sanitize_display_text(&format!(
        "{} · {}",
        isolate_bidi_span("@crangram", TextDirection::Ltr),
        if state.rtl {
            "مرحبا بالعالم"
        } else {
            "Hello \u{E001}"
        }
    ));

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.bubble_in)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                "Locale & BiDi Preview",
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            Text(
                plural_sample.clone(),
                Modifier::empty().test_tag("localization-plural-preview"),
                text_style(12.5, FontWeight::NORMAL, palette.text_primary),
            );
            Text(
                date_sample.clone(),
                Modifier::empty().test_tag("localization-date-preview"),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            Text(
                bidi_sample.clone(),
                Modifier::empty().test_tag("localization-bidi-preview"),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
        },
    );
}

#[composable]
fn LanguageCatalogSection(
    vm: Handle<LocalizationViewModel>,
    state: &LocalizationState,
    palette: CrangramPalette,
) {
    let active_code = state.active_lang_code.clone();
    let loading = state.loading_languages;
    let langs = state.available_languages.clone();

    let lang_count = langs.len();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        format!("Languages ({lang_count})"),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    PillButton(
                        if loading {
                            "Loading...".to_owned()
                        } else {
                            "Load Telegram List".to_owned()
                        },
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().test_tag("localization-load-btn"),
                        move || vm.get().on_load_languages(),
                    );
                },
            );
            for lang in &langs {
                let row_state = if lang.lang_code.eq_ignore_ascii_case(&active_code) {
                    LanguageRowState::Selected
                } else {
                    LanguageRowState::Unselected
                };
                let entry = lang.clone();
                let code = entry.lang_code.clone();
                key(code.clone(), move || {
                    let select_code = code.clone();
                    LanguageRow(
                        entry.clone(),
                        row_state,
                        palette,
                        Callback::new(move || vm.get().on_select_language(select_code.clone())),
                    );
                });
            }
        },
    );
}

#[composable]
fn LanguageRow(
    lang: LangPackLanguageEntry,
    row_state: LanguageRowState,
    palette: CrangramPalette,
    on_select: Callback,
) {
    let selected = row_state == LanguageRowState::Selected;
    let subtitle = if lang.rtl {
        format!("{} · {} · RTL", lang.name, lang.lang_code)
    } else {
        format!("{} · {}", lang.name, lang.lang_code)
    };
    let native = lang.native_name.clone();
    let tag = format!("localization-lang-{}", lang.lang_code);

    Row(
        Modifier::empty()
            .fill_max_width()
            .background(if selected {
                palette.accent_soft
            } else {
                palette.surface
            })
            .rounded_corners(10.0)
            .padding_symmetric(12.0, 9.0)
            .semantics(move |cfg| cfg.selected = Some(selected))
            .test_tag(tag)
            .clickable(move |_: Point| on_select.call()),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let native = native.clone();
            let subtitle = subtitle.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                move || {
                    Text(
                        native.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        subtitle.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            if selected {
                Text(
                    "Active",
                    Modifier::empty(),
                    text_style(11.5, FontWeight::BOLD, palette.accent_text),
                );
            }
        },
    );
}
