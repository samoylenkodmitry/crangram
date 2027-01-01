//! 1:1 call history dialog (`All Calls` / `Missed` filter, pagination, redial)
//! and post-call quality feedback dialog (`phone.setCallRating`, `phone.saveCallDebug`) (`C03`).

use crangram_client::{
    CallDebugConsent, CallDirectionKind, CallHistoryEntry, CallHistoryFilter, CallHistoryPage,
    ChatId, PendingCallFeedback,
};
use crangram_voip::protocol::CallMedia;
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::{CallPresentation, CallViewModel},
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, format_duration, glass_modal_modifier, single_line_options,
    },
};

#[composable]
pub(crate) fn CallHistoryDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let vm = viewModel((), move |scope| {
        CallViewModel::new(
            scope,
            services.get().telegram.clone(),
            CallPresentation::FullScreen,
        )
    });
    let state = vm.get().call_history().collectAsStateWithLifecycle().get();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let conference_link_field = remember(|| TextFieldState::new("")).with(|s| *s);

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
                        .width_in(300.0, 440.0)
                        .height_in(0.0, 620.0)
                        .fill_max_width(),
                    22.0,
                    palette,
                )
                .clip_to_bounds()
                .keep_taps()
                .test_tag("call-history-dialog"),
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
                            let active_filter = state.filter;
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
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
                                            VectorIcon(IconKind::Phone, palette.accent_text, 18.0);
                                            Text(
                                                "Recent Calls",
                                                Modifier::empty(),
                                                text_style(
                                                    16.0,
                                                    FontWeight::BOLD,
                                                    palette.text_primary,
                                                ),
                                            );
                                        },
                                    );
                                    let close_right = close_btn.clone();
                                    Row(
                                        Modifier::empty(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                6.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            PillButtonEnabled(
                                                if state.loading {
                                                    "Loading…"
                                                } else {
                                                    "Refresh"
                                                }
                                                .to_owned(),
                                                palette.surface_elevated,
                                                palette.accent_text,
                                                !state.loading,
                                                Modifier::empty().test_tag("call-history-refresh"),
                                                move || {
                                                    vm.get().on_load_history(
                                                        active_filter,
                                                        CallHistoryPage::Initial,
                                                    );
                                                },
                                            );
                                            let close_click = close_right.clone();
                                            VectorIconButtonWithModifier(
                                                IconKind::Close,
                                                IconButtonSpec::round(
                                                    palette.surface,
                                                    palette.text_secondary,
                                                    32.0,
                                                ),
                                                Modifier::empty().test_tag("call-history-close"),
                                                move || close_click.call(),
                                            );
                                        },
                                    );
                                },
                            );

                            let close_conf = close_col.clone();
                            let close_join = close_col.clone();
                            let link_val = conference_link_field.text();
                            let can_open_link = !link_val.trim().is_empty();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .background(palette.surface)
                                    .rounded_corners(14.0)
                                    .padding(10.0)
                                    .test_tag("call-history-conference-section"),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    let close_new = close_conf.clone();
                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            Text(
                                                "Encrypted Conference",
                                                Modifier::empty(),
                                                text_style(
                                                    13.0,
                                                    FontWeight::SEMI_BOLD,
                                                    palette.text_primary,
                                                ),
                                            );
                                            let c_new = close_new.clone();
                                            PillButton(
                                                "New Conference Link".to_owned(),
                                                palette.accent,
                                                palette.text_on_accent,
                                                Modifier::empty()
                                                    .test_tag("call-history-new-conference"),
                                                move || {
                                                    vm.get().on_create_conference();
                                                    c_new.call();
                                                },
                                            );
                                        },
                                    );
                                    let close_open = close_join.clone();
                                    Row(
                                        Modifier::empty().fill_max_width(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                6.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            Box(
                                                Modifier::empty().weight(1.0),
                                                BoxSpec::new(),
                                                move || {
                                                    StyledTextField(
                                                        conference_link_field,
                                                        InputFieldSpec::single_line(
                                                            "t.me/call/… link or slug",
                                                        ),
                                                        Modifier::empty()
                                                            .fill_max_width()
                                                            .test_tag(
                                                                "call-history-conference-input",
                                                            ),
                                                        palette,
                                                    );
                                                },
                                            );
                                            let c_open = close_open.clone();
                                            PillButtonEnabled(
                                                "Open".to_owned(),
                                                palette.surface_elevated,
                                                palette.accent_text,
                                                can_open_link,
                                                Modifier::empty()
                                                    .test_tag("call-history-open-conference"),
                                                move || {
                                                    let raw = conference_link_field.text();
                                                    vm.get().on_open_conference_link(raw);
                                                    conference_link_field.set_text("");
                                                    c_open.call();
                                                },
                                            );
                                        },
                                    );
                                },
                            );

                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    for filter in
                                        [CallHistoryFilter::All, CallHistoryFilter::Missed]
                                    {
                                        let selected = state.filter == filter;
                                        PillButton(
                                            filter.label().to_owned(),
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
                                            Modifier::empty().weight(1.0).test_tag(format!(
                                                "call-history-tab-{}",
                                                filter.slug()
                                            )),
                                            move || {
                                                vm.get().on_load_history(
                                                    filter,
                                                    CallHistoryPage::Initial,
                                                );
                                            },
                                        );
                                    }
                                },
                            );

                            if let Some(err) = state.error.clone() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("call-history-error"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }

                            if !state.loaded && !state.loading {
                                PillButton(
                                    "Load Call History".to_owned(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("call-history-load"),
                                    move || {
                                        vm.get().on_load_history(
                                            active_filter,
                                            CallHistoryPage::Initial,
                                        );
                                    },
                                );
                            } else if state.entries.is_empty() && !state.loading {
                                Text(
                                    if state.filter == CallHistoryFilter::Missed {
                                        "No missed calls."
                                    } else {
                                        "No recent 1:1 calls."
                                    },
                                    Modifier::empty().test_tag("call-history-empty"),
                                    text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                                );
                            } else {
                                for entry in state.entries.iter().cloned() {
                                    CallHistoryRow(entry, vm, close_col.clone(), palette);
                                }
                                if state.has_more {
                                    PillButtonEnabled(
                                        if state.loading {
                                            "Loading older calls…"
                                        } else {
                                            "Load Older Calls"
                                        }
                                        .to_owned(),
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        !state.loading,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("call-history-load-more"),
                                        move || {
                                            vm.get().on_load_history(
                                                active_filter,
                                                CallHistoryPage::Older,
                                            );
                                        },
                                    );
                                }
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
        });
    });
}

#[composable]
fn CallHistoryRow(
    entry: CallHistoryEntry,
    vm: Handle<CallViewModel>,
    on_close: Callback,
    palette: CrangramPalette,
) {
    let dir_color = if entry.direction == CallDirectionKind::Missed {
        palette.danger_red
    } else {
        palette.text_secondary
    };
    let kind_label = if entry.is_video { "Video" } else { "Voice" };
    let subtitle = match entry.duration_secs {
        Some(secs) if secs > 0 => format!(
            "{} {kind_label} · {} · {}",
            entry.direction.label(),
            format_duration(secs),
            entry.time_label
        ),
        _ => format!(
            "{} {kind_label} · {}",
            entry.direction.label(),
            entry.time_label
        ),
    };
    let msg_id = entry.message_id;
    let peer_chat = entry.peer_chat;
    let peer_name = entry.peer_name;

    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("call-history-entry-{msg_id}")),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let open_close = on_close.clone();
            let title = peer_name.clone();
            let sub = subtitle.clone();
            Column(
                Modifier::empty().weight(1.0).clickable(move |_: Point| {
                    vm.get().on_open_chat(peer_chat);
                    open_close.call();
                }),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        title.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        sub.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, dir_color),
                        single_line_options(),
                    );
                },
            );
            if let ChatId::User(uid) = peer_chat {
                let voice_name = peer_name.clone();
                let voice_close = on_close.clone();
                VectorIconButtonWithModifier(
                    IconKind::Phone,
                    IconButtonSpec::round(palette.surface_elevated, palette.accent_text, 32.0),
                    Modifier::empty().test_tag(format!("call-history-redial-voice-{msg_id}")),
                    move || {
                        vm.get()
                            .on_redial(uid, voice_name.clone(), CallMedia::Audio);
                        voice_close.call();
                    },
                );
                let video_name = peer_name.clone();
                let video_close = on_close.clone();
                VectorIconButtonWithModifier(
                    IconKind::Video,
                    IconButtonSpec::round(palette.surface_elevated, palette.accent_text, 32.0),
                    Modifier::empty().test_tag(format!("call-history-redial-video-{msg_id}")),
                    move || {
                        vm.get()
                            .on_redial(uid, video_name.clone(), CallMedia::Video);
                        video_close.call();
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn CallFeedbackDialog(
    feedback: PendingCallFeedback,
    vm: Handle<CallViewModel>,
    palette: CrangramPalette,
) {
    let selected_stars = rememberMutableStateOf(|| 5u8);
    let include_debug = rememberMutableStateOf(|| feedback.need_debug);
    let comment_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let on_dismiss = Callback::new(move || vm.get().on_dismiss_feedback());

    crate::list_actions::ActionDialog(on_dismiss.clone(), move |place| {
        let fb = feedback.clone();
        let on_dismiss = on_dismiss.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let fb = fb.clone();
            let close_hdr = on_dismiss.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 400.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .padding(16.0)
                .test_tag("call-feedback-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    let header_title = format!("Rate Call with {}", fb.peer_name);
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            TextWithOptions(
                                header_title.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(15.5, FontWeight::BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            let close_click = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    30.0,
                                ),
                                Modifier::empty().test_tag("call-feedback-dismiss"),
                                move || close_click.call(),
                            );
                        },
                    );

                    Text(
                        format!(
                            "{} · {}",
                            if fb.is_video {
                                "Video call"
                            } else {
                                "Voice call"
                            },
                            format_duration(fb.duration_secs)
                        ),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    );

                    if fb.submitted {
                        Text(
                            "Feedback submitted. Thank you!",
                            Modifier::empty().test_tag("call-feedback-submitted"),
                            text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                        );
                        PillButton(
                            "Done".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("call-feedback-done"),
                            move || vm.get().on_dismiss_feedback(),
                        );
                        return;
                    }

                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let current = selected_stars.get();
                            for star in 1u8..=5 {
                                let active = star <= current;
                                PillButtonEnabled(
                                    format!("{star}★"),
                                    if active {
                                        palette.accent
                                    } else {
                                        palette.surface_elevated
                                    },
                                    if active {
                                        palette.text_on_accent
                                    } else {
                                        palette.text_primary
                                    },
                                    !fb.submitting,
                                    Modifier::empty()
                                        .weight(1.0)
                                        .test_tag(format!("call-feedback-star-{star}")),
                                    move || selected_stars.set(star),
                                );
                            }
                        },
                    );

                    StyledTextField(
                        comment_state,
                        InputFieldSpec::single_line("Optional comment on call quality…"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("call-feedback-comment"),
                        palette,
                    );

                    if fb.debug_json.is_some() {
                        let share_debug = include_debug.get();
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                Text(
                                    "Attach anonymized connection debug log",
                                    Modifier::empty().weight(1.0),
                                    text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
                                );
                                PillButtonEnabled(
                                    if share_debug { "Include" } else { "Omit" }.to_owned(),
                                    if share_debug {
                                        palette.accent
                                    } else {
                                        palette.surface_elevated
                                    },
                                    if share_debug {
                                        palette.text_on_accent
                                    } else {
                                        palette.text_secondary
                                    },
                                    !fb.submitting,
                                    Modifier::empty().test_tag("call-feedback-debug-toggle"),
                                    move || include_debug.set(!share_debug),
                                );
                            },
                        );
                    }

                    if let Some(err) = fb.error.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("call-feedback-error"),
                            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }

                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            PillButtonEnabled(
                                if fb.submitting {
                                    "Sending…"
                                } else {
                                    "Send Feedback"
                                }
                                .to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                !fb.submitting,
                                Modifier::empty()
                                    .weight(1.0)
                                    .test_tag("call-feedback-submit"),
                                move || {
                                    let consent = if include_debug.get() {
                                        CallDebugConsent::Include
                                    } else {
                                        CallDebugConsent::Omit
                                    };
                                    vm.get().on_submit_feedback(
                                        selected_stars.get(),
                                        comment_state.text(),
                                        consent,
                                    );
                                },
                            );
                            PillButtonEnabled(
                                "Skip".to_owned(),
                                palette.surface_elevated,
                                palette.text_secondary,
                                !fb.submitting,
                                Modifier::empty().test_tag("call-feedback-skip"),
                                move || vm.get().on_dismiss_feedback(),
                            );
                        },
                    );
                },
            );
        });
    });
}
