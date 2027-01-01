// Liquid Glass dialogs for AI text editing (L1132: rewriting, translation, style choice,
// cancellation) and post/article summarization (L1133: availability, data disclosure,
// and direct toggle access to original text).

use crangram_client::{
    AI_DATA_DISCLOSURE_NOTICE, AiComposeMode, AiComposeTone, AiEditRequest, AiEditState,
    AiFeatureAvailability, SummaryState, SummaryTarget, SummaryViewMode,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, VerticalAlignment, composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::{AiAssistViewModel, AppEvent, AppMessages},
    quiet_tap::QuietTap as _,
    switch_row::ChoiceRow,
    tab_lens::Segment,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, PillButton, PillButtonEnabled,
        glass_modal_modifier,
    },
};

const TRANSLATE_LANGS: &[(&str, &str)] = &[
    ("en", "English"),
    ("es", "Spanish"),
    ("de", "German"),
    ("fr", "French"),
    ("ru", "Russian"),
];

#[composable]
pub(crate) fn AiAssistSlot(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let state = services
        .get()
        .telegram
        .ai_assist()
        .collectAsStateWithLifecycle()
        .get();
    if !state.edit.open && !state.summary.open {
        return;
    }

    ViewModelStoreOwner(move || {
        let vm = viewModel("ai-assist-root", move |scope| {
            AiAssistViewModel::new(scope, services.get().telegram.clone())
        });
        let st = vm.get().state().collectAsStateWithLifecycle().get();
        if st.edit.open {
            AiTextEditDialog(st.edit.clone(), vm, messages, palette);
        } else if st.summary.open {
            SummaryDialog(st.summary.clone(), vm, palette);
        }
    });
}

#[composable]
fn AiTextEditDialog(
    state: AiEditState,
    vm: Handle<AiAssistViewModel>,
    messages: Handle<AppMessages>,
    palette: CrangramPalette,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let init_mode = state.mode;
    let init_tone = state.tone.clone();
    let init_lang = if state.translate_to_lang.is_empty() {
        "en".to_owned()
    } else {
        state.translate_to_lang.clone()
    };
    let selected_mode = rememberMutableStateOf(move || init_mode);
    let selected_tone = rememberMutableStateOf(move || init_tone);
    let selected_lang = rememberMutableStateOf(move || init_lang);
    let on_close = Callback::new(move || vm.get().on_close_editor());

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = state.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = state.clone();
            let close_hdr = on_close.clone();
            Box(
                glass_modal_modifier(
                    place
                        .padding(10.0)
                        .width_in(320.0, 520.0)
                        .height_in(260.0, 660.0)
                        .fill_max_width(),
                    22.0,
                    palette,
                )
                .clip_to_bounds()
                .keep_taps()
                .test_tag("ai-edit-dialog"),
                BoxSpec::new(),
                move || {
                    let state = state.clone();
                    let close_col = close_hdr.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(16.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let close_btn = close_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        "AI Text Editing",
                                        Modifier::empty().test_tag("ai-edit-title"),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let c = close_btn.clone();
                                    VectorIconButtonWithModifier(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            32.0,
                                        ),
                                        Modifier::empty().test_tag("ai-edit-close"),
                                        move || c.call(),
                                    );
                                },
                            );

                            Text(
                                AI_DATA_DISCLOSURE_NOTICE,
                                Modifier::empty().test_tag("ai-edit-disclosure"),
                                text_style(11.0, FontWeight::NORMAL, palette.text_secondary),
                            );

                            let mode_now = selected_mode.get();
                            ChoiceRow(
                                vec![
                                    (
                                        AiComposeMode::Rewrite,
                                        Segment::tagged(
                                            AiComposeMode::Rewrite.label(),
                                            "ai-edit-mode-rewrite",
                                        ),
                                    ),
                                    (
                                        AiComposeMode::Proofread,
                                        Segment::tagged(
                                            AiComposeMode::Proofread.label(),
                                            "ai-edit-mode-proofread",
                                        ),
                                    ),
                                    (
                                        AiComposeMode::Emojify,
                                        Segment::tagged(
                                            AiComposeMode::Emojify.label(),
                                            "ai-edit-mode-emojify",
                                        ),
                                    ),
                                    (
                                        AiComposeMode::Translate,
                                        Segment::tagged(
                                            AiComposeMode::Translate.label(),
                                            "ai-edit-mode-translate",
                                        ),
                                    ),
                                ],
                                mode_now,
                                palette,
                                move |choice| selected_mode.set(choice),
                            );

                            if mode_now == AiComposeMode::Rewrite {
                                let tone_now = selected_tone.get();
                                ChoiceRow(
                                    vec![
                                        (
                                            AiComposeTone::Neutral,
                                            Segment::tagged(
                                                AiComposeTone::Neutral.label(),
                                                "ai-edit-tone-neutral",
                                            ),
                                        ),
                                        (
                                            AiComposeTone::Formal,
                                            Segment::tagged(
                                                AiComposeTone::Formal.label(),
                                                "ai-edit-tone-formal",
                                            ),
                                        ),
                                        (
                                            AiComposeTone::Casual,
                                            Segment::tagged(
                                                AiComposeTone::Casual.label(),
                                                "ai-edit-tone-casual",
                                            ),
                                        ),
                                        (
                                            AiComposeTone::Concise,
                                            Segment::tagged(
                                                AiComposeTone::Concise.label(),
                                                "ai-edit-tone-concise",
                                            ),
                                        ),
                                        (
                                            AiComposeTone::Friendly,
                                            Segment::tagged(
                                                AiComposeTone::Friendly.label(),
                                                "ai-edit-tone-friendly",
                                            ),
                                        ),
                                    ],
                                    tone_now,
                                    palette,
                                    move |choice| selected_tone.set(choice),
                                );
                            }

                            if mode_now == AiComposeMode::Translate {
                                let lang_now = selected_lang.get();
                                FlowRow(
                                    Modifier::empty().fill_max_width(),
                                    FlowSpec::new()
                                        .main_axis_spacing(6.0)
                                        .cross_axis_spacing(6.0),
                                    move || {
                                        for (code, name) in TRANSLATE_LANGS {
                                            let active = lang_now == *code;
                                            PillButton(
                                                (*name).to_owned(),
                                                if active {
                                                    palette.accent_soft
                                                } else {
                                                    palette.surface
                                                },
                                                palette.accent_text,
                                                Modifier::empty()
                                                    .test_tag(format!("ai-edit-lang-{code}")),
                                                move || selected_lang.set((*code).to_owned()),
                                            );
                                        }
                                    },
                                );
                            }

                            // Original text preview
                            let orig_preview = state.source_text.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .background(palette.surface)
                                    .rounded_corners(10.0)
                                    .padding(10.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                                move || {
                                    Text(
                                        "Original Selected Text",
                                        Modifier::empty(),
                                        text_style(
                                            11.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_secondary,
                                        ),
                                    );
                                    Text(
                                        orig_preview.clone(),
                                        Modifier::empty().test_tag("ai-edit-original-text"),
                                        text_style(12.5, FontWeight::NORMAL, palette.text_primary),
                                    );
                                },
                            );

                            if let AiFeatureAvailability::Unavailable(reason) = &state.availability
                            {
                                Text(
                                    reason.clone(),
                                    Modifier::empty().test_tag("ai-edit-unavailable"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.warning_amber),
                                );
                            }
                            if let Some(err) = state.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("ai-edit-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if state.cancelled {
                                Text(
                                    "AI editing cancelled — original text kept untouched.",
                                    Modifier::empty().test_tag("ai-edit-cancelled"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                                );
                            }

                            if let Some(result) = state.result_text.clone() {
                                let diff_opt = state.diff_text.clone();
                                Column(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface_elevated)
                                        .rounded_corners(10.0)
                                        .padding(10.0)
                                        .test_tag("ai-edit-result-card"),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                                    move || {
                                        Text(
                                            "AI Edited Result",
                                            Modifier::empty(),
                                            text_style(
                                                11.0,
                                                FontWeight::SEMI_BOLD,
                                                palette.accent_text,
                                            ),
                                        );
                                        Text(
                                            result.clone(),
                                            Modifier::empty().test_tag("ai-edit-result-text"),
                                            text_style(
                                                13.0,
                                                FontWeight::NORMAL,
                                                palette.text_primary,
                                            ),
                                        );
                                        if let Some(diff) = diff_opt.clone() {
                                            Text(
                                                diff,
                                                Modifier::empty(),
                                                text_style(
                                                    11.0,
                                                    FontWeight::NORMAL,
                                                    palette.text_secondary,
                                                ),
                                            );
                                        }
                                    },
                                );
                            }

                            let src_run = state.source_text.clone();
                            let tone_run = selected_tone.get();
                            let lang_run = selected_lang.get();
                            let loading = state.loading;
                            let result_apply = state.result_text.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    if loading {
                                        PillButton(
                                            "Cancel Request".to_owned(),
                                            palette.surface_elevated,
                                            palette.danger_red,
                                            Modifier::empty()
                                                .weight(1.0)
                                                .test_tag("ai-edit-cancel"),
                                            move || vm.get().on_cancel_edit(),
                                        );
                                    } else {
                                        let src = src_run.clone();
                                        let tone = tone_run.clone();
                                        let lang = lang_run.clone();
                                        PillButton(
                                            "Generate Edit".to_owned(),
                                            palette.accent,
                                            palette.text_on_accent,
                                            Modifier::empty().weight(1.0).test_tag("ai-edit-run"),
                                            move || {
                                                vm.get().on_run_edit(AiEditRequest {
                                                    source_text: src.clone(),
                                                    mode: mode_now,
                                                    tone: tone.clone(),
                                                    translate_to_lang: (mode_now
                                                        == AiComposeMode::Translate)
                                                        .then(|| lang.clone()),
                                                });
                                            },
                                        );
                                    }
                                    if let Some(edited) = result_apply.clone() {
                                        PillButton(
                                            "Apply to Draft".to_owned(),
                                            palette.surface_elevated,
                                            palette.accent_text,
                                            Modifier::empty().weight(1.0).test_tag("ai-edit-apply"),
                                            move || {
                                                messages.get().send(AppEvent::ApplyAiComposedText(
                                                    edited.clone(),
                                                ));
                                                vm.get().on_close_editor();
                                            },
                                        );
                                    }
                                },
                            );
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        });
    });
}

#[composable]
fn SummaryDialog(state: SummaryState, vm: Handle<AiAssistViewModel>, palette: CrangramPalette) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let on_close = Callback::new(move || vm.get().on_close_summary());
    let heading = match &state.target {
        Some(SummaryTarget::Message { title, .. }) => format!("Summary · {title}"),
        Some(SummaryTarget::Article { title, .. }) => format!("Article Summary · {title}"),
        None => "Post / Article Summary".to_owned(),
    };

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = state.clone();
        let heading = heading.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = state.clone();
            let heading = heading.clone();
            let close_hdr = on_close.clone();
            Box(
                glass_modal_modifier(
                    place
                        .padding(10.0)
                        .width_in(320.0, 520.0)
                        .height_in(240.0, 640.0)
                        .fill_max_width(),
                    22.0,
                    palette,
                )
                .clip_to_bounds()
                .keep_taps()
                .test_tag("ai-summary-dialog"),
                BoxSpec::new(),
                move || {
                    let state = state.clone();
                    let heading = heading.clone();
                    let close_col = close_hdr.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(16.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let close_btn = close_col.clone();
                            let title_text = heading.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        title_text.clone(),
                                        Modifier::empty().test_tag("ai-summary-title"),
                                        text_style(15.5, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let c = close_btn.clone();
                                    VectorIconButtonWithModifier(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            32.0,
                                        ),
                                        Modifier::empty().test_tag("ai-summary-close"),
                                        move || c.call(),
                                    );
                                },
                            );

                            // Explicit data disclosure notice (L1133)
                            Text(
                                AI_DATA_DISCLOSURE_NOTICE,
                                Modifier::empty().test_tag("ai-summary-disclosure"),
                                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                            );

                            if let AiFeatureAvailability::Unavailable(reason) = &state.availability
                            {
                                Text(
                                    reason.clone(),
                                    Modifier::empty().test_tag("ai-summary-unavailable"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.warning_amber),
                                );
                            }
                            if let Some(err) = state.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("ai-summary-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }

                            // View switch: Summary vs Original (always preserves original access)
                            let showing_original = state.view_mode == SummaryViewMode::Original;
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    PillButton(
                                        "Summary".to_owned(),
                                        if !showing_original {
                                            palette.accent
                                        } else {
                                            palette.surface
                                        },
                                        if !showing_original {
                                            palette.text_on_accent
                                        } else {
                                            palette.text_primary
                                        },
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("ai-summary-view-summary"),
                                        move || {
                                            vm.get().on_set_summary_view(SummaryViewMode::Summary);
                                        },
                                    );
                                    PillButton(
                                        "Original Text".to_owned(),
                                        if showing_original {
                                            palette.accent
                                        } else {
                                            palette.surface
                                        },
                                        if showing_original {
                                            palette.text_on_accent
                                        } else {
                                            palette.text_primary
                                        },
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag("ai-summary-view-original"),
                                        move || {
                                            vm.get().on_set_summary_view(SummaryViewMode::Original);
                                        },
                                    );
                                },
                            );

                            GlassHairline(palette, 2.0, 2.0);

                            if showing_original {
                                Text(
                                    state.original_text.clone(),
                                    Modifier::empty().test_tag("ai-summary-original-body"),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                                );
                            } else if let Some(summary) = state.summary_text.clone() {
                                Text(
                                    summary,
                                    Modifier::empty().test_tag("ai-summary-result-body"),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                                );
                            } else {
                                Text(
                                    if state.loading {
                                        "Generating summary via Telegram…"
                                    } else {
                                        "Review the disclosure above, then tap Generate Summary. You can switch to Original Text at any time."
                                    },
                                    Modifier::empty().test_tag("ai-summary-placeholder"),
                                    text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                                );
                            }

                            PillButtonEnabled(
                                if state.loading {
                                    "Summarizing…"
                                } else {
                                    "Generate Summary"
                                }
                                .to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                !state.loading,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("ai-summary-run"),
                                move || vm.get().on_run_summary(None, None),
                            );
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        });
    });
}
