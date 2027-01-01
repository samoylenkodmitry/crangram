//! Liquid Glass poll/quiz creation modal and paginated public poll voter list modal.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use crangram_client::{
    ChatId, ClientCommand, MAX_POLL_OPTIONS, MIN_POLL_OPTIONS, PollDraft, PollMediaDraft,
    PollOptionView, PollVoterEntry, PollVotersState, SharedBytes,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, BoxWithConstraints, BoxWithConstraintsScope, Column, ColumnSpec,
        FileFilter, FilePickerOptions, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Point, Row, RowSpec, ScrollState, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, key, remember, rememberLazyListState,
        rememberMutableStateOf, rememberOpenFileLauncher,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, rememberCoroutineScope};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::ChatViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton,
        PillButtonEnabled, StyledTextField, glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToggleState {
    Off,
    On,
}

impl ToggleState {
    const fn from_flag(flag: bool) -> Self {
        if flag { Self::On } else { Self::Off }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadState {
    Idle,
    Busy,
}

const CLOSE_TIMER_PRESETS: [(&str, Option<i32>, &str); 6] = [
    ("No limit", None, "poll-timer-none"),
    ("1m", Some(60), "poll-timer-60"),
    ("5m", Some(300), "poll-timer-300"),
    ("15m", Some(900), "poll-timer-900"),
    ("1h", Some(3_600), "poll-timer-3600"),
    ("24h", Some(86_400), "poll-timer-86400"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
struct PollSettings {
    anonymous: bool,
    multiple_choice: bool,
    quiz: bool,
    shuffle_answers: bool,
    revoting_disabled: bool,
    open_answers: bool,
    hide_results_until_close: bool,
    close_period_secs: Option<i32>,
}

impl Default for PollSettings {
    fn default() -> Self {
        Self {
            anonymous: true,
            multiple_choice: false,
            quiz: false,
            shuffle_answers: false,
            revoting_disabled: false,
            open_answers: false,
            hide_results_until_close: false,
            close_period_secs: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PollPickTarget {
    Question,
    Option(u32),
    Solution,
}

fn infer_poll_media_mime(name: &str, declared: Option<&str>) -> String {
    if let Some(mime) = declared.filter(|m| !m.trim().is_empty()) {
        return mime.to_owned();
    }
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" | "mov" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
    .to_owned()
}

fn poll_media_picker_options() -> FilePickerOptions {
    FilePickerOptions::default().with_filter(FileFilter::new(
        "Media",
        &["png", "jpg", "jpeg", "webp", "gif", "mp4", "mov", "webm"],
    ))
}

#[composable]
pub(crate) fn PollComposerDialog(
    chat: ChatId,
    topic_id: Option<i32>,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let scope = rememberCoroutineScope();
    let question_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let description_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let solution_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let option_fields = rememberMutableStateOf(|| {
        vec![
            (0u32, TextFieldState::new("")),
            (1u32, TextFieldState::new("")),
        ]
    });
    let next_option_id = rememberMutableStateOf(|| 2u32);
    let settings = rememberMutableStateOf(PollSettings::default);
    let correct_options = rememberMutableStateOf(BTreeSet::<usize>::new);
    let question_media = rememberMutableStateOf(|| None::<PollMediaDraft>);
    let option_media_map = rememberMutableStateOf(BTreeMap::<u32, PollMediaDraft>::new);
    let solution_media = rememberMutableStateOf(|| None::<PollMediaDraft>);
    let pick_target = rememberMutableStateOf(|| None::<PollPickTarget>);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let media_launcher = rememberOpenFileLauncher("crangram.poll-media", move |picked| {
        let Some(target) = pick_target.get_non_reactive() else {
            return;
        };
        let Ok(Some(handle)) = picked else {
            return;
        };
        scope.get().launch(async move {
            let meta = handle.metadata();
            let file_name = if meta.name.trim().is_empty() {
                "poll-media.bin".to_owned()
            } else {
                meta.name.clone()
            };
            let mime_type = infer_poll_media_mime(&file_name, meta.mime_type.as_deref());
            let Ok(bytes) = handle.read_all().await else {
                return;
            };
            if bytes.is_empty() {
                return;
            }
            let attached = PollMediaDraft {
                file_name,
                mime_type,
                bytes: SharedBytes::from(bytes),
            };
            match target {
                PollPickTarget::Question => question_media.set(Some(attached)),
                PollPickTarget::Option(id) => {
                    let mut next = option_media_map.get_non_reactive();
                    next.insert(id, attached);
                    option_media_map.set(next);
                }
                PollPickTarget::Solution => solution_media.set(Some(attached)),
            }
        });
    });

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let on_close = on_close.clone();
        let launcher_outer = media_launcher.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let fields = option_fields.get();
            let cfg = settings.get();
            let chosen_correct = correct_options.get();
            let q_media = question_media.get();
            let opt_media_by_id = option_media_map.get();
            let sol_media = solution_media.get();
            let option_media_list: Vec<Option<PollMediaDraft>> = fields
                .iter()
                .map(|(id, _)| opt_media_by_id.get(id).cloned())
                .collect();
            let draft = PollDraft {
                chat,
                topic_id,
                question: question_field.text(),
                description: description_field.text(),
                options: fields.iter().map(|(_, f)| f.text()).collect(),
                anonymous: cfg.anonymous,
                multiple_choice: !cfg.quiz && cfg.multiple_choice,
                quiz: cfg.quiz,
                correct_options: if cfg.quiz {
                    chosen_correct.iter().copied().collect()
                } else {
                    Vec::new()
                },
                solution: solution_field.text(),
                close_period_secs: cfg.close_period_secs,
                shuffle_answers: cfg.shuffle_answers,
                revoting_disabled: cfg.revoting_disabled,
                open_answers: !cfg.quiz && cfg.open_answers,
                hide_results_until_close: cfg.hide_results_until_close,
                question_media: q_media.clone(),
                option_media: option_media_list,
                solution_media: if cfg.quiz { sol_media.clone() } else { None },
            };
            let validation = draft.validate();
            let can_create = validation.is_ok();
            let close_hdr = on_close.clone();
            let close_submit = on_close.clone();
            let is_quiz = cfg.quiz;
            let launcher_box = launcher_outer.clone();

            BoxWithConstraints(place, move |outer| {
                let max_h = outer.constraints().max_height;
                let dialog_mod = glass_modal_modifier(
                    Modifier::empty()
                        .padding(10.0)
                        .width_in(0.0, 440.0)
                        .fill_max_width(),
                    22.0,
                    palette,
                );
                let dialog_mod = if max_h.is_finite() && max_h > 0.0 {
                    dialog_mod.height_in(0.0, (max_h - 20.0).max(240.0))
                } else {
                    dialog_mod
                };
                let fields = fields.clone();
                let chosen_correct = chosen_correct.clone();
                let validation = validation.clone();
                let draft = draft.clone();
                let close_hdr = close_hdr.clone();
                let close_submit = close_submit.clone();
                let q_media = q_media.clone();
                let opt_media_by_id = opt_media_by_id.clone();
                let sol_media = sol_media.clone();
                let launcher_box = launcher_box.clone();

                Column(
                    dialog_mod
                        .keep_taps()
                        .padding(12.0)
                        .test_tag("poll-composer-dialog"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        let close_btn = close_hdr.clone();
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_each(2.0, 0.0, 0.0, 0.0),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                VectorIcon(IconKind::Stats, palette.accent_text, 18.0);
                                TextWithOptions(
                                    if is_quiz { "New Quiz" } else { "New Poll" }.to_owned(),
                                    Modifier::empty().weight(1.0),
                                    text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                    single_line_options(),
                                );
                                let close_cb = close_btn.clone();
                                VectorIconButtonWithModifier(
                                    IconKind::Close,
                                    IconButtonSpec::round(
                                        palette.surface,
                                        palette.text_secondary,
                                        32.0,
                                    ),
                                    Modifier::empty().test_tag("poll-composer-close"),
                                    move || close_cb.call(),
                                );
                            },
                        );

                        let body_fields = fields.clone();
                        let body_correct = chosen_correct.clone();
                        let body_q_media = q_media.clone();
                        let body_opt_media = opt_media_by_id.clone();
                        let body_sol_media = sol_media.clone();
                        let body_launcher = launcher_box.clone();
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .weight(1.0)
                                .clip_to_bounds()
                                .vertical_scroll(scroll, false),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                            move || {
                                Text(
                                    "Question",
                                    Modifier::empty().padding_symmetric(4.0, 0.0),
                                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                                );
                                StyledTextField(
                                    question_field,
                                    InputFieldSpec::single_line("Ask a question…"),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("poll-question-input"),
                                    palette,
                                );
                                let q_launcher = body_launcher.clone();
                                if let Some(ref attached) = body_q_media {
                                    let label = format!("Media: {} ×", attached.file_name);
                                    PillButton(
                                        label,
                                        palette.accent_soft,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("poll-question-media-chip"),
                                        move || question_media.set(None),
                                    );
                                } else {
                                    PillButton(
                                        "+ Attach Question Media".to_owned(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("poll-attach-question-media"),
                                        move || {
                                            pick_target.set(Some(PollPickTarget::Question));
                                            q_launcher.launch(poll_media_picker_options());
                                        },
                                    );
                                }

                                Text(
                                    "Description (optional)",
                                    Modifier::empty().padding_symmetric(4.0, 0.0),
                                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                                );
                                StyledTextField(
                                    description_field,
                                    InputFieldSpec::single_line("Add context or rules…"),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("poll-description-input"),
                                    palette,
                                );

                                Text(
                                    if is_quiz {
                                        "Answer options (mark one or more correct)"
                                    } else {
                                        "Answer options"
                                    },
                                    Modifier::empty().padding_symmetric(4.0, 0.0),
                                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                                );

                                let option_count = body_fields.len();
                                for (idx, (id, field)) in body_fields.iter().copied().enumerate() {
                                    let is_correct = is_quiz && body_correct.contains(&idx);
                                    let opt_attached = body_opt_media.get(&id).cloned();
                                    let opt_launcher = body_launcher.clone();
                                    key(id, move || {
                                        Column(
                                            Modifier::empty().fill_max_width(),
                                            ColumnSpec::new().vertical_arrangement(
                                                LinearArrangement::SpacedBy(4.0),
                                            ),
                                            move || {
                                                let row_launcher = opt_launcher.clone();
                                                let has_opt_media = opt_attached.is_some();
                                                Row(
                                                    Modifier::empty().fill_max_width(),
                                                    RowSpec::new()
                                                        .horizontal_arrangement(
                                                            LinearArrangement::SpacedBy(6.0),
                                                        )
                                                        .vertical_alignment(
                                                            VerticalAlignment::CenterVertically,
                                                        ),
                                                    move || {
                                                        if is_quiz {
                                                            let bg = if is_correct {
                                                                palette.accent_soft
                                                            } else {
                                                                palette.surface
                                                            };
                                                            let fg = if is_correct {
                                                                palette.accent_text
                                                            } else {
                                                                palette.text_muted
                                                            };
                                                            VectorIconButtonWithModifier(
                                                                IconKind::Check,
                                                                IconButtonSpec::round(bg, fg, 34.0),
                                                                Modifier::empty().test_tag(
                                                                    format!("poll-correct-{idx}"),
                                                                ),
                                                                move || {
                                                                    let mut next = correct_options
                                                                        .get_non_reactive();
                                                                    if !next.remove(&idx) {
                                                                        next.insert(idx);
                                                                    }
                                                                    correct_options.set(next);
                                                                },
                                                            );
                                                        }
                                                        StyledTextField(
                                                            field,
                                                            InputFieldSpec::single_line(
                                                                "Option text",
                                                            ),
                                                            Modifier::empty().weight(1.0).test_tag(
                                                                format!("poll-option-input-{idx}"),
                                                            ),
                                                            palette,
                                                        );
                                                        let attach_launcher = row_launcher.clone();
                                                        VectorIconButtonWithModifier(
                                                            IconKind::Photo,
                                                            IconButtonSpec::round(
                                                                if has_opt_media {
                                                                    palette.accent_soft
                                                                } else {
                                                                    palette.surface
                                                                },
                                                                if has_opt_media {
                                                                    palette.accent_text
                                                                } else {
                                                                    palette.text_secondary
                                                                },
                                                                32.0,
                                                            ),
                                                            Modifier::empty().test_tag(format!(
                                                                "poll-attach-option-media-{idx}"
                                                            )),
                                                            move || {
                                                                pick_target.set(Some(
                                                                    PollPickTarget::Option(id),
                                                                ));
                                                                attach_launcher.launch(
                                                                    poll_media_picker_options(),
                                                                );
                                                            },
                                                        );
                                                        if option_count > MIN_POLL_OPTIONS {
                                                            VectorIconButtonWithModifier(
                                                                IconKind::Trash,
                                                                IconButtonSpec::round(
                                                                    palette.surface,
                                                                    palette.text_secondary,
                                                                    32.0,
                                                                ),
                                                                Modifier::empty().test_tag(
                                                                    format!(
                                                                        "poll-remove-option-{idx}"
                                                                    ),
                                                                ),
                                                                move || {
                                                                    let mut next = option_fields
                                                                        .get_non_reactive();
                                                                    if idx < next.len()
                                                                        && next.len()
                                                                            > MIN_POLL_OPTIONS
                                                                    {
                                                                        let (removed_id, _) =
                                                                            next.remove(idx);
                                                                        option_fields.set(next);
                                                                        let mut next_media =
                                                                            option_media_map
                                                                                .get_non_reactive();
                                                                        next_media
                                                                            .remove(&removed_id);
                                                                        option_media_map
                                                                            .set(next_media);
                                                                        let adjusted =
                                                                            correct_options
                                                                                .get_non_reactive()
                                                                                .into_iter()
                                                                                .filter_map(|c| {
                                                                                    if c == idx {
                                                                                        None
                                                                                    } else if c
                                                                                        > idx
                                                                                    {
                                                                                        Some(c - 1)
                                                                                    } else {
                                                                                        Some(c)
                                                                                    }
                                                                                })
                                                                                .collect();
                                                                        correct_options
                                                                            .set(adjusted);
                                                                    }
                                                                },
                                                            );
                                                        }
                                                    },
                                                );
                                                if let Some(ref attached) = opt_attached {
                                                    let label =
                                                        format!("Media: {} ×", attached.file_name);
                                                    PillButton(
                                                        label,
                                                        palette.accent_soft,
                                                        palette.accent_text,
                                                        Modifier::empty().test_tag(format!(
                                                            "poll-option-media-chip-{idx}"
                                                        )),
                                                        move || {
                                                            let mut next =
                                                                option_media_map.get_non_reactive();
                                                            next.remove(&id);
                                                            option_media_map.set(next);
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                    });
                                }

                                if option_count < MAX_POLL_OPTIONS {
                                    PillButton(
                                        format!("+ Add option ({option_count}/{MAX_POLL_OPTIONS})"),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("poll-add-option"),
                                        move || {
                                            let mut next = option_fields.get_non_reactive();
                                            if next.len() < MAX_POLL_OPTIONS {
                                                let id = next_option_id.get_non_reactive();
                                                next_option_id.set(id.wrapping_add(1));
                                                next.push((id, TextFieldState::new("")));
                                                option_fields.set(next);
                                            }
                                        },
                                    );
                                }

                                PollSettingsSection(settings, palette);

                                if is_quiz {
                                    Text(
                                        "Explanation (optional)",
                                        Modifier::empty().padding_symmetric(4.0, 0.0),
                                        text_style(
                                            12.5,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_secondary,
                                        ),
                                    );
                                    StyledTextField(
                                        solution_field,
                                        InputFieldSpec::single_line("Shown after answering…"),
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("poll-solution-input"),
                                        palette,
                                    );
                                    let sol_launcher = body_launcher.clone();
                                    if let Some(ref attached) = body_sol_media {
                                        let label =
                                            format!("Explanation media: {} ×", attached.file_name);
                                        PillButton(
                                            label,
                                            palette.accent_soft,
                                            palette.accent_text,
                                            Modifier::empty().test_tag("poll-solution-media-chip"),
                                            move || solution_media.set(None),
                                        );
                                    } else {
                                        PillButton(
                                            "+ Attach Explanation Media".to_owned(),
                                            palette.surface,
                                            palette.accent_text,
                                            Modifier::empty()
                                                .test_tag("poll-attach-solution-media"),
                                            move || {
                                                pick_target.set(Some(PollPickTarget::Solution));
                                                sol_launcher.launch(poll_media_picker_options());
                                            },
                                        );
                                    }
                                }
                            },
                        );

                        if let Err(err) = validation.clone() {
                            Text(
                                err.to_string(),
                                Modifier::empty()
                                    .padding_symmetric(4.0, 0.0)
                                    .test_tag("poll-validation-hint"),
                                text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                            );
                        }

                        let submit_draft = draft.clone();
                        let close_after = close_submit.clone();
                        PillButtonEnabled(
                            if is_quiz {
                                "Create quiz"
                            } else {
                                "Create poll"
                            }
                            .to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            can_create,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("poll-create-submit"),
                            move || {
                                vm.get().on_create_poll(submit_draft.clone());
                                close_after.call();
                            },
                        );
                    },
                );
            });
        });
    });
}

#[composable]
fn PollSettingsSection(settings: cranpose::MutableState<PollSettings>, palette: CrangramPalette) {
    let cfg = settings.get();
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(8.0),
        move || {
            PollToggleChip(
                "Anonymous",
                ToggleState::from_flag(cfg.anonymous),
                "poll-toggle-anonymous",
                palette,
                Callback::new(move || {
                    let mut next = settings.get_non_reactive();
                    next.anonymous = !next.anonymous;
                    settings.set(next);
                }),
            );
            if !cfg.quiz {
                PollToggleChip(
                    "Multiple answers",
                    ToggleState::from_flag(cfg.multiple_choice),
                    "poll-toggle-multiple",
                    palette,
                    Callback::new(move || {
                        let mut next = settings.get_non_reactive();
                        next.multiple_choice = !next.multiple_choice;
                        settings.set(next);
                    }),
                );
            }
            PollToggleChip(
                "Quiz mode",
                ToggleState::from_flag(cfg.quiz),
                "poll-toggle-quiz",
                palette,
                Callback::new(move || {
                    let mut next = settings.get_non_reactive();
                    next.quiz = !next.quiz;
                    if next.quiz {
                        next.multiple_choice = false;
                        next.open_answers = false;
                    }
                    settings.set(next);
                }),
            );
            PollToggleChip(
                "Shuffle options",
                ToggleState::from_flag(cfg.shuffle_answers),
                "poll-toggle-shuffle",
                palette,
                Callback::new(move || {
                    let mut next = settings.get_non_reactive();
                    next.shuffle_answers = !next.shuffle_answers;
                    settings.set(next);
                }),
            );
            PollToggleChip(
                "No revoting",
                ToggleState::from_flag(cfg.revoting_disabled),
                "poll-toggle-no-revote",
                palette,
                Callback::new(move || {
                    let mut next = settings.get_non_reactive();
                    next.revoting_disabled = !next.revoting_disabled;
                    settings.set(next);
                }),
            );
            if !cfg.quiz {
                PollToggleChip(
                    "Allow suggestions",
                    ToggleState::from_flag(cfg.open_answers),
                    "poll-toggle-open-answers",
                    palette,
                    Callback::new(move || {
                        let mut next = settings.get_non_reactive();
                        next.open_answers = !next.open_answers;
                        settings.set(next);
                    }),
                );
            }
            PollToggleChip(
                "Hide results until close",
                ToggleState::from_flag(cfg.hide_results_until_close),
                "poll-toggle-hide-results",
                palette,
                Callback::new(move || {
                    let mut next = settings.get_non_reactive();
                    next.hide_results_until_close = !next.hide_results_until_close;
                    settings.set(next);
                }),
            );
        },
    );

    Text(
        "Time limit",
        Modifier::empty().padding_symmetric(4.0, 0.0),
        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
    );
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(8.0),
        move || {
            for (label, period, tag) in CLOSE_TIMER_PRESETS {
                PollToggleChip(
                    label,
                    ToggleState::from_flag(cfg.close_period_secs == period),
                    tag,
                    palette,
                    Callback::new(move || {
                        let mut next = settings.get_non_reactive();
                        next.close_period_secs = period;
                        settings.set(next);
                    }),
                );
            }
        },
    );
}

#[composable]
fn PollToggleChip(
    label: &'static str,
    state: ToggleState,
    tag: &'static str,
    palette: CrangramPalette,
    on_toggle: Callback,
) {
    let active = state == ToggleState::On;
    let bg = if active {
        palette.accent_soft
    } else {
        palette.surface
    };
    let fg = if active {
        palette.accent_text
    } else {
        palette.text_primary
    };
    Row(
        crate::glass::panel(Modifier::empty(), 16.0, bg)
            .clickable(move |_: Point| on_toggle.call())
            .padding_symmetric(11.0, 7.0)
            .test_tag(tag),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if active {
                VectorIcon(IconKind::Check, fg, 13.0);
            }
            TextWithOptions(
                label.to_owned(),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, fg),
                single_line_options(),
            );
        },
    );
}

#[composable]
pub(crate) fn PollVotersSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let Some(state) = services
        .get()
        .telegram
        .poll_voters()
        .collectAsStateWithLifecycle()
        .get()
    else {
        return;
    };
    PollVotersDialog(state, services, palette);
}

#[composable]
fn PollVotersDialog(
    state: PollVotersState,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let list_state = rememberLazyListState();
    crate::list_actions::ActionDialog(
        Callback::new(move || {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::ClosePollVoters);
        }),
        move |place| {
            let state = state.clone();
            LiquidTheme(palette.liquid_theme(), move || {
                let chat = state.chat;
                let message_id = state.message_id;
                let question = state.question.clone();
                let options: Arc<[PollOptionView]> = Arc::from(state.options.as_slice());
                let selected_option = state.selected_option.clone();
                let total_count = state.total_count;
                let voters: Arc<[PollVoterEntry]> = Arc::from(state.voters.as_slice());
                let has_more = state.next_offset.is_some();
                let loading = if state.loading {
                    LoadState::Busy
                } else {
                    LoadState::Idle
                };
                let error = state.error.clone();

                Column(
                    glass_modal_modifier(
                        place.padding(10.0).width_in(0.0, 440.0).fill_max_width(),
                        22.0,
                        palette,
                    )
                    .keep_taps()
                    .padding(12.0)
                    .test_tag("poll-voters-dialog"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                    move || {
                        let subtitle = question.clone();
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_each(2.0, 0.0, 0.0, 0.0),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                VectorIcon(IconKind::Stats, palette.accent_text, 18.0);
                                let sub = subtitle.clone();
                                Column(
                                    Modifier::empty().weight(1.0),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(1.5)),
                                    move || {
                                        TextWithOptions(
                                            format!("Poll voters ({total_count})"),
                                            Modifier::empty(),
                                            text_style(
                                                16.5,
                                                FontWeight::SEMI_BOLD,
                                                palette.text_primary,
                                            ),
                                            single_line_options(),
                                        );
                                        if !sub.is_empty() {
                                            TextWithOptions(
                                                sub.clone(),
                                                Modifier::empty(),
                                                text_style(
                                                    12.0,
                                                    FontWeight::MEDIUM,
                                                    palette.text_secondary,
                                                ),
                                                single_line_options(),
                                            );
                                        }
                                    },
                                );
                                VectorIconButtonWithModifier(
                                    IconKind::Close,
                                    IconButtonSpec::round(
                                        palette.surface,
                                        palette.text_secondary,
                                        32.0,
                                    ),
                                    Modifier::empty().test_tag("poll-voters-close-btn"),
                                    move || {
                                        services
                                            .get()
                                            .telegram
                                            .dispatch(ClientCommand::ClosePollVoters);
                                    },
                                );
                            },
                        );

                        let filter_opts = Arc::clone(&options);
                        let active_opt = selected_option.clone();
                        FlowRow(
                            Modifier::empty().fill_max_width(),
                            FlowSpec::new()
                                .main_axis_spacing(6.0)
                                .cross_axis_spacing(6.0),
                            move || {
                                let all_active = active_opt.is_none();
                                PillButton(
                                    "All".to_owned(),
                                    if all_active {
                                        palette.accent_soft
                                    } else {
                                        palette.surface
                                    },
                                    if all_active {
                                        palette.accent_text
                                    } else {
                                        palette.text_primary
                                    },
                                    Modifier::empty().test_tag("poll-voters-filter-all"),
                                    move || {
                                        services.get().telegram.dispatch(
                                            ClientCommand::OpenPollVoters {
                                                chat,
                                                message_id,
                                                option: None,
                                            },
                                        );
                                    },
                                );
                                for (idx, opt) in filter_opts.iter().enumerate() {
                                    let opt_token = opt.option.clone();
                                    let is_active =
                                        active_opt.as_deref() == Some(opt_token.as_slice());
                                    let label = opt.text.clone();
                                    PillButton(
                                        label,
                                        if is_active {
                                            palette.accent_soft
                                        } else {
                                            palette.surface
                                        },
                                        if is_active {
                                            palette.accent_text
                                        } else {
                                            palette.text_primary
                                        },
                                        Modifier::empty()
                                            .test_tag(format!("poll-voters-filter-{idx}")),
                                        move || {
                                            services.get().telegram.dispatch(
                                                ClientCommand::OpenPollVoters {
                                                    chat,
                                                    message_id,
                                                    option: Some(opt_token.clone()),
                                                },
                                            );
                                        },
                                    );
                                }
                            },
                        );

                        if let Some(err_text) = error.clone() {
                            let retry_opt = selected_option.clone();
                            Row(
                                Modifier::empty()
                                    .fill_max_width()
                                    .background(palette.danger_soft)
                                    .rounded_corners(14.0)
                                    .padding_symmetric(10.0, 8.0),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    VectorIcon(IconKind::Alert, palette.danger_red, 16.0);
                                    Text(
                                        err_text.clone(),
                                        Modifier::empty().weight(1.0).test_tag("poll-voters-error"),
                                        text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                    );
                                    let opt = retry_opt.clone();
                                    PillButton(
                                        "Retry".to_owned(),
                                        palette.surface,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("poll-voters-retry-btn"),
                                        move || {
                                            services.get().telegram.dispatch(
                                                ClientCommand::OpenPollVoters {
                                                    chat,
                                                    message_id,
                                                    option: opt.clone(),
                                                },
                                            );
                                        },
                                    );
                                },
                            );
                        }

                        if voters.is_empty() && loading == LoadState::Busy {
                            Box(
                                Modifier::empty()
                                    .fill_max_width()
                                    .padding_symmetric(12.0, 24.0),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    Row(
                                        Modifier::empty(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                8.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            CircularProgressIndicator(
                                                Modifier::empty().size_points(16.0, 16.0),
                                                palette.accent,
                                                2.0,
                                            );
                                            Text(
                                                "Loading voters…",
                                                Modifier::empty(),
                                                text_style(
                                                    13.5,
                                                    FontWeight::MEDIUM,
                                                    palette.text_secondary,
                                                ),
                                            );
                                        },
                                    );
                                },
                            );
                        } else if voters.is_empty() {
                            Box(
                                Modifier::empty()
                                    .fill_max_width()
                                    .padding_symmetric(12.0, 20.0),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    Text(
                                        "No voters yet",
                                        Modifier::empty(),
                                        text_style(
                                            13.5,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                    );
                                },
                            );
                        } else {
                            let rows = Arc::clone(&voters);
                            let list_height = ((rows.len() as f32) * 56.0).clamp(64.0, 300.0);
                            Box(
                                Modifier::empty()
                                    .weight_with_fill(1.0, false)
                                    .height(list_height)
                                    .fill_max_width()
                                    .clip_to_bounds(),
                                BoxSpec::new(),
                                move || {
                                    let rows = Arc::clone(&rows);
                                    LazyColumn(
                                        Modifier::empty().fill_max_size(),
                                        list_state,
                                        LazyColumnSpec::new(),
                                        move |scope| {
                                            let rows = Arc::clone(&rows);
                                            scope.items(LazyItems::new(rows.len()), move |idx| {
                                                let entry = rows[idx].clone();
                                                let voter_chat = entry.chat;
                                                Box(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .padding_symmetric(0.0, 3.0),
                                                    BoxSpec::new(),
                                                    move || {
                                                        let entry = entry.clone();
                                                        Row(
                                                            Modifier::empty()
                                                                .fill_max_width()
                                                                .background(palette.surface)
                                                                .rounded_corners(14.0)
                                                                .clickable(move |_: Point| {
                                                                    let tg =
                                                                        &services.get().telegram;
                                                                    tg.dispatch(
                                                                        ClientCommand::ClosePollVoters,
                                                                    );
                                                                    tg.dispatch(
                                                                        ClientCommand::OpenChatInfo(
                                                                            voter_chat,
                                                                        ),
                                                                    );
                                                                })
                                                                .padding_symmetric(10.0, 8.0)
                                                                .test_tag(format!(
                                                                    "poll-voter-row-{idx}"
                                                                )),
                                                            RowSpec::new()
                                                                .horizontal_arrangement(
                                                                    LinearArrangement::SpacedBy(
                                                                        10.0,
                                                                    ),
                                                                )
                                                                .vertical_alignment(
                                                                    VerticalAlignment::CenterVertically,
                                                                ),
                                                            move || {
                                                                Avatar(
                                                                    entry.name.clone(),
                                                                    AvatarSpec {
                                                                        color_index: entry
                                                                            .avatar_color,
                                                                        size: 36.0,
                                                                        online: false,
                                                                        is_secret: false,
                                                                        ring_color: palette.surface,
                                                                        cache_key: Some(format!(
                                                                            "voter-{}",
                                                                            voter_chat.stable_key()
                                                                        )),
                                                                        image_bytes: entry
                                                                            .avatar_bytes
                                                                            .clone(),
                                                                    },
                                                                    palette,
                                                                );
                                                                let name = entry.name.clone();
                                                                let meta = voter_subtitle(&entry);
                                                                let date = entry.date_label.clone();
                                                                Column(
                                                                    Modifier::empty().weight(1.0),
                                                                    ColumnSpec::new()
                                                                        .vertical_arrangement(
                                                                            LinearArrangement::SpacedBy(
                                                                                1.5,
                                                                            ),
                                                                        ),
                                                                    move || {
                                                                        TextWithOptions(
                                                                            name.clone(),
                                                                            Modifier::empty(),
                                                                            text_style(
                                                                                14.0,
                                                                                FontWeight::SEMI_BOLD,
                                                                                palette.text_primary,
                                                                            ),
                                                                            single_line_options(),
                                                                        );
                                                                        if !meta.is_empty() {
                                                                            TextWithOptions(
                                                                                meta.clone(),
                                                                                Modifier::empty(),
                                                                                text_style(
                                                                                    12.0,
                                                                                    FontWeight::MEDIUM,
                                                                                    palette
                                                                                        .text_secondary,
                                                                                ),
                                                                                single_line_options(),
                                                                            );
                                                                        }
                                                                    },
                                                                );
                                                                Text(
                                                                    date,
                                                                    Modifier::empty(),
                                                                    text_style(
                                                                        11.5,
                                                                        FontWeight::MEDIUM,
                                                                        palette.text_muted,
                                                                    ),
                                                                );
                                                            },
                                                        );
                                                    },
                                                );
                                            });
                                        },
                                    );
                                    CrangramVerticalScrollbar(
                                        list_state,
                                        palette,
                                        Modifier::empty().align(Alignment::CENTER_END),
                                    );
                                },
                            );
                        }

                        if has_more {
                            PillButtonEnabled(
                                if loading == LoadState::Busy {
                                    "Loading…"
                                } else {
                                    "Load more voters"
                                }
                                .to_owned(),
                                palette.accent_soft,
                                palette.accent_text,
                                loading == LoadState::Idle,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("poll-voters-load-more"),
                                move || {
                                    services
                                        .get()
                                        .telegram
                                        .dispatch(ClientCommand::LoadMorePollVoters);
                                },
                            );
                        }
                    },
                );
            });
        },
    );
}

fn voter_subtitle(entry: &PollVoterEntry) -> String {
    let mut parts = Vec::with_capacity(3);
    if let Some(u) = entry.username.as_deref().filter(|s| !s.is_empty()) {
        parts.push(format!("@{u}"));
    }
    if !entry.option_labels.is_empty() {
        parts.push(entry.option_labels.join(", "));
    }
    let date = entry.date_label.trim();
    if !date.is_empty() {
        parts.push(date.to_owned());
    }
    parts.join(" · ")
}
