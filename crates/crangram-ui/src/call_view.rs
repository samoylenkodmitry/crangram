// VoIP call overlay: compact top banner when minimized and full-screen call controls when expanded.

use std::rc::Rc;

use crangram_client::{
    CallAudioRoute, CallNetworkHandoffState, ScreenShareAction, ScreenShareState,
    model::VoipCallView,
};
use crangram_voip::protocol::{CallEndReason, CallMedia, CallState, EndpointKind};
use cranpose::{
    DisposableEffect,
    liquid::{Glass, LiquidModifierExt, LiquidMotion, LiquidShape},
    modal::register_modal,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, CollectEvents, Color, Column, ColumnSpec,
        CornerRadii, HorizontalAlignment, ImageBitmap, LinearArrangement, Modifier, Point, Rect,
        RoundedCornerShape, Row, RowSpec, ScrollState, Size, Stroke, Text, VerticalAlignment,
        composable, remember, rememberMutableStateOf, window_insets,
    },
    text::FontWeight,
};
#[cfg(feature = "video")]
use cranpose::{
    PlayerSurfaceIntake,
    prelude::{BoxWithConstraints, BoxWithConstraintsScope, ContentScale},
};
use cranpose_animation::{
    AnimationSpec, RepeatMode, StartOffset, animateColorAsState, animateFloatAsState,
    infiniteRepeatable, rememberInfiniteTransition,
};
use cranpose_coroflow::{Handle, StateFlowCollect};
#[cfg(feature = "video")]
use cranpose_services::VideoRotation;
use cranpose_services::{
    CallMuteState, CameraFrame, CameraState, FrameFormat, LensFacing, camera, camera_state,
    latest_camera_frame, rememberCameraFrames, rememberCameraLenses,
};

use crate::{
    icons::{AccentIconButtonEnabled, IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    microphone_control::{OnMicrophoneRevoked, rememberMicrophoneControl},
    motion::{Entrance, Unfolding, colour_shift, entering, rememberLatest},
    presentation::{CallPresentation, CallViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{Avatar, AvatarSpec, PillButton, format_duration},
};

/// The tint of the glass that lies on the water of a call.
const CALL_CHIP: Color = Color::from_rgba_u8(12, 30, 66, 110);

#[composable]
pub(crate) fn CallOverlaySlot(
    vm: Handle<CallViewModel>,
    presentation: CallPresentation,
    palette: CrangramPalette,
) {
    let call = vm.get().call().collectAsStateWithLifecycle().get();
    let minimized = vm.get().minimized().collectAsStateWithLifecycle().get();
    if matches!(presentation, CallPresentation::FullScreen)
        && let Some(active) = call
            .as_ref()
            .filter(|v| matches!(v.state, CallState::Connecting | CallState::Active))
    {
        if !active.muted {
            let visit = active.visit;
            OnMicrophoneRevoked(move || vm.get().on_mute(visit, CallMuteState::Muted));
        }
        let route = cranpose_services::rememberMediaRouteState().value().active;
        let identity = route.map(|device| (device.id, device.kind));
        cranpose::LaunchedEffect((active.call_id, identity), async move |_| {
            vm.get().on_output_changed();
        });
    }
    match presentation {
        CallPresentation::Minimized => {
            let shown = minimized && call.is_some();
            let last = rememberLatest(call);
            Unfolding(shown, move || {
                if let Some(call) = last.clone() {
                    MinimizedCallBanner(call, palette, vm);
                }
            });
        }
        CallPresentation::FullScreen => {
            let feedback = vm
                .get()
                .call_history()
                .collectAsStateWithLifecycle()
                .read(|h| h.pending_feedback.clone());
            if let Some(call) = call.filter(|_| !minimized) {
                FullScreenCallView(call, vm);
            } else if let Some(fb) = feedback {
                crate::call_history_dialog::CallFeedbackDialog(fb, vm, palette);
            }
        }
    }
}

fn call_status_label(call: &VoipCallView) -> String {
    if call.held && !matches!(call.state, CallState::Ended(_)) {
        return "On hold".into();
    }
    match call.state {
        CallState::Idle => "Idle".to_string(),
        CallState::RequestingDh => "Securing call…".to_string(),
        CallState::WaitingAccept => "Ringing…".to_string(),
        CallState::IncomingRinging => match call.media {
            CallMedia::Audio => "Incoming voice call".to_string(),
            CallMedia::Video => "Incoming video call".to_string(),
        },
        CallState::Accepting | CallState::Confirming => "Exchanging keys…".to_string(),
        CallState::Connecting => "Connecting…".to_string(),
        CallState::Active => format_duration(call.duration_secs),
        CallState::Ended(reason) => match reason {
            CallEndReason::Hangup => "Call ended".to_string(),
            CallEndReason::Missed => "Missed call".to_string(),
            CallEndReason::Busy => "Busy".to_string(),
            CallEndReason::Disconnect => "Disconnected".to_string(),
        },
    }
}

fn banner_color_for_state(state: CallState, palette: CrangramPalette) -> Color {
    match state {
        CallState::Active | CallState::IncomingRinging => palette.secret_green,
        CallState::Ended(_) => palette.danger_red,
        CallState::RequestingDh
        | CallState::WaitingAccept
        | CallState::Accepting
        | CallState::Confirming
        | CallState::Connecting => palette.accent,
        CallState::Idle => palette.surface_elevated,
    }
}

#[composable]
fn MinimizedCallBanner(call: VoipCallView, palette: CrangramPalette, vm: Handle<CallViewModel>) {
    let status = call_status_label(&call);
    let visit = call.visit;
    let screen = match call.local_screen_share {
        Some(ScreenShareState::Starting) => Some(("Screen access pending", "Cancel")),
        Some(ScreenShareState::Sharing) => Some(("Sharing screen", "Stop share")),
        _ => None,
    };
    let bg = animateColorAsState(
        banner_color_for_state(call.state, palette),
        colour_shift(),
        "call banner",
    )
    .get();
    Row(
        crate::glass::pebble(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(12.0, 4.0),
            22.0,
            bg,
            crate::glass::lighter(bg, 0.4),
        )
        .clickable(move |_: Point| vm.get().on_toggle_minimized())
        .padding_symmetric(14.0, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(
                if screen.is_some() {
                    IconKind::Share
                } else {
                    IconKind::Phone
                },
                palette.text_on_accent,
                16.0,
            );
            Text(
                if let Some((title, _)) = screen {
                    format!("{title} · {}", call.peer_name)
                } else {
                    format!("{} · {status}", call.peer_name)
                },
                Modifier::empty().weight(1.0),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_on_accent),
            );
            if let Some((_, label)) = screen {
                PillButton(
                    label.into(),
                    Color::from_rgba_u8(255, 255, 255, 52),
                    palette.text_on_accent,
                    Modifier::empty().test_tag("call-banner-screen-stop"),
                    move || vm.get().on_screen_share(visit, ScreenShareAction::Stop),
                );
            } else {
                PillButton(
                    "Expand".to_string(),
                    Color::from_rgba_u8(255, 255, 255, 52),
                    palette.text_on_accent,
                    Modifier::empty(),
                    move || vm.get().on_toggle_minimized(),
                );
            }
            PillButton(
                "End".to_string(),
                Color::from_rgba_u8(0, 0, 0, 64),
                palette.text_on_accent,
                Modifier::empty(),
                move || vm.get().on_hangup(),
            );
        },
    );
}

#[composable]
fn FullScreenCallView(call: VoipCallView, vm: Handle<CallViewModel>) {
    // The wallpaper of a call is dark in both themes.
    let look = crate::wallpaper::local_appearance().current();
    let palette = crate::theme::palette(Some(true), look);
    DisposableEffect((), move |disposable| {
        let reg = register_modal(Rc::new(move || vm.get().on_set_minimized(true)));
        disposable.on_dispose(move || drop(reg))
    });

    let show_stats = rememberMutableStateOf(|| false);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let status = call_status_label(&call);
    let color_idx = (call.peer_user_id.unsigned_abs() % 8) as u8;
    let endpoint_label = match call.active_endpoint {
        Some(EndpointKind::PeerToPeer) => "P2P",
        Some(EndpointKind::Reflector) => "Reflector",
        None => "Negotiating",
    };
    let insets = window_insets();
    let bottom_inset = insets.safe_area.bottom.max(insets.ime.bottom);
    let call_bg = Color::from_rgb_u8(0x0B, 0x15, 0x20);
    let is_ringing = call.state == CallState::IncomingRinging;
    #[cfg(feature = "video")]
    let remote_frames = call
        .remote_video
        .as_ref()
        .filter(|_| call.peer_video_active || call.media.is_video())
        .map(crangram_client::model::RemoteVideoStream::frames);
    #[cfg(feature = "video")]
    let show_video_stage = remote_frames.is_some() && call.peer_video_active;
    #[cfg(not(feature = "video"))]
    let show_video_stage = false;

    Box(
        entering(Modifier::empty(), Entrance::Page)
            .fill_max_size()
            .background(call_bg),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if !show_video_stage {
                crate::wallpaper::Wallpaper(palette);
            }
            #[cfg(feature = "video")]
            if let Some(frames) = remote_frames.clone() {
                let video_display_size = rememberMutableStateOf(|| None::<(u32, u32)>);
                BoxWithConstraints(
                    Modifier::empty().fill_max_size().clip_to_bounds(),
                    move |scope| {
                        let constraints = scope.constraints();
                        let view_landscape = constraints.max_width >= constraints.max_height;
                        let scale = match video_display_size.get() {
                            Some((vw, vh)) if vw > 0 && vh > 0 => {
                                let video_landscape = vw >= vh;
                                if view_landscape == video_landscape {
                                    ContentScale::Crop
                                } else {
                                    ContentScale::Fit
                                }
                            }
                            _ => ContentScale::Fit,
                        };
                        RemoteCallSurface(frames.clone(), scale, video_display_size);
                    },
                );
            }
            let call_inner = call.clone();
            let status_inner = status.clone();
            Box(
                Modifier::empty().fill_max_size().padding_each(
                    insets.safe_area.left + 24.0,
                    insets.safe_area.top + 20.0,
                    insets.safe_area.right + 24.0,
                    bottom_inset + 24.0,
                ),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Row(
                        Modifier::empty()
                            .align(Alignment::TOP_CENTER)
                            .fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            PillButton(
                                "Minimize".to_string(),
                                Color::from_rgba_u8(255, 255, 255, 28),
                                Color::from_rgb_u8(240, 244, 248),
                                Modifier::empty(),
                                move || vm.get().on_toggle_minimized(),
                            );
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Box(
                                        crate::glass::panel(Modifier::empty(), 13.0, CALL_CHIP)
                                            .padding_symmetric(10.0, 5.0),
                                        BoxSpec::new(),
                                        move || {
                                            Text(
                                                endpoint_label,
                                                Modifier::empty(),
                                                text_style(
                                                    12.0,
                                                    FontWeight::SEMI_BOLD,
                                                    Color::from_rgb_u8(150, 226, 255),
                                                ),
                                            );
                                        },
                                    );
                                    if call.peer_video_active
                                        || call.local_video_active
                                        || call.local_screen_share
                                            == Some(ScreenShareState::Sharing)
                                    {
                                        let video_badge = match (
                                            call.peer_video_active,
                                            call.local_screen_share
                                                == Some(ScreenShareState::Sharing),
                                            call.local_video_active,
                                        ) {
                                            (true, true, _) => "Screen + Remote",
                                            (false, true, _) => "Sharing Screen",
                                            (true, false, true) => "Video 2-Way",
                                            (true, false, false) => "Remote Video",
                                            (false, false, true) => "Camera On",
                                            (false, false, false) => "",
                                        };
                                        Box(
                                            Modifier::empty()
                                                .test_tag("call-video-status-badge")
                                                .background(Color::from_rgba_u8(
                                                    0x2E, 0xBD, 0x54, 0x48,
                                                ))
                                                .rounded_corners(12.0)
                                                .padding_symmetric(10.0, 5.0),
                                            BoxSpec::new(),
                                            move || {
                                                Text(
                                                    video_badge,
                                                    Modifier::empty(),
                                                    text_style(
                                                        12.0,
                                                        FontWeight::SEMI_BOLD,
                                                        Color::from_rgb_u8(230, 255, 236),
                                                    ),
                                                );
                                            },
                                        );
                                    }
                                    Row(
                                        crate::glass::panel(
                                            Modifier::empty().height_in(36.0, f32::INFINITY),
                                            18.0,
                                            if show_stats.get() {
                                                palette.accent
                                            } else {
                                                CALL_CHIP
                                            },
                                        )
                                        .clickable(move |_: Point| {
                                            show_stats.set(!show_stats.get());
                                        })
                                        .padding_symmetric(12.0, 5.0),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                5.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            VectorIcon(
                                                IconKind::Stats,
                                                Color::from_rgb_u8(240, 244, 248),
                                                14.0,
                                            );
                                            Text(
                                                "Stats",
                                                Modifier::empty(),
                                                text_style(
                                                    12.0,
                                                    FontWeight::SEMI_BOLD,
                                                    Color::from_rgb_u8(240, 244, 248),
                                                ),
                                            );
                                        },
                                    );
                                },
                            );
                        },
                    );

                    if call_inner.local_video_active {
                        LocalCameraPreviewCard(
                            Modifier::empty()
                                .align(Alignment::TOP_END)
                                .padding_each(0.0, 56.0, 0.0, 0.0),
                            palette,
                        );
                    }

                    let call_col = call_inner.clone();
                    let status_col = status_inner.clone();
                    Column(
                        Modifier::empty()
                            .align(if show_video_stage {
                                Alignment::BOTTOM_CENTER
                            } else {
                                Alignment::CENTER
                            })
                            .width_in(280.0, 440.0)
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding_each(0.0, 56.0, 0.0, 16.0),
                        ColumnSpec::new()
                            .vertical_arrangement(LinearArrangement::SpacedBy(20.0))
                            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                        move || {
                            if !show_video_stage {
                                CallAvatarWithPulse(
                                    call_col.peer_name.clone(),
                                    color_idx,
                                    is_ringing,
                                    call_bg,
                                    palette,
                                );
                            }
                            let peer_name_lbl = call_col.peer_name.clone();
                            let peer_uid = call_col.peer_user_id;
                            let status_lbl = status_col.clone();
                            Column(
                                if show_video_stage {
                                    Modifier::empty()
                                        .background(Color::from_rgba_u8(0x08, 0x10, 0x1A, 0x88))
                                        .rounded_corners(14.0)
                                        .test_tag("call-peer-profile-btn")
                                        .clickable(move |_: Point| {
                                            vm.get().on_open_peer_info(peer_uid);
                                        })
                                        .padding_symmetric(14.0, 6.0)
                                } else {
                                    Modifier::empty()
                                        .rounded_corners(12.0)
                                        .test_tag("call-peer-profile-btn")
                                        .clickable(move |_: Point| {
                                            vm.get().on_open_peer_info(peer_uid);
                                        })
                                        .padding_symmetric(10.0, 4.0)
                                },
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(4.0))
                                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                                move || {
                                    Text(
                                        peer_name_lbl.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            24.0,
                                            FontWeight::BOLD,
                                            Color::from_rgb_u8(255, 255, 255),
                                        ),
                                    );
                                    Text(
                                        status_lbl.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            15.0,
                                            FontWeight::MEDIUM,
                                            Color::from_rgb_u8(186, 206, 226),
                                        ),
                                    );
                                },
                            );
                            if let Some(emojis) = call_col.emojis {
                                EmojiVerificationCard(emojis);
                            }
                            let stats = call_col.clone();
                            Unfolding(show_stats.get(), move || {
                                let stats = stats.clone();
                                Column(
                                    Modifier::empty(),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(12.0))
                                        .horizontal_alignment(
                                            HorizontalAlignment::CenterHorizontally,
                                        ),
                                    move || {
                                        CallMetricsPill(&stats, palette);
                                        MicLevelMeter(stats.mic_level, palette.secret_green);
                                    },
                                );
                            });
                            if matches!(call_col.state, CallState::Connecting | CallState::Active) {
                                CallRouteAndHandoffBar(
                                    call_col.audio_route,
                                    call_col.handoff_state,
                                    palette,
                                    vm,
                                );
                            }
                            Box(
                                if show_video_stage {
                                    Modifier::empty()
                                        .glass_effect(
                                            Glass::regular()
                                                .shape(LiquidShape::RoundedRect(26.0))
                                                .tint(Color::from_rgba_u8(0x08, 0x10, 0x1A, 0x9C)),
                                        )
                                        .border(
                                            1.0,
                                            Brush::solid(Color::from_rgba_u8(255, 255, 255, 42)),
                                            RoundedCornerShape::uniform(26.0),
                                        )
                                        .padding_symmetric(14.0, 12.0)
                                } else {
                                    Modifier::empty()
                                },
                                BoxSpec::new(),
                                move || {
                                    CallActionButtons(
                                        CallControlsState {
                                            visit: call_col.visit,
                                            held: call_col.held,
                                            state: call_col.state,
                                            muted: call_col.muted,
                                            speaker: call_col.speaker,
                                            video_active: call_col.local_video_active
                                                && call_col.local_screen_share
                                                    != Some(ScreenShareState::Sharing),
                                            screen: call_col.local_screen_share,
                                        },
                                        palette,
                                        vm,
                                    );
                                },
                            );
                        },
                    );
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewMirror {
    Mirror,
    Normal,
}

#[inline]
fn preview_inverse_rotate(rot: u16, sw: usize, sh: usize, ux: usize, uy: usize) -> (usize, usize) {
    match rot {
        90 => (uy, sh - 1 - ux),
        180 => (sw - 1 - ux, sh - 1 - uy),
        270 => (sw - 1 - uy, ux),
        _ => (ux, uy),
    }
}

pub(crate) fn downscale_camera_frame(
    frame: &CameraFrame,
    mirror: PreviewMirror,
) -> Option<ImageBitmap> {
    let sw = frame.width as usize;
    let sh = frame.height as usize;
    if sw == 0 || sh == 0 {
        return None;
    }
    let rot = frame.rotation_degrees % 360;
    let (uw, uh) = match rot {
        90 | 270 => (sh, sw),
        _ => (sw, sh),
    };
    const MAX_EDGE: usize = 320;
    let (dw, dh) = if uw.max(uh) <= MAX_EDGE {
        (uw, uh)
    } else if uw >= uh {
        (MAX_EDGE, ((uh * MAX_EDGE) / uw).max(1))
    } else {
        (((uw * MAX_EDGE) / uh).max(1), MAX_EDGE)
    };
    let mut pixels = vec![0u8; dw * dh * 4];
    match frame.format {
        FrameFormat::Nv12 => {
            let y_len = sw.saturating_mul(sh);
            if frame.bytes.len() < y_len + y_len / 2 {
                return None;
            }
            let (luma, chroma) = frame.bytes.split_at(y_len);
            for dy in 0..dh {
                let uy = ((dy * uh + uh / 2) / dh).min(uh - 1);
                for dx in 0..dw {
                    let target_x = match mirror {
                        PreviewMirror::Mirror => dw - 1 - dx,
                        PreviewMirror::Normal => dx,
                    };
                    let ux = ((target_x * uw + uw / 2) / dw).min(uw - 1);
                    let (sx, sy) = preview_inverse_rotate(rot, sw, sh, ux, uy);
                    let y_val = i32::from(luma[sy * sw + sx]);
                    let uv_idx = (sy / 2) * sw + (sx & !1);
                    let cb = i32::from(chroma[uv_idx]) - 128;
                    let cr = i32::from(chroma[uv_idx + 1]) - 128;
                    let dst = (dy * dw + dx) * 4;
                    pixels[dst] = (y_val + ((91881 * cr) >> 16)).clamp(0, 255) as u8;
                    pixels[dst + 1] =
                        (y_val - ((22554 * cb + 46802 * cr) >> 16)).clamp(0, 255) as u8;
                    pixels[dst + 2] = (y_val + ((116130 * cb) >> 16)).clamp(0, 255) as u8;
                    pixels[dst + 3] = 255;
                }
            }
        }
        FrameFormat::Rgba8 | FrameFormat::Rgb8 => {
            let stride = if frame.format == FrameFormat::Rgba8 {
                4
            } else {
                3
            };
            if frame.bytes.len() < sw.saturating_mul(sh).saturating_mul(stride) {
                return None;
            }
            for dy in 0..dh {
                let uy = ((dy * uh + uh / 2) / dh).min(uh - 1);
                for dx in 0..dw {
                    let target_x = match mirror {
                        PreviewMirror::Mirror => dw - 1 - dx,
                        PreviewMirror::Normal => dx,
                    };
                    let ux = ((target_x * uw + uw / 2) / dw).min(uw - 1);
                    let (sx, sy) = preview_inverse_rotate(rot, sw, sh, ux, uy);
                    let p = (sy * sw + sx) * stride;
                    let dst = (dy * dw + dx) * 4;
                    pixels[dst] = frame.bytes[p];
                    pixels[dst + 1] = frame.bytes[p + 1];
                    pixels[dst + 2] = frame.bytes[p + 2];
                    pixels[dst + 3] = 255;
                }
            }
        }
    }
    ImageBitmap::from_rgba8(dw as u32, dh as u32, pixels).ok()
}

pub(crate) fn crop_src_rect(src_w: f32, src_h: f32, dst_w: f32, dst_h: f32) -> Rect {
    if src_w <= 0.0 || src_h <= 0.0 || dst_w <= 0.0 || dst_h <= 0.0 {
        return Rect::from_origin_size(
            Point { x: 0.0, y: 0.0 },
            Size {
                width: src_w.max(1.0),
                height: src_h.max(1.0),
            },
        );
    }
    let src_aspect = src_w / src_h;
    let dst_aspect = dst_w / dst_h;
    if src_aspect > dst_aspect {
        let crop_w = src_h * dst_aspect;
        Rect::from_origin_size(
            Point {
                x: (src_w - crop_w) * 0.5,
                y: 0.0,
            },
            Size {
                width: crop_w,
                height: src_h,
            },
        )
    } else {
        let crop_h = src_w / dst_aspect;
        Rect::from_origin_size(
            Point {
                x: 0.0,
                y: (src_h - crop_h) * 0.5,
            },
            Size {
                width: src_w,
                height: crop_h,
            },
        )
    }
}

#[composable]
pub(crate) fn LocalCameraPreviewCard(modifier: Modifier, palette: CrangramPalette) {
    let lenses_state = rememberCameraLenses().get();
    let active_facing = lenses_state
        .active
        .as_deref()
        .and_then(|id| lenses_state.lenses.iter().find(|lens| lens.id == id))
        .map(|lens| lens.facing);
    let desired_mirror = if matches!(active_facing, Some(LensFacing::Back)) {
        PreviewMirror::Normal
    } else {
        PreviewMirror::Mirror
    };
    let mirror_state = rememberMutableStateOf(|| desired_mirror);
    if mirror_state.get_non_reactive() != desired_mirror {
        mirror_state.set(desired_mirror);
    }
    let preview = rememberMutableStateOf(|| {
        latest_camera_frame().and_then(|frame| {
            downscale_camera_frame(&frame, desired_mirror).map(|bmp| (frame.sequence, bmp))
        })
    });
    CollectEvents(rememberCameraFrames(), (), move |frame| {
        let prev_seq = preview.get_non_reactive().map(|(seq, _)| seq);
        if prev_seq == Some(frame.sequence) {
            return;
        }
        let mirror = mirror_state.get_non_reactive();
        if let Some(bmp) = downscale_camera_frame(&frame, mirror) {
            preview.set(Some((frame.sequence, bmp)));
        }
    });
    let has_multiple_lenses = lenses_state.lenses.len() > 1;
    let status_hint = match camera_state() {
        CameraState::Starting => "Starting camera…",
        CameraState::Failed(_) => "Camera unavailable",
        _ => "You",
    };
    let current_bitmap = preview.get().map(|(_, bmp)| bmp);

    Box(modifier, BoxSpec::new(), move || {
        let bmp = current_bitmap.clone();
        let lenses = lenses_state.clone();
        Box(
            Modifier::empty()
                .size_points(116.0, 154.0)
                .background(Color::from_rgb_u8(0x13, 0x22, 0x33))
                .rounded_corners(16.0)
                .clip_to_bounds()
                .border(
                    1.5,
                    Brush::solid(Color::from_rgba_u8(255, 255, 255, 76)),
                    RoundedCornerShape::uniform(16.0),
                ),
            BoxSpec::new().content_alignment(Alignment::CENTER),
            move || {
                if let Some(bitmap) = bmp.clone() {
                    Canvas(Modifier::empty().fill_max_size(), move |scope| {
                        let size = scope.size();
                        let src = crop_src_rect(
                            bitmap.width() as f32,
                            bitmap.height() as f32,
                            size.width,
                            size.height,
                        );
                        let dst = Rect::from_origin_size(Point { x: 0.0, y: 0.0 }, size);
                        scope.draw_image_src(bitmap.clone(), src, dst, 1.0, None);
                    });
                } else {
                    Column(
                        Modifier::empty().padding(10.0),
                        ColumnSpec::new()
                            .vertical_arrangement(LinearArrangement::SpacedBy(6.0))
                            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                        move || {
                            VectorIcon(IconKind::Video, palette.accent_text, 24.0);
                            Text(
                                status_hint,
                                Modifier::empty(),
                                text_style(
                                    11.0,
                                    FontWeight::MEDIUM,
                                    Color::from_rgb_u8(206, 222, 238),
                                ),
                            );
                        },
                    );
                }
                Box(
                    Modifier::empty()
                        .align(Alignment::BOTTOM_START)
                        .padding(6.0)
                        .background(Color::from_rgba_u8(0x0B, 0x15, 0x20, 0xB0))
                        .rounded_corners(8.0)
                        .padding_symmetric(7.0, 2.0),
                    BoxSpec::new(),
                    move || {
                        Text(
                            "You",
                            Modifier::empty(),
                            text_style(
                                10.5,
                                FontWeight::SEMI_BOLD,
                                Color::from_rgb_u8(245, 248, 252),
                            ),
                        );
                    },
                );
                if has_multiple_lenses {
                    let lenses_click = lenses.clone();
                    Box(
                        Modifier::empty().align(Alignment::BOTTOM_END).padding(4.0),
                        BoxSpec::new(),
                        move || {
                            let l = lenses_click.clone();
                            VectorIconButton(
                                IconKind::SwitchCamera,
                                IconButtonSpec::compact(
                                    Color::from_rgba_u8(0x0B, 0x15, 0x20, 0xC8),
                                    Color::from_rgb_u8(245, 248, 252),
                                    30.0,
                                ),
                                move || {
                                    if l.lenses.len() < 2 {
                                        return;
                                    }
                                    let current_idx = l
                                        .active
                                        .as_deref()
                                        .and_then(|active| {
                                            l.lenses.iter().position(|item| item.id == active)
                                        })
                                        .unwrap_or(0);
                                    let next = &l.lenses[(current_idx + 1) % l.lenses.len()];
                                    if let Some(cam) = camera() {
                                        let _ = cam.use_lens(&next.id);
                                    }
                                },
                            );
                        },
                    );
                }
            },
        );
    });
}

#[composable]
fn CallAvatarWithPulse(
    peer_name: String,
    color_idx: u8,
    ringing: bool,
    ring_color: Color,
    palette: CrangramPalette,
) {
    const AVATAR_SIZE: f32 = 104.0;
    const RING_RADIUS: f32 = AVATAR_SIZE * 0.5 + 8.0;
    const PULSE_CYCLE_MS: u64 = 1_950;
    Box(
        Modifier::empty().size_points(164.0, 164.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if ringing {
                let transition = rememberInfiniteTransition("incoming call");
                let progress = transition.animateFloat(
                    0.0,
                    1.0,
                    infiniteRepeatable(
                        AnimationSpec::linear(PULSE_CYCLE_MS),
                        RepeatMode::Restart,
                        StartOffset::default(),
                    ),
                    "ring expansion",
                );
                Canvas(
                    Modifier::empty()
                        .fill_max_size()
                        .test_tag("incoming-call-pulse"),
                    move |scope| {
                        let center = Point {
                            x: scope.size().width * 0.5,
                            y: scope.size().height * 0.5,
                        };
                        let t = progress.value();
                        let stroke = 3.0;
                        let outer = center.x.min(center.y) - stroke * 0.5;
                        scope.draw_circle_stroked(
                            Brush::solid(palette.secret_green.with_alpha(0.38 * (1.0 - t))),
                            center,
                            RING_RADIUS + (outer - RING_RADIUS) * t,
                            Stroke::new(stroke),
                        );
                    },
                );
            } else {
                Canvas(Modifier::empty().fill_max_size(), move |scope| {
                    scope.draw_circle_stroked(
                        Brush::solid(Color::from_rgba_u8(255, 255, 255, 28)),
                        Point {
                            x: scope.size().width * 0.5,
                            y: scope.size().height * 0.5,
                        },
                        RING_RADIUS,
                        Stroke::new(2.0),
                    );
                });
            }
            Avatar(
                peer_name.clone(),
                AvatarSpec {
                    color_index: color_idx,
                    size: AVATAR_SIZE,
                    online: false,
                    is_secret: false,
                    ring_color,
                    cache_key: None,
                    image_bytes: None,
                },
                palette,
            );
        },
    );
}

#[composable]
fn EmojiVerificationCard(emojis: [&'static str; 4]) {
    Column(
        crate::glass::panel(
            entering(Modifier::empty(), Entrance::Piece(0)),
            22.0,
            CALL_CHIP,
        )
        .padding_symmetric(20.0, 12.0),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(4.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            Row(
                Modifier::empty(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(14.0)),
                move || {
                    for (order, glyph) in (1..).zip(emojis) {
                        Text(
                            glyph,
                            entering(Modifier::empty(), Entrance::Piece(order)),
                            text_style(28.0, FontWeight::NORMAL, Color::from_rgb_u8(255, 255, 255)),
                        );
                    }
                },
            );
            Text(
                "Compare these 4 emojis with peer",
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, Color::from_rgb_u8(186, 206, 226)),
            );
        },
    );
}

#[composable]
fn CallMetricsPill(call: &VoipCallView, palette: CrangramPalette) {
    let kbps = (call.bitrate_bps / 1000).max(0);
    let loss_pct = (call.loss_rate * 100.0).clamp(0.0, 100.0);
    let mut summary = format!(
        "RTT {:.0} ms · loss {:.1}% · jitter {:.0} ms · {kbps} kbps",
        call.rtt_ms, loss_pct, call.jitter_ms
    );
    if call.peer_muted {
        summary.push_str(" · Peer muted");
    }
    if let Some(output) = cranpose_services::rememberMediaRouteState().value().active {
        summary.push_str(" · ");
        summary.push_str(&output.name);
    }
    if call.handoff_state != CallNetworkHandoffState::Stable {
        summary.push_str(" · ");
        summary.push_str(call.handoff_state.label());
    }
    Box(
        crate::glass::panel(Modifier::empty(), 14.0, CALL_CHIP).padding_symmetric(12.0, 6.0),
        BoxSpec::new(),
        move || {
            Text(
                summary.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::MEDIUM, palette.bubble_out_meta),
            );
        },
    );
}

#[composable]
fn CallRouteAndHandoffBar(
    active_route: CallAudioRoute,
    handoff: CallNetworkHandoffState,
    palette: CrangramPalette,
    vm: Handle<CallViewModel>,
) {
    Column(
        Modifier::empty(),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(6.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            let outputs = cranpose_services::rememberMediaRouteState().value();
            if outputs.picker_supported || !outputs.routes.is_empty() {
                crate::media_route_controls::MediaRouteControl(
                    crate::media_route_controls::RouteControlSurface::Call,
                    palette,
                );
            } else {
                Row(
                    Modifier::empty(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        for route in CallAudioRoute::ALL {
                            let selected = route == active_route;
                            PillButton(
                                route.label().to_owned(),
                                if selected { palette.accent } else { CALL_CHIP },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    Color::from_rgb_u8(230, 238, 248)
                                },
                                Modifier::empty().test_tag(format!("call-route-{}", route.slug())),
                                move || vm.get().on_set_audio_route(route),
                            );
                        }
                    },
                );
            }
            PillButton(
                match handoff {
                    CallNetworkHandoffState::Switching => "Switching Network…",
                    CallNetworkHandoffState::Reconnected => "Network Switched · Rebind",
                    CallNetworkHandoffState::Stable => "Switch Network / Reconnect",
                }
                .to_owned(),
                if handoff == CallNetworkHandoffState::Switching {
                    palette.warning_amber
                } else {
                    CALL_CHIP
                },
                Color::from_rgb_u8(235, 242, 250),
                Modifier::empty().test_tag("call-network-handoff"),
                move || vm.get().on_trigger_network_handoff(),
            );
        },
    );
}

#[composable]
fn MicLevelMeter(level: f32, active_color: Color) {
    let level = animateFloatAsState(level.clamp(0.0, 1.0), LiquidMotion::snappy(), "mic level");
    Canvas(Modifier::empty().width(200.0).height(8.0), move |scope| {
        let clamped = level.get().clamp(0.0, 1.0);
        let size = scope.size();
        let radii = CornerRadii::uniform(size.height * 0.5);
        scope.draw_round_rect(Brush::solid(Color::from_rgba_u8(255, 255, 255, 32)), radii);
        let w = size.width * clamped;
        if w > 0.0 {
            scope.draw_round_rect_at(
                Rect::from_origin_size(
                    Point { x: 0.0, y: 0.0 },
                    Size {
                        width: w,
                        height: size.height,
                    },
                ),
                Brush::solid(active_color),
                radii,
            );
        }
    });
}

#[composable]
fn LabeledCallButton(
    icon: IconKind,
    label: &'static str,
    bg: Color,
    size: f32,
    tag: &'static str,
    enabled: bool,
    on_click: impl Fn() + 'static,
) {
    let white = Color::from_rgb_u8(255, 255, 255);
    let label_color = Color::from_rgb_u8(206, 222, 238);
    let click = Rc::new(on_click);
    Column(
        Modifier::empty().width(68.0),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(6.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            let click_inner = Rc::clone(&click);
            AccentIconButtonEnabled(
                icon,
                IconButtonSpec::round(bg, white, size),
                Modifier::empty().test_tag(tag).content_description(label),
                enabled,
                move || click_inner(),
            );
            Text(
                label,
                Modifier::empty(),
                text_style(11.5, FontWeight::MEDIUM, label_color),
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CallControlsState {
    visit: u64,
    held: bool,
    state: CallState,
    muted: bool,
    speaker: bool,
    video_active: bool,
    screen: Option<ScreenShareState>,
}

#[composable]
fn ScreenButton(
    visit: u64,
    state: ScreenShareState,
    palette: CrangramPalette,
    vm: Handle<CallViewModel>,
) {
    if state == ScreenShareState::Off {
        let confirm = rememberMutableStateOf(|| false);
        LabeledCallButton(
            IconKind::Share,
            "Screen",
            Color::from_rgba_u8(255, 255, 255, 36),
            52.0,
            "call-screen-share-btn",
            true,
            move || confirm.set(true),
        );
        crate::widgets::ConfirmActionDialog(
            confirm,
            "call-screen-share",
            "The other caller can see your screen, including notifications. Screen audio stays off.",
            "Share screen",
            palette,
            move || vm.get().on_screen_share(visit, ScreenShareAction::Start),
        );
    } else {
        LabeledCallButton(
            IconKind::Share,
            if state == ScreenShareState::Starting {
                "Cancel"
            } else {
                "Stop Share"
            },
            palette.accent,
            52.0,
            "call-screen-share-stop",
            state != ScreenShareState::Stopping,
            move || vm.get().on_screen_share(visit, ScreenShareAction::Stop),
        );
    }
}

#[composable]
fn CallActionButtons(
    controls: CallControlsState,
    palette: CrangramPalette,
    vm: Handle<CallViewModel>,
) {
    cranpose::widgets::FlowRow(
        Modifier::empty(),
        cranpose::widgets::FlowSpec::new()
            .main_axis_spacing(10.0)
            .cross_axis_spacing(10.0),
        move || {
            if controls.state == CallState::IncomingRinging {
                LabeledCallButton(
                    IconKind::PhoneHangup,
                    "Decline",
                    palette.danger_red,
                    60.0,
                    "call-decline-btn",
                    true,
                    move || vm.get().on_hangup(),
                );
                LabeledCallButton(
                    IconKind::Phone,
                    "Accept",
                    palette.secret_green,
                    60.0,
                    "call-accept-btn",
                    true,
                    move || vm.get().on_accept(),
                );
            } else {
                let visit = controls.visit;
                let unmute = if controls.muted && !controls.held {
                    Some(rememberMicrophoneControl(visit, move || {
                        vm.get().on_mute(visit, CallMuteState::Unmuted)
                    }))
                } else {
                    None
                };
                let label = if controls.held {
                    "On hold"
                } else {
                    unmute.map_or("Mute", |control| control.label("Unmute"))
                };
                LabeledCallButton(
                    if controls.muted {
                        IconKind::MicOff
                    } else {
                        IconKind::Mic
                    },
                    label,
                    if controls.muted {
                        palette.warning_amber
                    } else {
                        Color::from_rgba_u8(255, 255, 255, 36)
                    },
                    52.0,
                    "call-mute-btn",
                    !controls.held,
                    move || {
                        if let Some(control) = unmute {
                            control.press();
                        } else if !controls.held {
                            vm.get().on_mute(visit, CallMuteState::Muted);
                        }
                    },
                );
                LabeledCallButton(
                    IconKind::Video,
                    if controls.video_active {
                        "Cam On"
                    } else {
                        "Camera"
                    },
                    if controls.video_active {
                        palette.secret_green
                    } else {
                        Color::from_rgba_u8(255, 255, 255, 36)
                    },
                    52.0,
                    "call-camera-btn",
                    true,
                    move || vm.get().on_toggle_video(),
                );
                if let Some(state) = controls.screen {
                    cranpose::prelude::key(visit, || {
                        ScreenButton(visit, state, palette, vm);
                    });
                }
                LabeledCallButton(
                    IconKind::Speaker,
                    "Speaker",
                    if controls.speaker {
                        palette.accent
                    } else {
                        Color::from_rgba_u8(255, 255, 255, 36)
                    },
                    52.0,
                    "call-speaker-btn",
                    true,
                    move || vm.get().on_toggle_speaker(),
                );
                LabeledCallButton(
                    IconKind::PhoneHangup,
                    "End",
                    palette.danger_red,
                    52.0,
                    "call-end-btn",
                    true,
                    move || vm.get().on_hangup(),
                );
            }
        },
    );
}

/// Present a rotated Cranpose queue with the same orientation in all call types.
#[cfg(feature = "video")]
#[composable]
pub(crate) fn RemoteCallSurface(
    frames: cranpose_services::DecodedFrames,
    scale: ContentScale,
    size_state: cranpose::prelude::MutableState<Option<(u32, u32)>>,
) {
    PlayerSurfaceIntake(
        frames,
        Modifier::empty().fill_max_size(),
        scale,
        move |decoded, presenter| {
            if let Some(frame) = decoded.latest_frame() {
                let rot = VideoRotation::from_degrees(frame.info().metadata as i32)
                    .unwrap_or_else(|| frame.rotation());
                let rotated = frame.with_rotation(rot);
                let disp = rotated.display_size();
                if size_state.get_non_reactive() != Some(disp) {
                    size_state.set(Some(disp));
                }
                let _ = presenter.present(rotated, None);
            }
        },
    );
}
