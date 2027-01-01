// In-chat circular round video note recorder backed by Cranpose's cross-platform
// camera service (`rememberCameraFrames`, `rememberCameraLenses`, `start_camera`)
// and pure-Rust H.264 MP4 muxing (`encode_round_video_mp4`) (`README.md:642`).

use std::{cell::RefCell, rc::Rc};

use coroflow::{Dispatchers, with_context};
use crangram_client::{
    CapturedRgbaFrame, EncodedCameraVideo, MAX_CAPTURED_VIDEO_FRAMES, ROUND_VIDEO_EDGE_PX,
    encode_round_video_mp4, model::ChatId,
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
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{
    CameraFrame, CameraState, LensFacing, camera, camera_state, rememberCameraFrames,
    rememberCameraLenses, rememberCameraState, start_camera, stop_camera, unix_time_ms,
};

use crate::{
    call_view::{PreviewMirror, crop_src_rect, downscale_camera_frame},
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButtonEnabled, format_duration},
};

const MAX_ROUND_SECS: u32 = 60;
const MIN_CAPTURE_STEP_MS: u64 = 100;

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

fn capture_frame(frame: &CameraFrame, elapsed_ms: u64) -> Option<CapturedRgbaFrame> {
    let upright = frame.upright_rgba8();
    CapturedRgbaFrame::new(upright.width, upright.height, upright.rgba, elapsed_ms).ok()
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
    let encoding = rememberMutableStateOf(|| false);
    let encode_trigger = rememberMutableStateOf(|| 0u64);
    let error_msg = rememberMutableStateOf(|| None::<String>);
    let frame_count = rememberMutableStateOf(|| 0usize);
    let elapsed_secs = rememberMutableStateOf(|| 0u32);
    let visits = vm.get().foreground_visits();
    let (generation, foreground) = visits
        .as_ref()
        .map_or((0, true), |flow| flow.collectAsState().get());
    let opened = remember(|| generation).with(|v| *v);
    let current_visit = rememberMutableStateOf(|| opened);
    let last_capture_ms = rememberMutableStateOf(|| 0u64);
    let captured =
        remember(|| Rc::new(RefCell::new(Vec::<CapturedRgbaFrame>::new()))).with(Rc::clone);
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

    let interrupted = generation != current_visit.get() || !foreground;
    let capturing = !interrupted && !paused.get() && !encoding.get();
    let owns_camera = rememberMutableStateOf(|| false);
    DisposableEffect(capturing, move |_| {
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

    let captured_on_frame = Rc::clone(&captured);
    CollectEvents(
        rememberCameraFrames(),
        (capturing, generation),
        move |frame| {
            if !capturing
                || !owns_camera.get_non_reactive()
                || encoding.get_non_reactive()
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
            let now_ms = unix_time_ms();
            let mut buf = captured_on_frame.borrow_mut();
            if buf.len() >= MAX_CAPTURED_VIDEO_FRAMES {
                return;
            }
            if buf.is_empty()
                || now_ms.saturating_sub(last_capture_ms.get_non_reactive()) >= MIN_CAPTURE_STEP_MS
            {
                let elapsed = buf.last().map_or(0, |last| {
                    last.timestamp_ms
                        .saturating_add(now_ms.saturating_sub(last_capture_ms.get_non_reactive()))
                });
                let seconds = u32::try_from(elapsed / 1000).unwrap_or(u32::MAX);
                if seconds >= MAX_ROUND_SECS {
                    elapsed_secs.set(MAX_ROUND_SECS);
                    paused.set(true);
                    return;
                }
                if let Some(rgba_frame) = capture_frame(&frame, elapsed) {
                    elapsed_secs.set(seconds);
                    buf.push(rgba_frame);
                    last_capture_ms.set(now_ms);
                    frame_count.set(buf.len());
                    if buf.len() >= MAX_CAPTURED_VIDEO_FRAMES {
                        paused.set(true);
                    }
                }
            }
        },
    );

    let seq = encode_trigger.get();
    let captured_for_encode = Rc::clone(&captured);
    let close_after_send = on_close.clone();
    LaunchedEffect(seq, move |_| async move {
        if seq == 0 {
            return;
        }
        let frames = {
            let mut buf = captured_for_encode.borrow_mut();
            frame_count.set(0);
            elapsed_secs.set(0);
            std::mem::take(&mut *buf)
        };
        if frames.is_empty() {
            encoding.set(false);
            error_msg.set(Some(
                "No camera frames captured yet. Wait for the live preview or check camera permissions."
                    .to_owned(),
            ));
            return;
        }
        let outcome = with_context(&Dispatchers::default_pool(), async move {
            encode_round_video_mp4(&frames, ROUND_VIDEO_EDGE_PX)
        })
        .await;
        encoding.set(false);
        match outcome {
            Ok(Ok(video)) => {
                dispatch_recorded_round_video(vm, chat_id, video);
                close_after_send.call();
            }
            Ok(Err(err)) => error_msg.set(Some(err.to_string())),
            Err(_) => error_msg.set(Some("Round video encoding cancelled.".to_owned())),
        }
    });

    let has_multiple_lenses = lenses_state.lenses.len() >= 2;
    let lens_label = match active_facing {
        LensFacing::Front => "Front",
        LensFacing::Back => "Back",
        LensFacing::External => "External",
    };
    let preview_bmp = preview.get().map(|(_, bmp)| bmp);
    let progress = (elapsed_secs.get() as f32 / MAX_ROUND_SECS as f32).clamp(0.0, 1.0);
    let is_paused = paused.get() || interrupted;
    let is_encoding = encoding.get();
    let frames_now = frame_count.get();
    let cam_unavailable = matches!(cam_state, CameraState::Failed(_));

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
                                format!("{lens_label} camera · {frames_now} frame(s) captured"),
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
                    let close_btn = close_row.clone();
                    VectorIconButtonWithModifier(
                        IconKind::Close,
                        IconButtonSpec::round(palette.danger_soft, palette.danger_red, 36.0),
                        Modifier::empty().test_tag("round-video-cancel-btn"),
                        move || {
                            stop_camera();
                            close_btn.call();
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
                    PillButtonEnabled(
                        format!("Flip ({lens_label})"),
                        palette.surface,
                        palette.text_primary,
                        has_multiple_lenses && capturing,
                        Modifier::empty().test_tag("round-video-flip-camera-btn"),
                        move || {
                            let _ = cycle_camera_lens();
                        },
                    );
                    PillButtonEnabled(
                        if is_paused { "Resume" } else { "Pause" }.to_owned(),
                        palette.surface,
                        palette.text_primary,
                        !is_encoding
                            && foreground
                            && frames_now < MAX_CAPTURED_VIDEO_FRAMES
                            && elapsed_secs.get() < MAX_ROUND_SECS,
                        Modifier::empty().test_tag("round-video-pause-btn"),
                        move || {
                            if is_paused {
                                current_visit.set(generation);
                                last_capture_ms.set(unix_time_ms());
                            }
                            paused.set(!is_paused);
                        },
                    );
                    PillButtonEnabled(
                        if is_encoding {
                            "Encoding…"
                        } else {
                            "Send Video Note"
                        }
                        .to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !is_encoding && foreground && frames_now > 0,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("round-video-send-btn"),
                        move || {
                            error_msg.set(None);
                            encoding.set(true);
                            encode_trigger.set(encode_trigger.get_non_reactive().wrapping_add(1));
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

fn dispatch_recorded_round_video(
    vm: Handle<ChatViewModel>,
    chat_id: ChatId,
    video: EncodedCameraVideo,
) {
    vm.get().on_send_recorded_round_video(chat_id, video);
}
