//! Interactive Telegram Layer 237 report modal supporting server-driven `messages.report`
//! option trees, comment steps, `account.reportPeer`, and quick `messages.reportSpam`.

use std::sync::Arc;

use crangram_client::model::{
    ChatId, ClientCommand, PeerReportReason, ReportFlow, ReportOption, ReportStep, ReportTarget,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LinearArrangement, Modifier, Point, Row, RowSpec, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, key, remember, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SubmitState {
    Idle,
    Busy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CommentPolicy {
    Optional,
    Required,
}

#[composable]
pub(crate) fn ReportSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let Some(flow) = services
        .get()
        .telegram
        .report_flow()
        .collectAsStateWithLifecycle()
        .get()
    else {
        return;
    };
    ReportModal(flow, services, palette);
}

#[composable]
fn ReportModal(flow: ReportFlow, services: Handle<AppServices>, palette: CrangramPalette) {
    crate::list_actions::ActionDialog(
        Callback::new(move || services.get().telegram.dispatch(ClientCommand::CloseReport)),
        move |place| {
            let flow = flow.clone();
            LiquidTheme(palette.liquid_theme(), move || {
                let target = flow.target.clone();
                let title = flow.title.clone();
                let step = flow.step.clone();
                let can_go_back = flow.can_go_back;
                let submitting = if flow.submitting {
                    SubmitState::Busy
                } else {
                    SubmitState::Idle
                };
                let error = flow.error.clone();

                Column(
                    glass_modal_modifier(
                        place.padding(10.0).width_in(0.0, 440.0).fill_max_width(),
                        22.0,
                        palette,
                    )
                    .keep_taps()
                    .padding(12.0)
                    .test_tag("report-dialog"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                    move || {
                        let header_title = title.clone();
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_each(2.0, 0.0, 0.0, 0.0),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                if can_go_back {
                                    VectorIconButtonWithModifier(
                                        IconKind::Back,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_primary,
                                            32.0,
                                        ),
                                        Modifier::empty().test_tag("report-back-btn"),
                                        move || {
                                            services
                                                .get()
                                                .telegram
                                                .dispatch(ClientCommand::ReportBack);
                                        },
                                    );
                                } else {
                                    VectorIcon(IconKind::Alert, palette.danger_red, 18.0);
                                }
                                let sub = header_title.clone();
                                Column(
                                    Modifier::empty().weight(1.0),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(1.5)),
                                    move || {
                                        TextWithOptions(
                                            "Report".to_owned(),
                                            Modifier::empty(),
                                            text_style(
                                                17.0,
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
                                    Modifier::empty().test_tag("report-close-btn"),
                                    move || {
                                        services
                                            .get()
                                            .telegram
                                            .dispatch(ClientCommand::CloseReport);
                                    },
                                );
                            },
                        );

                        if let Some(error_text) = error.clone() {
                            let retry_target = target.clone();
                            let is_initial_loading = matches!(step, ReportStep::Loading);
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
                                        error_text.clone(),
                                        Modifier::empty().weight(1.0).test_tag("report-error"),
                                        text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                    );
                                    if is_initial_loading
                                        && let ReportTarget::Messages { chat, message_ids } =
                                            retry_target.clone()
                                    {
                                        PillButton(
                                            "Retry".into(),
                                            palette.surface,
                                            palette.accent_text,
                                            Modifier::empty().test_tag("report-retry-btn"),
                                            move || {
                                                services.get().telegram.dispatch(
                                                    ClientCommand::StartMessageReport {
                                                        chat,
                                                        message_ids: message_ids.clone(),
                                                    },
                                                );
                                            },
                                        );
                                    }
                                },
                            );
                        }

                        match step.clone() {
                            ReportStep::Loading => LoadingBody(submitting, palette),
                            ReportStep::ChooseOption { title, options } => {
                                ChooseOptionBody(
                                    title,
                                    Arc::from(options.as_slice()),
                                    submitting,
                                    services,
                                    palette,
                                );
                            }
                            ReportStep::AddComment { optional, option } => {
                                let policy = if optional {
                                    CommentPolicy::Optional
                                } else {
                                    CommentPolicy::Required
                                };
                                key(option.clone(), move || {
                                    AddCommentBody(
                                        policy,
                                        option.clone(),
                                        submitting,
                                        services,
                                        palette,
                                    );
                                });
                            }
                            ReportStep::ChoosePeerReason => {
                                PeerReasonBody(target.chat(), submitting, services, palette);
                            }
                            ReportStep::Submitted { summary } => {
                                SubmittedBody(summary, services, palette);
                            }
                        }
                    },
                );
            });
        },
    );
}

#[composable]
fn LoadingBody(submitting: SubmitState, palette: CrangramPalette) {
    Box(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 22.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if submitting == SubmitState::Busy {
                Row(
                    Modifier::empty(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(16.0, 16.0),
                            palette.accent,
                            2.0,
                        );
                        Text(
                            "Loading report options…",
                            Modifier::empty(),
                            text_style(13.5, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    },
                );
            } else {
                Text(
                    "Unable to load report options",
                    Modifier::empty(),
                    text_style(13.5, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
        },
    );
}

#[composable]
fn ChooseOptionBody(
    title: String,
    options: Arc<[ReportOption]>,
    submitting: SubmitState,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let list_state = rememberLazyListState();
    if !title.is_empty() {
        Text(
            title,
            Modifier::empty()
                .padding_symmetric(4.0, 0.0)
                .test_tag("report-prompt-title"),
            text_style(14.5, FontWeight::SEMI_BOLD, palette.text_primary),
        );
    }
    let list_height = ((options.len() as f32) * 54.0).clamp(54.0, 320.0);
    Box(
        Modifier::empty()
            .weight_with_fill(1.0, false)
            .height(list_height)
            .fill_max_width()
            .clip_to_bounds(),
        BoxSpec::new(),
        move || {
            let items = Arc::clone(&options);
            LazyColumn(
                Modifier::empty().fill_max_size(),
                list_state,
                LazyColumnSpec::new(),
                move |scope| {
                    let items = Arc::clone(&items);
                    scope.items(LazyItems::new(items.len()), move |idx| {
                        let opt = items[idx].clone();
                        let token = opt.token.clone();
                        Box(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_symmetric(0.0, 3.0),
                            BoxSpec::new(),
                            move || {
                                let label = opt.text.clone();
                                let token = token.clone();
                                Row(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .height_in(48.0, f32::INFINITY)
                                        .background(palette.surface)
                                        .rounded_corners(14.0)
                                        .clickable(move |_: Point| {
                                            if submitting == SubmitState::Idle {
                                                services.get().telegram.dispatch(
                                                    ClientCommand::ChooseReportOption {
                                                        option: token.clone(),
                                                    },
                                                );
                                            }
                                        })
                                        .padding_symmetric(12.0, 8.0)
                                        .test_tag(format!("report-option-{idx}")),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        TextWithOptions(
                                            label.clone(),
                                            Modifier::empty().weight(1.0),
                                            text_style(
                                                14.5,
                                                FontWeight::MEDIUM,
                                                palette.text_primary,
                                            ),
                                            single_line_options(),
                                        );
                                        VectorIcon(
                                            IconKind::ChevronRight,
                                            palette.text_muted,
                                            16.0,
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
    if submitting == SubmitState::Busy {
        Row(
            Modifier::empty().fill_max_width(),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedByAligned {
                    spacing: 8.0,
                    bias: 0.0,
                })
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                CircularProgressIndicator(
                    Modifier::empty().size_points(14.0, 14.0),
                    palette.accent,
                    2.0,
                );
                Text(
                    "Sending…",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                );
            },
        );
    }
}

#[composable]
fn AddCommentBody(
    policy: CommentPolicy,
    option: Vec<u8>,
    submitting: SubmitState,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let field = remember(|| TextFieldState::new("")).with(|s| *s);
    let comment = field.text();
    let can_submit = submitting == SubmitState::Idle
        && (policy == CommentPolicy::Optional || !comment.trim().is_empty());
    let prompt = match policy {
        CommentPolicy::Optional => "Additional details (optional)",
        CommentPolicy::Required => "Please describe the problem (required)",
    };
    Text(
        prompt,
        Modifier::empty().padding_symmetric(4.0, 0.0),
        text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
    );
    StyledTextField(
        field,
        InputFieldSpec::single_line("Add details"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("report-comment-input"),
        palette,
    );
    let submit_option = option;
    PillButtonEnabled(
        if submitting == SubmitState::Busy {
            "Submitting…"
        } else {
            "Submit report"
        }
        .to_owned(),
        palette.danger_soft,
        palette.danger_red,
        can_submit,
        Modifier::empty()
            .fill_max_width()
            .test_tag("report-submit-comment"),
        move || {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::SubmitMessageReportComment {
                    option: submit_option.clone(),
                    message: field.text().trim().to_owned(),
                });
        },
    );
}

#[composable]
fn PeerReasonBody(
    chat: ChatId,
    submitting: SubmitState,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let selected = rememberMutableStateOf(|| PeerReportReason::Spam);
    let comment_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let list_state = rememberLazyListState();

    PillButtonEnabled(
        "Report spam".to_owned(),
        palette.danger_soft,
        palette.danger_red,
        submitting == SubmitState::Idle,
        Modifier::empty()
            .fill_max_width()
            .test_tag("report-spam-quick-btn"),
        move || {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::ReportPeerSpam(chat));
        },
    );

    Text(
        "Or choose a specific reason",
        Modifier::empty().padding_symmetric(4.0, 0.0),
        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
    );

    let current = selected.get();
    Box(
        Modifier::empty()
            .weight_with_fill(1.0, false)
            .height(240.0)
            .fill_max_width()
            .clip_to_bounds(),
        BoxSpec::new(),
        move || {
            LazyColumn(
                Modifier::empty().fill_max_size(),
                list_state,
                LazyColumnSpec::new(),
                move |scope| {
                    scope.items(LazyItems::new(PeerReportReason::ALL.len()), move |idx| {
                        let reason = PeerReportReason::ALL[idx];
                        let is_selected = reason == current;
                        Box(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_symmetric(0.0, 2.0),
                            BoxSpec::new(),
                            move || {
                                Row(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .height_in(44.0, f32::INFINITY)
                                        .background(if is_selected {
                                            palette.accent_soft
                                        } else {
                                            palette.surface
                                        })
                                        .rounded_corners(12.0)
                                        .clickable(move |_: Point| selected.set(reason))
                                        .padding_symmetric(12.0, 6.0)
                                        .test_tag(format!("report-reason-{}", reason_slug(reason))),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        TextWithOptions(
                                            reason.label().to_owned(),
                                            Modifier::empty().weight(1.0),
                                            text_style(
                                                14.0,
                                                if is_selected {
                                                    FontWeight::SEMI_BOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                },
                                                if is_selected {
                                                    palette.accent_text
                                                } else {
                                                    palette.text_primary
                                                },
                                            ),
                                            single_line_options(),
                                        );
                                        if is_selected {
                                            VectorIcon(IconKind::Check, palette.accent_text, 16.0);
                                        }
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

    StyledTextField(
        comment_field,
        InputFieldSpec::single_line("Additional details (optional)"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("report-peer-comment-input"),
        palette,
    );

    PillButtonEnabled(
        if submitting == SubmitState::Busy {
            "Submitting…"
        } else {
            "Submit report"
        }
        .to_owned(),
        palette.accent_soft,
        palette.accent_text,
        submitting == SubmitState::Idle,
        Modifier::empty()
            .fill_max_width()
            .test_tag("report-submit-peer-btn"),
        move || {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::SubmitPeerReport {
                    chat,
                    reason: selected.get_non_reactive(),
                    message: comment_field.text().trim().to_owned(),
                });
        },
    );
}

#[composable]
fn SubmittedBody(summary: String, services: Handle<AppServices>, palette: CrangramPalette) {
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(6.0, 10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
        move || {
            let summary_text = summary.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Check, palette.accent_text, 20.0);
                    Text(
                        summary_text.clone(),
                        Modifier::empty().weight(1.0).test_tag("report-submitted"),
                        text_style(14.5, FontWeight::MEDIUM, palette.text_primary),
                    );
                },
            );
            PillButton(
                "Done".to_owned(),
                palette.accent_soft,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("report-done-btn"),
                move || {
                    services.get().telegram.dispatch(ClientCommand::CloseReport);
                },
            );
        },
    );
}

const fn reason_slug(reason: PeerReportReason) -> &'static str {
    match reason {
        PeerReportReason::Spam => "spam",
        PeerReportReason::Violence => "violence",
        PeerReportReason::Pornography => "pornography",
        PeerReportReason::ChildAbuse => "child-abuse",
        PeerReportReason::Copyright => "copyright",
        PeerReportReason::Fake => "fake",
        PeerReportReason::IllegalDrugs => "illegal-drugs",
        PeerReportReason::PersonalDetails => "personal-details",
        PeerReportReason::Other => "other",
    }
}
