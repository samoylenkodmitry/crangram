// Live single-camera and dual-camera (front + back PiP) capture panel for
// `StoryComposerDialog` (`README.md:928`).

use std::{cell::RefCell, rc::Rc, sync::Arc};

use coroflow::{Dispatchers, with_context};
use crangram_client::{
    CapturedRgbaFrame, DualCameraPipCorner, MAX_CAPTURED_VIDEO_FRAMES, composite_dual_camera_png,
    composite_dual_camera_rgba, encode_story_video_mp4,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, CollectEvents, Color, Column, ColumnSpec,
        DisposableEffect, DisposableEffectResult, ImageBitmap, LaunchedEffect, LinearArrangement,
        Modifier, MutableState, Point, Rect, Row, RowSpec, Size, Text, VerticalAlignment,
        composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_services::{
    CameraFrame, CameraState, LensFacing, camera, camera_state, latest_camera_frame,
    rememberCameraFrames, rememberCameraLenses, rememberCameraState, start_camera, stop_camera,
    unix_time_ms,
};

use crate::{
    call_view::{PreviewMirror, crop_src_rect, downscale_camera_frame},
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};

const STORY_VIDEO_W: u32 = 192;
const STORY_VIDEO_H: u32 = 256;
const STORY_CAPTURE_STEP_MS: u64 = 120;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StoryCaptureMode {
    #[default]
    FileCard,
    LiveCamera,
    DualCamera,
}

#[derive(Clone)]
pub(crate) struct StagedStoryMedia {
    pub(crate) bytes: Arc<[u8]>,
    pub(crate) file_name: String,
    pub(crate) mime_type: String,
    pub(crate) summary: String,
}

impl PartialEq for StagedStoryMedia {
    fn eq(&self, other: &Self) -> bool {
        self.file_name == other.file_name
            && self.mime_type == other.mime_type
            && self.summary == other.summary
            && self.bytes.len() == other.bytes.len()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PendingCameraEncode {
    Photo,
    Video,
}

fn cycle_story_lens() {
    let Some(cam) = camera() else {
        return;
    };
    let lenses = cam.lenses();
    if lenses.len() < 2 {
        return;
    }
    let current = cam.lens();
    let idx = current
        .as_deref()
        .and_then(|id| lenses.iter().position(|lens| lens.id == id))
        .unwrap_or(0);
    let next = &lenses[(idx + 1) % lenses.len()];
    let _ = cam.use_lens(&next.id);
}

fn frame_to_captured(frame: &CameraFrame, timestamp_ms: u64) -> Option<CapturedRgbaFrame> {
    let upright = frame.upright_rgba8();
    CapturedRgbaFrame::new(upright.width, upright.height, upright.rgba, timestamp_ms).ok()
}

#[composable]
pub(crate) fn StoryCaptureModeStrip(
    mode: MutableState<StoryCaptureMode>,
    staged: MutableState<Option<StagedStoryMedia>>,
    palette: CrangramPalette,
) {
    let current = mode.get();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for (item_mode, label, tag) in [
                        (
                            StoryCaptureMode::FileCard,
                            "Card / File",
                            "story-mode-file-btn",
                        ),
                        (
                            StoryCaptureMode::LiveCamera,
                            "Live Camera",
                            "story-mode-camera-btn",
                        ),
                        (
                            StoryCaptureMode::DualCamera,
                            "Dual Camera",
                            "story-mode-dual-camera-btn",
                        ),
                    ] {
                        let active = current == item_mode;
                        PillButton(
                            label.to_owned(),
                            if active {
                                palette.accent
                            } else {
                                palette.surface
                            },
                            if active {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().weight(1.0).test_tag(tag),
                            move || mode.set(item_mode),
                        );
                    }
                },
            );

            if current != StoryCaptureMode::FileCard {
                StoryLiveCameraPanel(current, staged, palette);
            }

            if let Some(media) = staged.get() {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.accent_soft)
                        .rounded_corners(10.0)
                        .padding_symmetric(10.0, 6.0)
                        .test_tag("story-staged-media-badge"),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            media.summary.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                        );
                        PillButton(
                            "Clear".to_owned(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().test_tag("story-staged-media-clear"),
                            move || staged.set(None),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn StoryLiveCameraPanel(
    mode: StoryCaptureMode,
    staged: MutableState<Option<StagedStoryMedia>>,
    palette: CrangramPalette,
) {
    let is_dual = mode == StoryCaptureMode::DualCamera;
    let cam_state = rememberCameraState().get();
    let lenses_state = rememberCameraLenses().get();
    let pip_corner = rememberMutableStateOf(|| DualCameraPipCorner::TopRight);
    let swapped = rememberMutableStateOf(|| false);
    let recording = rememberMutableStateOf(|| false);
    let record_started_ms = rememberMutableStateOf(|| 0u64);
    let last_recorded_ms = rememberMutableStateOf(|| 0u64);
    let recorded_count = rememberMutableStateOf(|| 0usize);
    let secondary_captured = rememberMutableStateOf(|| false);
    let busy_encoding = rememberMutableStateOf(|| false);
    let encode_job = rememberMutableStateOf(|| Option::<(u64, PendingCameraEncode)>::None);
    let capture_error = rememberMutableStateOf(|| None::<String>);

    let latest_raw = remember(|| Rc::new(RefCell::new(None::<CapturedRgbaFrame>))).with(Rc::clone);
    let secondary_raw =
        remember(|| Rc::new(RefCell::new(None::<CapturedRgbaFrame>))).with(Rc::clone);
    let recorded_frames =
        remember(|| Rc::new(RefCell::new(Vec::<CapturedRgbaFrame>::new()))).with(Rc::clone);
    let preview_primary = rememberMutableStateOf(|| {
        latest_camera_frame().and_then(|f| {
            downscale_camera_frame(&f, PreviewMirror::Normal).map(|bmp| (f.sequence, bmp))
        })
    });
    let preview_secondary = rememberMutableStateOf(|| None::<(u64, ImageBitmap)>);

    DisposableEffect((), move |_| {
        let started_here = !camera_state().is_active() && start_camera().is_ok();
        DisposableEffectResult::new(move || {
            if started_here {
                stop_camera();
            }
        })
    });

    let latest_on_frame = Rc::clone(&latest_raw);
    let secondary_on_frame = Rc::clone(&secondary_raw);
    let recorded_on_frame = Rc::clone(&recorded_frames);
    CollectEvents(rememberCameraFrames(), (), move |frame| {
        let now_ms = unix_time_ms();
        if let Some(rgba) = frame_to_captured(&frame, now_ms) {
            *latest_on_frame.borrow_mut() = Some(rgba.clone());
            if recording.get_non_reactive() {
                let mut rec = recorded_on_frame.borrow_mut();
                if rec.len() < MAX_CAPTURED_VIDEO_FRAMES
                    && (rec.is_empty()
                        || now_ms.saturating_sub(last_recorded_ms.get_non_reactive())
                            >= STORY_CAPTURE_STEP_MS)
                {
                    let start = record_started_ms.get_non_reactive();
                    let pip_opt = is_dual
                        .then(|| secondary_on_frame.borrow().clone())
                        .flatten();
                    let mut out_frame = if swapped.get_non_reactive() {
                        match pip_opt {
                            Some(sec) => composite_dual_camera_rgba(
                                &sec,
                                Some(&rgba),
                                pip_corner.get_non_reactive(),
                            )
                            .unwrap_or(rgba),
                            None => rgba,
                        }
                    } else {
                        composite_dual_camera_rgba(
                            &rgba,
                            pip_opt.as_ref(),
                            pip_corner.get_non_reactive(),
                        )
                        .unwrap_or(rgba)
                    };
                    out_frame.timestamp_ms = now_ms.saturating_sub(start);
                    rec.push(out_frame);
                    last_recorded_ms.set(now_ms);
                    recorded_count.set(rec.len());
                }
            }
        }
        if preview_primary.get_non_reactive().map(|(seq, _)| seq) != Some(frame.sequence)
            && let Some(bmp) = downscale_camera_frame(&frame, PreviewMirror::Normal)
        {
            preview_primary.set(Some((frame.sequence, bmp)));
        }
    });

    let job_key = encode_job.get();
    let latest_for_enc = Rc::clone(&latest_raw);
    let secondary_for_enc = Rc::clone(&secondary_raw);
    let recorded_for_enc = Rc::clone(&recorded_frames);
    LaunchedEffect(job_key, move |_| async move {
        let Some((_, kind)) = job_key else {
            return;
        };
        match kind {
            PendingCameraEncode::Photo => {
                let primary_opt = latest_for_enc.borrow().clone().or_else(|| {
                    latest_camera_frame().and_then(|f| frame_to_captured(&f, unix_time_ms()))
                });
                let Some(primary_frame) = primary_opt else {
                    busy_encoding.set(false);
                    capture_error.set(Some(
                        "Waiting for camera frame before capturing.".to_owned(),
                    ));
                    return;
                };
                let secondary_opt = is_dual
                    .then(|| secondary_for_enc.borrow().clone())
                    .flatten();
                let corner = pip_corner.get_non_reactive();
                let is_swapped = swapped.get_non_reactive();
                let has_pip = secondary_opt.is_some();
                let outcome = with_context(&Dispatchers::default_pool(), async move {
                    if is_swapped {
                        match secondary_opt {
                            Some(sec) => {
                                composite_dual_camera_png(&sec, Some(&primary_frame), corner)
                            }
                            None => composite_dual_camera_png(&primary_frame, None, corner),
                        }
                    } else {
                        composite_dual_camera_png(&primary_frame, secondary_opt.as_ref(), corner)
                    }
                })
                .await;
                busy_encoding.set(false);
                match outcome {
                    Ok(Ok(png)) => {
                        capture_error.set(None);
                        let summary = if is_dual && has_pip {
                            format!("Dual-camera photo ready ({} KiB)", png.len().div_ceil(1024))
                        } else {
                            format!("Live camera photo ready ({} KiB)", png.len().div_ceil(1024))
                        };
                        staged.set(Some(StagedStoryMedia {
                            bytes: Arc::from(png),
                            file_name: if is_dual && has_pip {
                                "dual_camera_story.png".to_owned()
                            } else {
                                "camera_story.png".to_owned()
                            },
                            mime_type: "image/png".to_owned(),
                            summary,
                        }));
                    }
                    Ok(Err(err)) => capture_error.set(Some(err.to_string())),
                    Err(_) => capture_error.set(Some("Photo capture cancelled.".to_owned())),
                }
            }
            PendingCameraEncode::Video => {
                let mut frames = std::mem::take(&mut *recorded_for_enc.borrow_mut());
                if frames.is_empty()
                    && let Some(primary) = latest_for_enc.borrow().clone().or_else(|| {
                        latest_camera_frame().and_then(|f| frame_to_captured(&f, unix_time_ms()))
                    })
                {
                    frames.push(primary);
                }
                if frames.is_empty() {
                    busy_encoding.set(false);
                    capture_error.set(Some("No video frames recorded yet.".to_owned()));
                    return;
                }
                let frame_total = frames.len();
                let outcome = with_context(&Dispatchers::default_pool(), async move {
                    encode_story_video_mp4(&frames, STORY_VIDEO_W, STORY_VIDEO_H)
                })
                .await;
                busy_encoding.set(false);
                recorded_count.set(0);
                match outcome {
                    Ok(Ok(video)) => {
                        capture_error.set(None);
                        let summary = if is_dual {
                            format!(
                                "Dual-camera story video ready ({}s · {frame_total} frames)",
                                video.duration_secs
                            )
                        } else {
                            format!(
                                "Live story video ready ({}s · {frame_total} frames)",
                                video.duration_secs
                            )
                        };
                        staged.set(Some(StagedStoryMedia {
                            bytes: Arc::from(video.bytes),
                            file_name: if is_dual {
                                "dual_camera_story.mp4".to_owned()
                            } else {
                                "camera_story.mp4".to_owned()
                            },
                            mime_type: "video/mp4".to_owned(),
                            summary,
                        }));
                    }
                    Ok(Err(err)) => capture_error.set(Some(err.to_string())),
                    Err(_) => capture_error.set(Some("Story video encoding cancelled.".to_owned())),
                }
            }
        }
    });

    let active_facing = lenses_state
        .active
        .as_deref()
        .and_then(|id| lenses_state.lenses.iter().find(|l| l.id == id))
        .map_or(LensFacing::Back, |l| l.facing);
    let lens_name = match active_facing {
        LensFacing::Front => "Front",
        LensFacing::Back => "Back",
        LensFacing::External => "External",
    };
    let has_multiple_lenses = lenses_state.lenses.len() >= 2;
    let main_bmp = preview_primary.get().map(|(_, b)| b);
    let pip_bmp = preview_secondary.get().map(|(_, b)| b);
    let corner_now = pip_corner.get();
    let swapped_now = swapped.get();
    let is_recording = recording.get();
    let is_busy = busy_encoding.get();
    let latest_for_secondary = Rc::clone(&latest_raw);
    let secondary_for_btn = Rc::clone(&secondary_raw);
    let recorded_for_btn = Rc::clone(&recorded_frames);

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(14.0)
            .padding(10.0)
            .test_tag("story-camera-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let main_draw = main_bmp.clone();
            let pip_draw = pip_bmp.clone();
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .height(148.0)
                    .rounded_corners(12.0)
                    .clip_to_bounds()
                    .background(Color::from_rgba_u8(12, 18, 30, 255))
                    .test_tag("story-camera-preview"),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    let primary_img = if swapped_now {
                        pip_draw.clone().or_else(|| main_draw.clone())
                    } else {
                        main_draw.clone()
                    };
                    let overlay_img = if is_dual {
                        if swapped_now {
                            main_draw.clone()
                        } else {
                            pip_draw.clone()
                        }
                    } else {
                        None
                    };
                    Canvas(Modifier::empty().fill_max_size(), move |scope| {
                        let sz = scope.size();
                        if let Some(ref img) = primary_img {
                            let src = crop_src_rect(
                                img.width() as f32,
                                img.height() as f32,
                                sz.width,
                                sz.height,
                            );
                            let dst = Rect::from_origin_size(Point::ZERO, sz);
                            scope.draw_image_src(img.clone(), src, dst, 1.0, None);
                        }
                        if let Some(ref pip) = overlay_img {
                            let pw = (sz.width * 0.34).clamp(42.0, 120.0);
                            let ph = (sz.height * 0.44).clamp(42.0, 96.0);
                            let margin = 8.0;
                            let ox = match corner_now {
                                DualCameraPipCorner::TopLeft | DualCameraPipCorner::BottomLeft => {
                                    margin
                                }
                                DualCameraPipCorner::TopRight
                                | DualCameraPipCorner::BottomRight => {
                                    (sz.width - pw - margin).max(0.0)
                                }
                            };
                            let oy = match corner_now {
                                DualCameraPipCorner::TopLeft | DualCameraPipCorner::TopRight => {
                                    margin
                                }
                                DualCameraPipCorner::BottomLeft
                                | DualCameraPipCorner::BottomRight => {
                                    (sz.height - ph - margin).max(0.0)
                                }
                            };
                            let dst = Rect::from_origin_size(Point::new(ox, oy), Size::new(pw, ph));
                            let src =
                                crop_src_rect(pip.width() as f32, pip.height() as f32, pw, ph);
                            scope.draw_rect_at(
                                Rect::from_origin_size(
                                    Point::new(ox - 1.5, oy - 1.5),
                                    Size::new(pw + 3.0, ph + 3.0),
                                ),
                                Brush::solid(Color::from_rgba_u8(255, 255, 255, 220)),
                            );
                            scope.draw_image_src(pip.clone(), src, dst, 1.0, None);
                        }
                    });
                },
            );

            Text(
                if matches!(cam_state, CameraState::Failed(_)) {
                    "Camera unavailable on this device.".to_owned()
                } else if is_dual {
                    format!(
                        "Dual Camera ({lens_name}) · PiP: {} · {}",
                        corner_now.label(),
                        if secondary_captured.get() {
                            "Secondary lens locked"
                        } else {
                            "Capture secondary lens to composite"
                        }
                    )
                } else {
                    format!("Live Camera ({lens_name})")
                },
                Modifier::empty().test_tag("story-camera-status"),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );

            if let Some(err) = capture_error.get() {
                Text(
                    err,
                    Modifier::empty().test_tag("story-camera-error"),
                    text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                );
            }

            if is_dual {
                let latest_cap = Rc::clone(&latest_for_secondary);
                let sec_store = Rc::clone(&secondary_for_btn);
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move || {
                        let latest_c = Rc::clone(&latest_cap);
                        let sec_c = Rc::clone(&sec_store);
                        PillButtonEnabled(
                            if secondary_captured.get() {
                                "Retake PiP"
                            } else {
                                "Capture PiP Lens"
                            }
                            .to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            !is_busy,
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("story-dual-capture-secondary-btn"),
                            move || {
                                let snap = latest_c.borrow().clone().or_else(|| {
                                    latest_camera_frame()
                                        .and_then(|f| frame_to_captured(&f, unix_time_ms()))
                                });
                                if let Some(frame) = snap {
                                    let bmp = ImageBitmap::from_rgba8(
                                        frame.width,
                                        frame.height,
                                        frame.rgba.clone(),
                                    )
                                    .ok();
                                    *sec_c.borrow_mut() = Some(frame);
                                    if let Some(b) = bmp {
                                        let next_seq = preview_secondary
                                            .get_non_reactive()
                                            .map_or(1, |(s, _)| s.wrapping_add(1));
                                        preview_secondary.set(Some((next_seq, b)));
                                    }
                                    secondary_captured.set(true);
                                    cycle_story_lens();
                                } else {
                                    capture_error.set(Some(
                                        "No live camera frame available yet for PiP lens."
                                            .to_owned(),
                                    ));
                                }
                            },
                        );
                        PillButton(
                            format!("Corner: {}", corner_now.label()),
                            palette.surface_elevated,
                            palette.text_primary,
                            Modifier::empty().test_tag("story-dual-pip-corner-btn"),
                            move || pip_corner.set(pip_corner.get_non_reactive().next()),
                        );
                        PillButton(
                            "Swap".to_owned(),
                            palette.surface_elevated,
                            palette.text_primary,
                            Modifier::empty().test_tag("story-dual-swap-btn"),
                            move || swapped.set(!swapped.get_non_reactive()),
                        );
                    },
                );
            }

            let rec_btn_frames = Rc::clone(&recorded_for_btn);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    PillButtonEnabled(
                        format!("Flip ({lens_name})"),
                        palette.surface_elevated,
                        palette.text_primary,
                        has_multiple_lenses && !is_busy,
                        Modifier::empty().test_tag("story-camera-flip-btn"),
                        move || cycle_story_lens(),
                    );
                    PillButtonEnabled(
                        if is_busy { "Saving…" } else { "Snap Photo" }.to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        !is_busy && !is_recording,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("story-camera-snap-btn"),
                        move || {
                            capture_error.set(None);
                            busy_encoding.set(true);
                            let next = encode_job
                                .get_non_reactive()
                                .map_or(1, |(s, _)| s.wrapping_add(1));
                            encode_job.set(Some((next, PendingCameraEncode::Photo)));
                        },
                    );
                    let frames_clear = Rc::clone(&rec_btn_frames);
                    PillButtonEnabled(
                        if is_recording {
                            format!("Stop ({})", recorded_count.get())
                        } else {
                            "Record Video".to_owned()
                        },
                        if is_recording {
                            palette.danger_red
                        } else {
                            palette.surface_elevated
                        },
                        if is_recording {
                            palette.text_on_accent
                        } else {
                            palette.text_primary
                        },
                        !is_busy,
                        Modifier::empty().test_tag("story-camera-record-btn"),
                        move || {
                            if recording.get_non_reactive() {
                                recording.set(false);
                                busy_encoding.set(true);
                                let next = encode_job
                                    .get_non_reactive()
                                    .map_or(1, |(s, _)| s.wrapping_add(1));
                                encode_job.set(Some((next, PendingCameraEncode::Video)));
                            } else {
                                capture_error.set(None);
                                frames_clear.borrow_mut().clear();
                                record_started_ms.set(unix_time_ms());
                                last_recorded_ms.set(0);
                                recorded_count.set(0);
                                recording.set(true);
                            }
                        },
                    );
                },
            );
        },
    );
}
