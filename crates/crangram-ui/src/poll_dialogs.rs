//! Liquid Glass poll/quiz creation modal and paginated public poll voter list modal.

use std::sync::Arc;

use crangram_client::{
    ChatId, ClientCommand, MAX_POLL_OPTIONS, MIN_POLL_OPTIONS, PollDraft, PollOptionView,
    PollVoterEntry, PollVotersState,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LinearArrangement, Modifier, Point, Row, RowSpec, ScrollState, Text,
        TextFieldState, TextWithOptions, VerticalAlignment, composable, key, remember,
        rememberLazyListState, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::ChatViewModel,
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

#[composable]
pub(crate) fn PollComposerDialog(
    chat: ChatId,
    topic_id: Option<i32>,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let question_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let solution_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let option_fields = rememberMutableStateOf(|| {
        vec![
            (0u32, TextFieldState::new("")),
            (1u32, TextFieldState::new("")),
        ]
    });
    let next_option_id = rememberMutableStateOf(|| 2u32);
    let anonymous = rememberMutableStateOf(|| true);
    let multiple_choice = rememberMutableStateOf(|| false);
    let quiz = rememberMutableStateOf(|| false);
    let correct_option = rememberMutableStateOf(|| Option::<usize>::None);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let fields = option_fields.get();
            let is_anon = anonymous.get();
            let is_multi = multiple_choice.get();
            let is_quiz = quiz.get();
            let chosen_correct = correct_option.get();
            let draft = PollDraft {
                chat,
                topic_id,
                question: question_field.text(),
                options: fields.iter().map(|(_, f)| f.text()).collect(),
                anonymous: is_anon,
                multiple_choice: !is_quiz && is_multi,
                quiz: is_quiz,
                correct_option: is_quiz.then_some(chosen_correct).flatten(),
                solution: solution_field.text(),
            };
            let validation = draft.validate();
            let can_create = validation.is_ok();
            let close_hdr = on_close.clone();
            let close_submit = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(0.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .clickable(|_: Point| {})
                .vertical_scroll(scroll, false)
                .padding(12.0)
                .test_tag("poll-composer-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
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

                    Text(
                        if is_quiz {
                            "Answer options (mark the correct one)"
                        } else {
                            "Answer options"
                        },
                        Modifier::empty().padding_symmetric(4.0, 0.0),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                    );

                    let option_count = fields.len();
                    for (idx, (id, field)) in fields.iter().copied().enumerate() {
                        let is_correct = is_quiz && chosen_correct == Some(idx);
                        key(id, move || {
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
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
                                            Modifier::empty()
                                                .test_tag(format!("poll-correct-{idx}")),
                                            move || correct_option.set(Some(idx)),
                                        );
                                    }
                                    StyledTextField(
                                        field,
                                        InputFieldSpec::single_line("Option text"),
                                        Modifier::empty()
                                            .weight(1.0)
                                            .test_tag(format!("poll-option-input-{idx}")),
                                        palette,
                                    );
                                    if option_count > MIN_POLL_OPTIONS {
                                        VectorIconButtonWithModifier(
                                            IconKind::Trash,
                                            IconButtonSpec::round(
                                                palette.surface,
                                                palette.text_secondary,
                                                32.0,
                                            ),
                                            Modifier::empty()
                                                .test_tag(format!("poll-remove-option-{idx}")),
                                            move || {
                                                let mut next = option_fields.get_non_reactive();
                                                if idx < next.len() && next.len() > MIN_POLL_OPTIONS
                                                {
                                                    next.remove(idx);
                                                    option_fields.set(next);
                                                    let cur = correct_option.get_non_reactive();
                                                    let adjusted = match cur {
                                                        Some(c) if c == idx => None,
                                                        Some(c) if c > idx => Some(c - 1),
                                                        other => other,
                                                    };
                                                    correct_option.set(adjusted);
                                                }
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

                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(8.0)
                            .cross_axis_spacing(8.0),
                        move || {
                            PollToggleChip(
                                "Anonymous",
                                ToggleState::from_flag(is_anon),
                                "poll-toggle-anonymous",
                                palette,
                                Callback::new(move || anonymous.set(!anonymous.get_non_reactive())),
                            );
                            if !is_quiz {
                                PollToggleChip(
                                    "Multiple answers",
                                    ToggleState::from_flag(is_multi),
                                    "poll-toggle-multiple",
                                    palette,
                                    Callback::new(move || {
                                        multiple_choice.set(!multiple_choice.get_non_reactive());
                                    }),
                                );
                            }
                            PollToggleChip(
                                "Quiz mode",
                                ToggleState::from_flag(is_quiz),
                                "poll-toggle-quiz",
                                palette,
                                Callback::new(move || {
                                    let next = !quiz.get_non_reactive();
                                    quiz.set(next);
                                    if next {
                                        multiple_choice.set(false);
                                    }
                                }),
                            );
                        },
                    );

                    if is_quiz {
                        Text(
                            "Explanation (optional)",
                            Modifier::empty().padding_symmetric(4.0, 0.0),
                            text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                        );
                        StyledTextField(
                            solution_field,
                            InputFieldSpec::single_line("Shown after answering…"),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("poll-solution-input"),
                            palette,
                        );
                    }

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
                    .clickable(|_: Point| {})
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
    match (&entry.username, entry.option_labels.is_empty()) {
        (Some(u), false) => format!("@{u} · {}", entry.option_labels.join(", ")),
        (Some(u), true) => format!("@{u}"),
        (None, false) => entry.option_labels.join(", "),
        (None, true) => String::new(),
    }
}
