//! Group calls, voice chats, invitation links, scheduled rooms, raise hand, host moderation (`C01`),
//! and live broadcasts with viewer mode, screen sharing, recording indicators, and stream replay (`C02`).

#[cfg(feature = "video")]
mod broadcast_player;
mod conference;
#[cfg(feature = "video")]
mod receiver;
mod recording;
mod screen;

use crangram_client::{
    ActiveGroupCall, ChatId, GroupCallInviteScope, GroupCallJoinMode, GroupCallKind,
    GroupCallParticipantAction, GroupCallParticipantView, GroupCallSettingsAction, GroupCallState,
    JoinMutedPolicy, ScheduledReminderAction,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};
use cranpose_services::unix_time_secs;

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    microphone_control::{OnMicrophoneRevoked, rememberMicrophoneControl},
    presentation::GroupCallViewModel,
    quiet_tap::QuietTap as _,
    switch_row::ChoiceRow,
    tab_lens::Segment,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, glass_modal_modifier, single_line_options,
    },
};

#[composable]
pub(crate) fn GroupCallSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let vm = viewModel((), move |scope| {
        GroupCallViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    if let Some(audio) = state.audio.filter(|audio| audio.microphone) {
        OnMicrophoneRevoked(move || vm.get().on_toggle_microphone(audio));
    }
    if !state.open {
        return;
    }
    #[cfg(feature = "video")]
    let window = broadcast_player::rememberWindow(state.broadcast.as_ref());
    #[cfg(feature = "video")]
    let floating = window.active();
    #[cfg(not(feature = "video"))]
    let floating = false;
    let on_close = Callback::new(move || vm.get().on_close_sheet());
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let title_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let selected_kind = rememberMutableStateOf(|| GroupCallKind::VoiceChat);
    let schedule_offset_secs = rememberMutableStateOf(|| None::<i32>);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = state.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = state.clone();
            let close_hdr = on_close.clone();
            Box(
                if floating {
                    Modifier::empty()
                        .fill_max_size()
                        .background(palette.surface)
                } else {
                    glass_modal_modifier(
                        place
                            .padding(10.0)
                            .width_in(310.0, 480.0)
                            .height_in(0.0, 640.0)
                            .fill_max_width(),
                        22.0,
                        palette,
                    )
                }
                .clip_to_bounds()
                .keep_taps()
                .test_tag("group-call-dialog"),
                BoxSpec::new(),
                move || {
                    let state = state.clone();
                    let close_col = close_hdr.clone();
                    Column(
                        if floating {
                            Modifier::empty().fill_max_size()
                        } else {
                            Modifier::empty()
                                .fill_max_width()
                                .vertical_scroll(scroll, false)
                                .padding(16.0)
                        },
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            if !floating {
                                let close_btn = close_col.clone();
                                let header_title = state.room.as_ref().map_or_else(
                                    || {
                                        (if state.watching_story.is_some() {
                                            "Live Story"
                                        } else {
                                            "Group Call & Live Broadcast"
                                        })
                                        .to_owned()
                                    },
                                    |r| r.title.clone(),
                                );
                                let header_badge = state.room.as_ref().map(|r| r.kind.label());
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        let title_inner = header_title.clone();
                                        Column(
                                            Modifier::empty().weight(1.0),
                                            ColumnSpec::new().vertical_arrangement(
                                                LinearArrangement::SpacedBy(2.0),
                                            ),
                                            move || {
                                                TextWithOptions(
                                                    title_inner.clone(),
                                                    Modifier::empty().test_tag("group-call-title"),
                                                    text_style(
                                                        16.0,
                                                        FontWeight::BOLD,
                                                        palette.text_primary,
                                                    ),
                                                    single_line_options(),
                                                );
                                                if let Some(badge) = header_badge {
                                                    Text(
                                                        badge,
                                                        Modifier::empty()
                                                            .test_tag("group-call-kind"),
                                                        text_style(
                                                            11.5,
                                                            FontWeight::MEDIUM,
                                                            palette.accent_text,
                                                        ),
                                                    );
                                                }
                                            },
                                        );
                                        let close_click = close_btn.clone();
                                        VectorIconButtonWithModifier(
                                            IconKind::Close,
                                            IconButtonSpec::round(
                                                palette.surface,
                                                palette.text_secondary,
                                                32.0,
                                            ),
                                            Modifier::empty().test_tag("group-call-close"),
                                            move || close_click.call(),
                                        );
                                    },
                                );

                                if let Some(err) = state.error.clone() {
                                    Text(
                                        err,
                                        Modifier::empty().test_tag("group-call-error"),
                                        text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                                    );
                                }
                                if let Some(msg) = state.status_message.clone() {
                                    Text(
                                        msg,
                                        Modifier::empty().test_tag("group-call-status"),
                                        text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                                    );
                                }
                            }
                            if let Some(room) = state.room.clone() {
                                if !floating
                                    && state.recording_stopped == Some(room.call_ref)
                                    && room.record_start_date.is_none()
                                    && vm.get().self_user_id().is_some()
                                {
                                    let call = room.call_ref;
                                    PillButtonEnabled(
                                        if room.joined {
                                            "Leave and open Saved Messages"
                                        } else {
                                            "Open Saved Messages"
                                        }
                                        .into(),
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        !state.busy,
                                        Modifier::empty().test_tag("group-call-record-saved"),
                                        move || vm.get().on_open_recordings(call),
                                    );
                                }
                                #[cfg(feature = "video")]
                                if state.broadcast.is_some()
                                    || (room.can_watch_broadcast()
                                        && !state.stream_channels_loading)
                                {
                                    broadcast_player::BroadcastPlayer(
                                        &room,
                                        state.broadcast.clone(),
                                        window,
                                        vm,
                                        palette,
                                    );
                                }
                                if !floating {
                                    ActiveRoomBody(room, &state, vm, palette);
                                }
                            } else if let Some(chat) = state.target_chat {
                                CreateRoomBody(
                                    chat,
                                    state.loading,
                                    title_field,
                                    selected_kind,
                                    schedule_offset_secs,
                                    vm,
                                    palette,
                                );
                            } else if state.loading {
                                Text(
                                    if state.watching_story.is_some() {
                                        "Loading live story…"
                                    } else {
                                        "Loading conference…"
                                    },
                                    Modifier::empty().test_tag("group-call-loading"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                                );
                            }
                        },
                    );
                    if !floating {
                        CrangramVerticalScrollbar(
                            scroll,
                            palette,
                            Modifier::empty().align(Alignment::CENTER_END),
                        );
                    }
                },
            );
        });
    });
}

#[composable]
fn CreateRoomBody(
    chat: ChatId,
    loading: bool,
    title_field: TextFieldState,
    selected_kind: cranpose::prelude::MutableState<GroupCallKind>,
    schedule_offset_secs: cranpose::prelude::MutableState<Option<i32>>,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let kind = selected_kind.get();
    let sched = schedule_offset_secs.get();

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0)
            .test_tag("group-call-create-form"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Start or schedule a room",
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            StyledTextField(
                title_field,
                InputFieldSpec::single_line("Optional room or broadcast title…"),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("group-call-create-title"),
                palette,
            );
            ChoiceRow(
                vec![
                    (
                        GroupCallKind::VoiceChat,
                        Segment::tagged(GroupCallKind::VoiceChat.label(), "group-call-mode-voice"),
                    ),
                    (
                        GroupCallKind::LiveStream,
                        Segment::tagged(GroupCallKind::LiveStream.label(), "group-call-mode-live"),
                    ),
                ],
                kind,
                palette,
                move |choice| selected_kind.set(choice),
            );
            ChoiceRow(
                vec![
                    (None, Segment::tagged("Now", "group-call-sched-now")),
                    (Some(3_600), Segment::tagged("In 1h", "group-call-sched-1h")),
                    (
                        Some(86_400),
                        Segment::tagged("In 24h", "group-call-sched-24h"),
                    ),
                ],
                sched,
                palette,
                move |offset| schedule_offset_secs.set(offset),
            );
            PillButtonEnabled(
                if loading {
                    "Creating…"
                } else if sched.is_some() {
                    "Schedule Room"
                } else {
                    "Start Now"
                }
                .to_owned(),
                palette.accent,
                palette.text_on_accent,
                !loading,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("group-call-create-submit"),
                move || {
                    let schedule_date = sched.map(|offset| (unix_time_secs() as i32) + offset);
                    vm.get()
                        .on_create_room(chat, title_field.text(), schedule_date, kind);
                },
            );
        },
    );
}

// Only a receipt for an outstanding edit may clear the composer. Replacing
// the draft with the same text still advances its revision.
#[composable]
pub(crate) fn rememberCommentSubmission(field: TextFieldState, receipt: Option<i64>) -> Callback {
    let pending = rememberMutableStateOf(|| None::<(Option<i64>, u64)>);
    cranpose::LaunchedEffect(receipt, async move |_| {
        if let Some((before, revision)) = pending.get_non_reactive()
            && before != receipt
            && receipt.is_some()
        {
            if field.text_revision() == revision {
                field.edit(cranpose::TextFieldBuffer::clear);
            }
            pending.set(None);
        }
    });
    Callback::new(move || pending.set(Some((receipt, field.text_revision()))))
}

#[composable]
fn ActiveRoomBody(
    room: ActiveGroupCall,
    state: &GroupCallState,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let busy = state.busy;
    let participants_loading = state.participants_loading;
    let stream_channels_loading = state.stream_channels_loading;
    let watching = state.broadcast.is_some();
    let self_peer = vm.get().self_user_id();
    let call_ref = room.call_ref;
    let chat = room.chat;

    // Live recording indicator & room summary banner.
    FlowRow(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(6.0),
        move || {
            let count_text = format!(
                "{} {}",
                room.participants_count,
                if matches!(
                    room.kind,
                    GroupCallKind::LiveStream | GroupCallKind::LiveStory
                ) {
                    "viewers"
                } else {
                    "participants"
                }
            );
            Text(
                count_text,
                Modifier::empty().test_tag("group-call-count"),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            if room.record_start_date.is_some() {
                Text(
                    if room.record_video_active {
                        "● REC VIDEO"
                    } else {
                        "● REC AUDIO"
                    },
                    Modifier::empty().test_tag("group-call-recording-badge"),
                    text_style(11.5, FontWeight::BOLD, palette.danger_red),
                );
            }
            // Reloading the room replaces its stream and discards the current player.
            if !watching {
                PillButtonEnabled(
                    "Refresh".to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    !busy,
                    Modifier::empty().test_tag("group-call-refresh"),
                    move || vm.get().on_reload_room(chat, call_ref),
                );
            }
        },
    );

    // Scheduled room controls.
    if room.schedule_date.is_some() {
        let subscribed = room.schedule_subscribed;
        let can_manage = room.can_manage;
        Row(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface)
                .rounded_corners(12.0)
                .padding(10.0)
                .test_tag("group-call-scheduled-bar"),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpaceBetween)
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                Text(
                    "Scheduled room",
                    Modifier::empty(),
                    text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                );
                Row(
                    Modifier::empty(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move || {
                        PillButtonEnabled(
                            if subscribed {
                                "Reminder On"
                            } else {
                                "Remind Me"
                            }
                            .to_owned(),
                            if subscribed {
                                palette.accent
                            } else {
                                palette.surface_elevated
                            },
                            if subscribed {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            !busy,
                            Modifier::empty().test_tag("group-call-reminder-toggle"),
                            move || {
                                vm.get().on_toggle_reminder(if subscribed {
                                    ScheduledReminderAction::Unsubscribe
                                } else {
                                    ScheduledReminderAction::Subscribe
                                });
                            },
                        );
                        if can_manage {
                            PillButtonEnabled(
                                "Start Now".to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                !busy,
                                Modifier::empty().test_tag("group-call-start-scheduled"),
                                move || vm.get().on_start_scheduled(),
                            );
                        }
                    },
                );
            },
        );
    }

    // Join / Live participation actions.
    let joined = room.joined;
    let hand_raised = room.self_hand_raised;
    let is_conference = room.kind == GroupCallKind::Conference;
    let story = state.watching_story;
    // The room, controls and symbols belong to one published call snapshot.
    let conference = state.joined_conference();
    if let Some(audio) = state.audio.filter(|audio| {
        story.is_none()
            && (!is_conference || conference.is_some_and(|chat| chat.visit == audio.visit))
    }) {
        let unmute = if !audio.microphone && audio.ready && !audio.changing && !busy {
            Some(rememberMicrophoneControl(audio.visit, move || {
                vm.get().on_toggle_microphone(audio);
            }))
        } else {
            None
        };
        let label = if !audio.ready {
            "Connecting audio…"
        } else if audio.changing {
            "Updating microphone…"
        } else if audio.microphone {
            "Mute"
        } else {
            unmute.map_or("Unmute", |control| control.label("Unmute"))
        };
        PillButtonEnabled(
            label.to_owned(),
            if audio.microphone {
                palette.accent
            } else {
                palette.surface_elevated
            },
            if audio.microphone {
                palette.text_on_accent
            } else {
                palette.text_primary
            },
            audio.ready && !audio.changing && (!busy || audio.microphone),
            Modifier::empty().test_tag("group-call-self-mute"),
            move || {
                if let Some(control) = unmute {
                    control.press();
                } else if audio.microphone {
                    vm.get().on_toggle_microphone(audio);
                }
            },
        );
        #[cfg(feature = "video")]
        if is_conference && audio.ready && audio.can_watch {
            receiver::ParticipantVideo(
                receiver::choices(&room.participants),
                audio.visit,
                state.conference_videos.clone(),
                vm,
                palette,
            );
        }
        if let Some(screen) = audio.screen {
            cranpose::prelude::key(audio.visit, || {
                screen::Controls(audio, screen, busy, vm, palette);
            });
        }
        if is_conference && let Some(camera) = audio.camera {
            use crangram_client::{ConferenceCamera, ConferenceCameraAction};
            let enable = camera == ConferenceCamera::Off;
            let label = match camera {
                ConferenceCamera::Off => "Share camera",
                ConferenceCamera::Starting => "Cancel camera start",
                ConferenceCamera::On => "Stop sharing camera",
                ConferenceCamera::Stopping => "Stopping camera…",
            };
            PillButtonEnabled(
                label.to_owned(),
                if enable {
                    palette.surface_elevated
                } else {
                    palette.accent
                },
                if enable {
                    palette.text_primary
                } else {
                    palette.text_on_accent
                },
                if enable {
                    audio.ready && !busy
                } else {
                    camera != ConferenceCamera::Stopping
                },
                Modifier::empty().test_tag("conference-camera"),
                move || {
                    vm.get().on_conference_camera(
                        audio.visit,
                        if enable {
                            ConferenceCameraAction::Share
                        } else {
                            ConferenceCameraAction::Stop
                        },
                    )
                },
            );
            if camera == ConferenceCamera::On {
                crate::call_view::LocalCameraPreviewCard(Modifier::empty(), palette);
            }
        }
    }
    if is_conference {
        cranpose::prelude::key((call_ref, state.conference_draft_visit), || {
            conference::ConferencePanel(conference, busy, vm, palette);
        });
    } else {
        FlowRow(
            Modifier::empty().fill_max_width(),
            FlowSpec::new()
                .main_axis_spacing(6.0)
                .cross_axis_spacing(6.0),
            move || {
                if let Some(destination) = story {
                    if joined {
                        PillButtonEnabled(
                            "Leave live story".to_owned(),
                            palette.danger_red,
                            palette.text_on_accent,
                            !busy,
                            Modifier::empty().test_tag("group-call-leave"),
                            move || vm.get().on_leave(),
                        );
                    } else {
                        PillButtonEnabled(
                            "Join as listener".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            !busy,
                            Modifier::empty().test_tag("story-join-listener"),
                            move || vm.get().on_join_story(destination),
                        );
                    }
                } else if !joined {
                    PillButtonEnabled(
                        "Join voice muted".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty().test_tag("group-call-join-speaker"),
                        move || vm.get().on_join(GroupCallJoinMode::Speaker, None),
                    );
                    PillButtonEnabled(
                        "Watch as Viewer".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        !busy,
                        Modifier::empty().test_tag("group-call-join-viewer"),
                        move || vm.get().on_join(GroupCallJoinMode::ListenerViewer, None),
                    );
                } else {
                    if let Some(me) = self_peer {
                        PillButtonEnabled(
                            if hand_raised {
                                "Lower Hand"
                            } else {
                                "Raise Hand"
                            }
                            .to_owned(),
                            if hand_raised {
                                palette.warning_amber
                            } else {
                                palette.surface_elevated
                            },
                            if hand_raised {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            !busy,
                            Modifier::empty().test_tag("group-call-raise-hand"),
                            move || {
                                vm.get().on_edit_participant(
                                    me,
                                    if hand_raised {
                                        GroupCallParticipantAction::LowerHand
                                    } else {
                                        GroupCallParticipantAction::RaiseHand
                                    },
                                );
                            },
                        );
                    }
                    PillButtonEnabled(
                        "Leave".to_owned(),
                        palette.danger_red,
                        palette.text_on_accent,
                        !busy,
                        Modifier::empty().test_tag("group-call-leave"),
                        move || vm.get().on_leave(),
                    );
                }
            },
        );
    }

    // Host moderation, recording, and invite link controls.
    if room.can_manage {
        let started = room.record_start_date;
        let allow_recording = !is_conference && (started.is_some() || room.schedule_date.is_none());
        let join_muted = room.join_muted;
        Column(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface)
                .rounded_corners(12.0)
                .padding(10.0)
                .test_tag("group-call-host-controls"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                Text(
                    if is_conference {
                        "Conference Link Management"
                    } else {
                        "Host Moderation & Recording"
                    },
                    Modifier::empty(),
                    text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                );
                if allow_recording {
                    cranpose::prelude::key((call_ref, started), || {
                        recording::Controls(call_ref, started, busy, vm, palette);
                    });
                }
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        if !is_conference {
                            PillButtonEnabled(
                                if join_muted {
                                    "Joiners: Muted"
                                } else {
                                    "Joiners: Free"
                                }
                                .to_owned(),
                                palette.surface_elevated,
                                palette.accent_text,
                                !busy,
                                Modifier::empty().test_tag("group-call-join-muted-toggle"),
                                move || {
                                    vm.get().on_update_settings(
                                        GroupCallSettingsAction::SetJoinMuted(if join_muted {
                                            JoinMutedPolicy::SpeakFreely
                                        } else {
                                            JoinMutedPolicy::JoinMuted
                                        }),
                                    );
                                },
                            );
                        }
                        PillButtonEnabled(
                            "Invite Link".to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            !busy,
                            Modifier::empty().test_tag("group-call-export-invite"),
                            move || vm.get().on_export_invite(GroupCallInviteScope::Speakers),
                        );
                        PillButtonEnabled(
                            if is_conference {
                                "End Conference"
                            } else {
                                "End Room"
                            }
                            .to_owned(),
                            palette.danger_red,
                            palette.text_on_accent,
                            !busy,
                            Modifier::empty().test_tag("group-call-discard"),
                            move || vm.get().on_discard(),
                        );
                    },
                );
            },
        );
    }

    if let Some(link) = room.invite_link.clone() {
        let copied = rememberMutableStateOf(|| false);
        let is_copied = copied.get();
        let copy_link = link.clone();
        Row(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface_elevated)
                .rounded_corners(10.0)
                .padding(8.0)
                .test_tag("group-call-invite-link"),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                TextWithOptions(
                    link.clone(),
                    Modifier::empty().weight(1.0),
                    text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                    single_line_options(),
                );
                let link_for_copy = copy_link.clone();
                PillButton(
                    if is_copied { "Copied" } else { "Copy Link" }.to_owned(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty().test_tag("group-call-copy-invite"),
                    move || {
                        cranpose::clipboard_session::clipboard_write_text(&link_for_copy);
                        copied.set(true);
                    },
                );
            },
        );
    }

    // Live broadcast stream channels & replay controls (C02).
    if room.has_broadcast_timeline() {
        let edge = room.live_edge_ms();
        let replay = room.replay_position(room.replay_timestamp_ms);
        let title = match (edge, replay) {
            (Some(end), Some(at)) => {
                let seconds = std::time::Duration::from_millis((end - at).unsigned_abs()).as_secs();
                let delay =
                    crate::widgets::format_duration(u32::try_from(seconds).unwrap_or(u32::MAX));
                format!("{delay} behind live")
            }
            (Some(_), None) => "Live edge".into(),
            (None, _) if stream_channels_loading => "Loading broadcast…".into(),
            _ => "No broadcast available".into(),
        };
        Column(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface)
                .rounded_corners(12.0)
                .padding(10.0)
                .test_tag("group-call-stream-channels"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                let title = title.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            title.clone(),
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("group-call-replay-label"),
                            text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        );
                        PillButtonEnabled(
                            if stream_channels_loading {
                                "Loading…"
                            } else {
                                "Refresh"
                            }
                            .to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            !stream_channels_loading && !watching,
                            Modifier::empty().test_tag("group-call-load-channels"),
                            move || vm.get().on_load_stream_channels(),
                        );
                    },
                );
                if let Some(end) = edge
                    && !stream_channels_loading
                {
                    let current = replay.unwrap_or(end);
                    let step = std::time::Duration::from_secs(30);
                    let millis = i64::try_from(step.as_millis()).unwrap_or(i64::MAX);
                    let back = current.saturating_sub(millis).max(0);
                    let forward = current.saturating_add(millis);
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(6.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            PillButtonEnabled(
                                format!("Back {}s", step.as_secs()),
                                palette.surface_elevated,
                                palette.accent_text,
                                back < current,
                                Modifier::empty().test_tag("group-call-replay-back"),
                                move || vm.get().on_seek_replay(Some(back)),
                            );
                            if replay.is_some() || watching {
                                if replay.is_some() && forward < end {
                                    PillButton(
                                        format!("Forward {}s", step.as_secs()),
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("group-call-replay-forward"),
                                        move || vm.get().on_seek_replay(Some(forward)),
                                    );
                                }
                                PillButton(
                                    "Go live".into(),
                                    palette.accent,
                                    palette.text_on_accent,
                                    Modifier::empty().test_tag("group-call-replay-live"),
                                    move || vm.get().on_seek_replay(None),
                                );
                            }
                        },
                    );
                }
            },
        );
    }

    // Participants list.
    let can_manage = room.can_manage;
    let participants = room.participants.clone();
    let has_more = !room.participants_next_offset.is_empty();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag("group-call-participants"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                format!("Participants ({})", participants.len()),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            for participant in participants.iter().cloned() {
                ParticipantRow(participant, can_manage && !is_conference, busy, vm, palette);
            }
            if has_more {
                PillButtonEnabled(
                    if participants_loading {
                        "Loading more…"
                    } else {
                        "Load More Participants"
                    }
                    .to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    !participants_loading,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("group-call-participants-more"),
                    move || vm.get().on_load_more_participants(),
                );
            }
        },
    );

    // Live stream comments overlay (L884) and external RTMP broadcaster card (L885).
    if !is_conference && (story.is_none() || joined) {
        let receipt = state
            .comment_sent
            .filter(|(call, _)| *call == call_ref)
            .map(|(_, id)| id);
        cranpose::prelude::key(call_ref, || {
            crate::group_call_stream_ui::LiveStreamCommentsCard(
                room.clone(),
                receipt,
                state.comment_policy,
                busy,
                vm,
                palette,
            );
        });
        crate::group_call_stream_ui::ExternalRtmpBroadcastCard(room, busy, vm, palette);
    }
}

#[composable]
fn ParticipantRow(
    participant: GroupCallParticipantView,
    can_manage: bool,
    busy: bool,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let peer = participant.peer;
    let key = peer.stable_key();
    let mut badges = Vec::new();
    if participant.is_screen_sharing {
        badges.push("Sharing screen");
    } else if participant.has_video {
        badges.push("Video");
    }
    if participant.raise_hand_rating.is_some() {
        badges.push("Hand raised");
    } else if !participant.muted {
        badges.push("Speaking");
    } else {
        badges.push("Muted");
    }
    let subtitle = badges.join(" · ");
    let allow_speak = can_manage && !participant.is_self && participant.muted;
    let mute_peer = can_manage && !participant.is_self && !participant.muted;

    Row(
        Modifier::empty()
            .fill_max_width()
            .test_tag(format!("group-call-participant-{key}")),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let name = participant.display_name.clone();
            let sub = subtitle.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                move || {
                    TextWithOptions(
                        name.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
                        single_line_options(),
                    );
                    Text(
                        sub.clone(),
                        Modifier::empty(),
                        text_style(11.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            if allow_speak {
                PillButtonEnabled(
                    "Allow Speak".to_owned(),
                    palette.accent,
                    palette.text_on_accent,
                    !busy,
                    Modifier::empty().test_tag(format!("group-call-allow-speak-{key}")),
                    move || {
                        vm.get()
                            .on_edit_participant(peer, GroupCallParticipantAction::AllowSelfUnmute);
                    },
                );
            } else if mute_peer {
                PillButtonEnabled(
                    "Mute".to_owned(),
                    palette.surface_elevated,
                    palette.danger_red,
                    !busy,
                    Modifier::empty().test_tag(format!("group-call-mute-peer-{key}")),
                    move || {
                        vm.get()
                            .on_edit_participant(peer, GroupCallParticipantAction::Mute);
                    },
                );
            }
        },
    );
}
