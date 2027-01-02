// In-chat circular round video note recorder backed by Cranpose's cross-platform
// camera service (`rememberCameraFrames`, `rememberCameraLenses`, `start_camera`)
// and pure-Rust H.264 and Opus muxing.

mod trim;

use std::{cell::RefCell, time::Duration};

use coroflow::{Dispatchers, with_context};
use crangram_client::{
    ROUND_VIDEO_EDGE_PX,
    camera_capture::{RoundVideoCapture, encode_round_video_selection},
    model::ChatId,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, CollectEvents, Column, ColumnSpec,
        DisposableEffect, DisposableEffectResult, ImageBitmap, LaunchedEffect, LinearArrangement,
        Modifier, Point, Rect, Row, RowSpec, Stroke, Text, VerticalAlignment, composable, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, rememberHandle};
use cranpose_services::{
    AudioFocus, LensFacing, MicrophonePermission, camera, camera_state, monotonic_nanos,
    rememberCameraFrames, rememberCameraLenses, rememberCameraState, rememberMicrophonePermission,
    start_camera, stop_camera,
};

use crate::{
    call_view::{PreviewMirror, crop_src_rect, downscale_camera_frame},
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    microphone_control::{OnAudioFocusChange, OnMicrophoneRevoked, rememberMicrophoneControl},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButtonEnabled, format_duration},
};

const MAX_ROUND_SECS: u32 = RoundVideoCapture::LIMIT.as_secs() as u32;

fn select_default_front_lens() {
    let Some(cam) = camera() else {
        return;
    };
    if cam.lens().is_none()
        && let Some(front) = cam
            .lenses()
            .into_iter()
            .find(|lens| lens.facing == LensFacing::Front)
    {
        let _ = cam.use_lens(&front.id);
    }
}

fn cycle_camera_lens() -> Option<String> {
    let cam = camera()?;
    let lenses = cam.lenses();
    if lenses.len() < 2 {
        return None;
    }
    let current = cam.lens();
    let idx = current
        .as_deref()
        .and_then(|id| lenses.iter().position(|lens| lens.id == id))
        .unwrap_or(0);
    let next = &lenses[(idx + 1) % lenses.len()];
    cam.use_lens(&next.id).then(|| next.id.clone())
}

#[composable]
pub(crate) fn RoundVideoRecorderBar(
    chat_id: ChatId,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    on_close: Callback,
) {
    let cam_state = rememberCameraState().get();
    let lenses_state = rememberCameraLenses().get();
    let paused = rememberMutableStateOf(|| false);
    let selection = rememberMutableStateOf(|| None::<trim::Cut>);
    let started_segment = rememberMutableStateOf(|| false);
    let pending = rememberMutableStateOf(|| None);
    let request = pending.get();
    let is_encoding = request.is_some();
    let cancelled = rememberMutableStateOf(|| false);
    let error_msg = rememberMutableStateOf(|| None::<String>);
    let has_frames = rememberMutableStateOf(|| false);
    let elapsed_secs = rememberMutableStateOf(|| 0u32);
    let visits = vm.get().foreground_visits();
    let (generation, foreground) = visits
        .as_ref()
        .map_or((0, true), |flow| flow.collectAsState().get());
    let opened = remember(|| generation).with(|v| *v);
    let current_visit = rememberMutableStateOf(|| opened);
    let captured = rememberHandle(|| RefCell::new(RoundVideoCapture::default()));
    let preview = rememberMutableStateOf(|| None::<(u64, ImageBitmap)>);

    let active_facing = lenses_state
        .active
        .as_deref()
        .and_then(|id| lenses_state.lenses.iter().find(|l| l.id == id))
        .map_or(LensFacing::Front, |l| l.facing);
    let mirror = if active_facing == LensFacing::Front {
        PreviewMirror::Mirror
    } else {
        PreviewMirror::Normal
    };

    OnAudioFocusChange(move |focus| {
        if matches!(focus, AudioFocus::LostTransient | AudioFocus::Lost) {
            paused.set(true);
            captured.get().borrow_mut().stop_microphone();
        }
    });
    let private_note = vm
        .get()
        .ephemeral_viewer()
        .collectAsState()
        .get()
        .as_ref()
        .is_some_and(crangram_client::EphemeralMediaViewer::owns_playback);
    LaunchedEffect(private_note, async move |_| {
        if private_note {
            paused.set(true);
        }
    });
    let interrupted = generation != current_visit.get() || !foreground || private_note;
    let capturing = !interrupted && !paused.get() && !is_encoding && !cancelled.get();
    let owns_camera = rememberMutableStateOf(|| false);
    DisposableEffect(capturing, move |_| {
        started_segment.set(false);
        let started_here = capturing && !camera_state().is_active() && {
            select_default_front_lens();
            start_camera().is_ok()
        };
        owns_camera.set(started_here);
        DisposableEffectResult::new(move || {
            owns_camera.set(false);
            if started_here {
                stop_camera();
            }
        })
    });

    let permission = rememberMicrophonePermission().get();
    let mic_enabled = rememberMutableStateOf(|| permission == MicrophonePermission::Granted);
    let mic_live = rememberMutableStateOf(|| false);
    let mic = rememberMicrophoneControl((chat_id, generation, capturing), move || {
        if capturing && !cancelled.get_non_reactive() && !paused.get_non_reactive() {
            mic_enabled.set(true);
            error_msg.set(None);
        }
    });
    OnMicrophoneRevoked(move || {
        mic_enabled.set(false);
        captured.get().borrow_mut().stop_microphone();
    });
    // Open audio only after the first image. A busy camera must never start
    // the microphone. Disposing this effect also covers navigation and lock.
    let recording_sound = capturing
        && owns_camera.get()
        && started_segment.get()
        && cam_state.is_running()
        && mic_enabled.get()
        && permission == MicrophonePermission::Granted;
    DisposableEffect(recording_sound, move |_| {
        let recording = captured.get();
        if recording_sound {
            let result = recording.borrow_mut().start_microphone();
            match result {
                Ok(()) => mic_live.set(true),
                Err(err) => {
                    mic_enabled.set(false);
                    error_msg.set(Some(format!("Microphone off. {err}")));
                }
            }
        }
        DisposableEffectResult::new(move || {
            recording.borrow_mut().stop_microphone();
            mic_live.set(false);
        })
    });
    CollectEvents(
        rememberCameraFrames(),
        (capturing, generation, active_facing),
        move |frame| {
            if !capturing
                || !owns_camera.get_non_reactive()
                || pending.get_non_reactive().is_some()
                || cancelled.get_non_reactive()
                || paused.get_non_reactive()
                || visits
                    .as_ref()
                    .is_some_and(|v| v.value() != (generation, true))
            {
                return;
            }
            if preview.get_non_reactive().map(|(seq, _)| seq) != Some(frame.sequence)
                && let Some(bmp) = downscale_camera_frame(&frame, mirror)
            {
                preview.set(Some((frame.sequence, bmp)));
            }
            let recording = captured.get();
            let mut note = recording.borrow_mut();
            if let Err(err) = note.record(&frame, Duration::from_nanos(monotonic_nanos())) {
                error_msg.set(Some(err.to_string()));
                paused.set(true);
                return;
            }
            started_segment.set(note.has_frames());
            has_frames.set(note.has_frames());
            elapsed_secs.set(u32::try_from(note.elapsed().as_secs()).unwrap_or(MAX_ROUND_SECS));
            if note.elapsed() >= RoundVideoCapture::LIMIT {
                paused.set(true);
            }
        },
    );

    let send_visits = vm.get().foreground_visits();
    let close_after_send = on_close.clone();
    LaunchedEffect(is_encoding, move |_| async move {
        let Some((visit, destination, cut)) = request else {
            return;
        };
        let trim::Cut { first, end, .. } = cut;
        let (frames, sound) = {
            let recording = captured.get();
            let mut note = recording.borrow_mut();
            note.stop_microphone();
            (note.snapshot(), note.audio_snapshot())
        };
        let outcome = with_context(&Dispatchers::default_pool(), async move {
            encode_round_video_selection(&frames, ROUND_VIDEO_EDGE_PX, &sound, first..end)
        })
        .await;
        if cancelled.get_non_reactive() {
            return;
        }
        pending.set(None);
        if send_visits
            .as_ref()
            .is_some_and(|v| v.value() != (visit, true))
        {
            error_msg.set(Some(
                "Recording paused. Tap Send again to confirm.".to_owned(),
            ));
            return;
        }
        match outcome {
            Ok(Ok(video)) => {
                if vm
                    .get()
                    .on_send_recorded_round_video(chat_id, destination, video)
                {
                    close_after_send.call();
                } else {
                    error_msg.set(Some(
                        "The destination or reply changed. Check it before sending again."
                            .to_owned(),
                    ));
                }
            }
            Ok(Err(err)) => error_msg.set(Some(err.to_string())),
            Err(_) => error_msg.set(Some("Round video encoding cancelled.".to_owned())),
        }
    });

    let sound_on = mic_live.get() && recording_sound;
    let sound_status = if is_encoding {
        "Saving note"
    } else if paused.get() || interrupted {
        "Mic paused"
    } else if sound_on {
        "Mic on"
    } else {
        "Mic off"
    };
    let has_multiple_lenses = lenses_state.lenses.len() >= 2;
    let lens_label = match active_facing {
        LensFacing::Front => "Front",
        LensFacing::Back => "Back",
        LensFacing::External => "External",
    };
    let cut = selection.get();
    let preview_bmp = if let Some(cut) = cut {
        trim::TrimPreview(captured, cut)
    } else {
        preview.get().map(|(_, bmp)| bmp)
    };
    let trimmed = cut.and_then(|cut| cut.duration(&captured.get().borrow()));
    let progress = (elapsed_secs.get() as f32 / MAX_ROUND_SECS as f32).clamp(0.0, 1.0);
    let is_paused = paused.get() || interrupted;
    let can_flip = has_multiple_lenses && capturing && owns_camera.get();
    let cam_unavailable = capturing && (!owns_camera.get() || !cam_state.is_active());

    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(10.0, 8.0)
            .test_tag("round-video-recorder"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let bmp_row = preview_bmp.clone();
            let close_row = on_close.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    CircularCameraPreview(
                        bmp_row.clone(),
                        progress,
                        if is_paused {
                            RecorderStatus::Paused
                        } else {
                            RecorderStatus::Live
                        },
                        palette,
                    );
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                        move || {
                            Text(
                                if is_encoding {
                                    "Encoding video note…".to_owned()
                                } else if let Some(duration) = trimmed {
                                    format!("Selected · {:.1}s", duration.as_secs_f32())
                                } else if is_paused {
                                    format!("Paused · {}", format_duration(elapsed_secs.get()))
                                } else {
                                    format!(
                                        "Recording round video · {}",
                                        format_duration(elapsed_secs.get())
                                    )
                                },
                                Modifier::empty().test_tag("round-video-duration"),
                                text_style(13.0, FontWeight::BOLD, palette.text_primary),
                            );
                            Text(
                                format!("{lens_label} camera · {sound_status}"),
                                Modifier::empty().test_tag("round-video-lens-status"),
                                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                            );
                            if cam_unavailable {
                                Text(
                                    "Camera unavailable — you can still attach a clip from the paperclip menu.",
                                    Modifier::empty().test_tag("round-video-camera-error"),
                                    text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(err) = error_msg.get() {
                                Text(
                                    err,
                                    Modifier::empty().test_tag("round-video-error"),
                                    text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                        },
                    );
                    if capturing && !cam_unavailable {
                        let (icon, label) = if sound_on {
                            (IconKind::Mic, "Mute video note")
                        } else if permission == MicrophonePermission::Granted {
                            (IconKind::MicOff, "Unmute video note")
                        } else {
                            (mic.icon(), mic.label("Enable video note microphone"))
                        };
                        VectorIconButtonWithModifier(
                            icon,
                            IconButtonSpec::round(palette.surface, palette.text_primary, 36.0),
                            Modifier::empty()
                                .test_tag("round-video-microphone")
                                .content_description(label),
                            move || {
                                if sound_on {
                                    captured.get().borrow_mut().stop_microphone();
                                    mic_enabled.set(false);
                                } else {
                                    mic.press();
                                }
                            },
                        );
                    }
                    let close_btn = close_row.clone();
                    VectorIconButtonWithModifier(
                        IconKind::Close,
                        IconButtonSpec::round(palette.danger_soft, palette.danger_red, 36.0),
                        Modifier::empty().test_tag("round-video-cancel-btn"),
                        move || {
                            cancelled.set(true);
                            close_btn.call();
                        },
                    );
                },
            );

            if is_paused && foreground && !private_note && !is_encoding {
                trim::TrimControls(captured, selection, palette);
            }
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if !is_paused && has_multiple_lenses {
                        PillButtonEnabled(
                            format!("Flip ({lens_label})"),
                            palette.surface,
                            palette.text_primary,
                            can_flip,
                            Modifier::empty().test_tag("round-video-flip-camera-btn"),
                            move || {
                                let _ = cycle_camera_lens();
                            },
                        );
                    }
                    if cut.is_some() {
                        PillButtonEnabled(
                            "Reset trim".to_owned(),
                            palette.surface,
                            palette.text_primary,
                            !is_encoding,
                            Modifier::empty().test_tag("round-trim-reset"),
                            move || selection.set(None),
                        );
                    } else {
                        PillButtonEnabled(
                            if is_paused { "Resume" } else { "Pause" }.to_owned(),
                            palette.surface,
                            palette.text_primary,
                            !is_encoding
                                && foreground
                                && !private_note
                                && elapsed_secs.get() < MAX_ROUND_SECS,
                            Modifier::empty().test_tag("round-video-pause-btn"),
                            move || {
                                if is_paused {
                                    current_visit.set(generation);
                                    captured.get().borrow_mut().resume();
                                    error_msg.set(None);
                                }
                                paused.set(!is_paused);
                            },
                        );
                    }
                    PillButtonEnabled(
                        if is_encoding {
                            "Encoding…"
                        } else {
                            "Send Video Note"
                        }
                        .to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !is_encoding && foreground && !private_note && has_frames.get(),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("round-video-send-btn"),
                        move || {
                            error_msg.set(None);
                            if pending.get_non_reactive().is_some() || cancelled.get_non_reactive()
                            {
                                return;
                            }
                            if let Some(destination) = vm.get().round_video_destination(chat_id) {
                                let selected = selection.get_non_reactive().unwrap_or_else(|| {
                                    trim::Cut::full(captured.get().borrow().frame_count())
                                });
                                paused.set(true);
                                pending.set(Some((generation, destination, selected)));
                            }
                        },
                    );
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecorderStatus {
    Live,
    Paused,
}

#[composable]
fn CircularCameraPreview(
    bitmap: Option<ImageBitmap>,
    progress: f32,
    status: RecorderStatus,
    palette: CrangramPalette,
) {
    let ring_color = match status {
        RecorderStatus::Paused => palette.warning_amber,
        RecorderStatus::Live => palette.danger_red,
    };
    Box(
        Modifier::empty()
            .size_points(76.0, 76.0)
            .rounded_corners(38.0)
            .clip_to_bounds()
            .background(palette.surface)
            .test_tag("round-video-preview"),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let bmp = bitmap.clone();
            Canvas(Modifier::empty().fill_max_size(), move |scope| {
                let sz = scope.size();
                if let Some(ref img) = bmp {
                    let src =
                        crop_src_rect(img.width() as f32, img.height() as f32, sz.width, sz.height);
                    let dst = Rect::from_origin_size(Point::ZERO, sz);
                    scope.draw_image_src(img.clone(), src, dst, 1.0, None);
                }
                let center = Point::new(sz.width * 0.5, sz.height * 0.5);
                let radius = (sz.width.min(sz.height) * 0.5 - 2.0).max(4.0);
                scope.draw_circle_stroked(
                    Brush::solid(ring_color),
                    center,
                    radius,
                    Stroke::new(3.0),
                );
                if progress > 0.01 {
                    let dot_x = center.x + radius * (progress * std::f32::consts::TAU).sin();
                    let dot_y = center.y - radius * (progress * std::f32::consts::TAU).cos();
                    scope.draw_circle(Brush::solid(palette.accent), Point::new(dot_x, dot_y), 3.5);
                }
            });
        },
    );
}
