//! Language & Translation Settings modal: target language, "Do Not Translate" exclusions,
//! inline Translate button preference, and free transcription quota readout (`C06`).

use crangram_client::{TRANSLATION_LANGUAGES, language_display_name};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, VerticalAlignment, composable, remember,
    },
    text::FontWeight,
    widgets::{DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::TranslationSettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, CrangramVerticalScrollbar, PillButton, glass_modal_modifier},
};

#[composable]
pub(crate) fn TranslationSettingsSlot(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    ViewModelStoreOwner(move || {
        TranslationSettingsDialog(services, palette, on_close);
    });
}

#[composable]
fn TranslationSettingsDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let vm = viewModel((), move |scope| {
        TranslationSettingsViewModel::new(scope, services.get().as_ref())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let dismiss_bg = on_close.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let st = state.clone();
            let close_btn = on_close.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("translation-settings-dialog")
                        .width_in(300.0, 460.0)
                        .height_in(260.0, 620.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let st_col = st.clone();
                    let close_hdr = close_btn.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            let c = close_hdr.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "Language & Translation",
                                        Modifier::empty(),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let close_tap = c.clone();
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || close_tap.call(),
                                    );
                                },
                            );

                            let show_btn = st_col.preferences.show_translate_button;
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .background(palette.surface)
                                    .rounded_corners(14.0)
                                    .padding(12.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    Text(
                                        "Translate Button",
                                        Modifier::empty(),
                                        text_style(13.5, FontWeight::BOLD, palette.text_primary),
                                    );
                                    Text(
                                        "Show Translate in message actions for cloud chats. Secret chats are never sent to Telegram servers.",
                                        Modifier::empty(),
                                        text_style(
                                            12.0,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                    PillButton(
                                        if show_btn {
                                            "Translate button: On"
                                        } else {
                                            "Translate button: Off"
                                        }
                                        .to_owned(),
                                        if show_btn {
                                            palette.accent
                                        } else {
                                            palette.surface_elevated
                                        },
                                        if show_btn {
                                            palette.text_on_accent
                                        } else {
                                            palette.text_primary
                                        },
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("translation-toggle-button"),
                                        move || vm.get().on_set_show_translate_button(!show_btn),
                                    );
                                },
                            );

                            let current_target = st_col.preferences.target_lang.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .background(palette.surface)
                                    .rounded_corners(14.0)
                                    .padding(12.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    Text(
                                        format!(
                                            "Translate Into: {}",
                                            language_display_name(&current_target)
                                        ),
                                        Modifier::empty().test_tag("translation-target-label"),
                                        text_style(13.5, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let target_ref = current_target.clone();
                                    FlowRow(
                                        Modifier::empty().fill_max_width(),
                                        FlowSpec::new()
                                            .main_axis_spacing(6.0)
                                            .cross_axis_spacing(6.0),
                                        move || {
                                            for (code, name) in TRANSLATION_LANGUAGES {
                                                let selected = target_ref == *code;
                                                let lang_code = (*code).to_owned();
                                                PillButton(
                                                    (*name).to_owned(),
                                                    if selected {
                                                        palette.accent
                                                    } else {
                                                        palette.surface_elevated
                                                    },
                                                    if selected {
                                                        palette.text_on_accent
                                                    } else {
                                                        palette.text_primary
                                                    },
                                                    Modifier::empty().test_tag(format!(
                                                        "translation-target-{code}"
                                                    )),
                                                    move || {
                                                        vm.get().on_set_target_language(
                                                            lang_code.clone(),
                                                        );
                                                    },
                                                );
                                            }
                                        },
                                    );
                                },
                            );

                            let excluded = st_col.preferences.excluded_langs.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .background(palette.surface)
                                    .rounded_corners(14.0)
                                    .padding(12.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    Text(
                                        "Do Not Translate",
                                        Modifier::empty(),
                                        text_style(13.5, FontWeight::BOLD, palette.text_primary),
                                    );
                                    Text(
                                        "Messages detected in selected languages skip translation suggestions.",
                                        Modifier::empty(),
                                        text_style(
                                            12.0,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                    let excluded_ref = excluded.clone();
                                    FlowRow(
                                        Modifier::empty().fill_max_width(),
                                        FlowSpec::new()
                                            .main_axis_spacing(6.0)
                                            .cross_axis_spacing(6.0),
                                        move || {
                                            for (code, name) in TRANSLATION_LANGUAGES {
                                                let is_excluded =
                                                    excluded_ref.iter().any(|l| l == code);
                                                let lang_code = (*code).to_owned();
                                                let label = if is_excluded {
                                                    format!("✓ {name}")
                                                } else {
                                                    (*name).to_owned()
                                                };
                                                PillButton(
                                                    label,
                                                    if is_excluded {
                                                        palette.accent_soft
                                                    } else {
                                                        palette.surface_elevated
                                                    },
                                                    if is_excluded {
                                                        palette.accent_text
                                                    } else {
                                                        palette.text_primary
                                                    },
                                                    Modifier::empty().test_tag(format!(
                                                        "translation-exclude-{code}"
                                                    )),
                                                    move || {
                                                        let action = if is_excluded {
                                                            crangram_client::ExcludedLanguageAction::Include
                                                        } else {
                                                            crangram_client::ExcludedLanguageAction::Exclude
                                                        };
                                                        vm.get().on_update_excluded_language(
                                                            lang_code.clone(),
                                                            action,
                                                        );
                                                    },
                                                );
                                            }
                                        },
                                    );
                                },
                            );

                            if let Some(remaining) = st_col.transcription_quota.trial_remains_num {
                                Column(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(14.0)
                                        .padding(12.0)
                                        .test_tag("transcription-quota-card"),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                                    move || {
                                        Text(
                                            "Voice & Video Transcription",
                                            Modifier::empty(),
                                            text_style(
                                                13.5,
                                                FontWeight::BOLD,
                                                palette.text_primary,
                                            ),
                                        );
                                        Text(
                                            format!(
                                                "Remaining free transcriptions reported by Telegram: {remaining}"
                                            ),
                                            Modifier::empty(),
                                            text_style(
                                                12.0,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                            }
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
