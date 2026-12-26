// VoIP call overlay: compact top banner when minimized and full-screen call controls when expanded.

use std::{rc::Rc, time::Duration};

use crangram_client::model::{ClientCommand, VoipCallView};
use crangram_voip::protocol::{CallEndReason, CallMedia, CallState, EndpointKind};
use cranpose::{
    DisposableEffect, LaunchedEffect, MutableState, delay,
    modal::register_modal,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, CornerRadii,
        HorizontalAlignment, LinearArrangement, Modifier, Point, Rect, RoundedCornerShape, Row,
        RowSpec, ScrollState, Size, Stroke, Text, VerticalAlignment, composable, mutableStateOf,
        remember, window_insets,
    },
    text::FontWeight,
};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    theme::{CrangramPalette, text_style},
    widgets::{Avatar, AvatarSpec, Callback, Dispatch, PillButton, format_duration},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallPresentation {
    Minimized,
    FullScreen,
}

#[composable]
pub(crate) fn CallOverlaySlot(
    call_state: MutableState<Option<VoipCallView>>,
    presentation: CallPresentation,
    palette: CrangramPalette,
    on_toggle_minimized: Callback,
    dispatch: Dispatch,
) {
    let Some(call) = call_state.get() else {
        return;
    };
    match presentation {
        CallPresentation::Minimized => {
            MinimizedCallBanner(call, palette, on_toggle_minimized, dispatch);
        }
        CallPresentation::FullScreen => {
            FullScreenCallView(call, palette, on_toggle_minimized, dispatch);
        }
    }
}

fn call_status_label(call: &VoipCallView) -> String {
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
fn MinimizedCallBanner(
    call: VoipCallView,
    palette: CrangramPalette,
    on_expand: Callback,
    dispatch: Dispatch,
) {
    let status = call_status_label(&call);
    let bg = banner_color_for_state(call.state, palette);
    let expand_click = on_expand.clone();
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(bg)
            .clickable(move |_: Point| expand_click.call())
            .padding_symmetric(14.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(IconKind::Phone, palette.text_on_accent, 16.0);
            Text(
                format!("{} · {status}", call.peer_name),
                Modifier::empty().weight(1.0),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_on_accent),
            );
            let exp = on_expand.clone();
            PillButton(
                "Expand".to_string(),
                Color::from_rgba_u8(255, 255, 255, 52),
                palette.text_on_accent,
                Modifier::empty(),
                move || exp.call(),
            );
            let d = dispatch.clone();
            PillButton(
                "End".to_string(),
                Color::from_rgba_u8(0, 0, 0, 64),
                palette.text_on_accent,
                Modifier::empty(),
                move || d.send(ClientCommand::HangupCall),
            );
        },
    );
}

#[composable]
fn FullScreenCallView(
    call: VoipCallView,
    palette: CrangramPalette,
    on_minimize: Callback,
    dispatch: Dispatch,
) {
    let min_esc = on_minimize.clone();
    DisposableEffect((), move |disposable| {
        let reg = register_modal(Rc::new(move || min_esc.call()));
        disposable.on_dispose(move || drop(reg))
    });

    let show_stats = remember(|| mutableStateOf(false)).with(|s| *s);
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

    Box(
        Modifier::empty()
            .fill_max_size()
            .background(call_bg)
            .padding_each(
                insets.safe_area.left + 20.0,
                insets.safe_area.top + 20.0,
                insets.safe_area.right + 20.0,
                bottom_inset + 20.0,
            ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let call_inner = call.clone();
            let status_inner = status.clone();
            let min_outer = on_minimize.clone();
            let d_outer = dispatch.clone();
            Column(
                Modifier::empty()
                    .width_in(280.0, 440.0)
                    .fill_max_width()
                    .vertical_scroll(scroll, false),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(20.0))
                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                move || {
                    let min_row = min_outer.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let min = min_row.clone();
                            PillButton(
                                "Minimize".to_string(),
                                Color::from_rgba_u8(255, 255, 255, 28),
                                Color::from_rgb_u8(240, 244, 248),
                                Modifier::empty(),
                                move || min.call(),
                            );
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Box(
                                        Modifier::empty()
                                            .background(Color::from_rgba_u8(0x2A, 0xAB, 0xEE, 0x38))
                                            .rounded_corners(12.0)
                                            .padding_symmetric(10.0, 5.0),
                                        BoxSpec::new(),
                                        move || {
                                            Text(
                                                endpoint_label,
                                                Modifier::empty(),
                                                text_style(
                                                    12.0,
                                                    FontWeight::SEMI_BOLD,
                                                    palette.accent_text,
                                                ),
                                            );
                                        },
                                    );
                                    Row(
                                        Modifier::empty()
                                            .height_in(36.0, f32::INFINITY)
                                            .background(if show_stats.get() {
                                                Color::from_rgba_u8(255, 255, 255, 48)
                                            } else {
                                                Color::from_rgba_u8(255, 255, 255, 20)
                                            })
                                            .rounded_corners(12.0)
                                            .clickable(move |_: Point| {
                                                show_stats.set(!show_stats.get());
                                            })
                                            .padding_symmetric(10.0, 5.0),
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
                    CallAvatarWithPulse(
                        call_inner.peer_name.clone(),
                        color_idx,
                        is_ringing,
                        call_bg,
                        palette,
                    );
                    let peer_name_lbl = call_inner.peer_name.clone();
                    let status_lbl = status_inner.clone();
                    Column(
                        Modifier::empty(),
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
                    if let Some(emojis) = call_inner.emojis {
                        EmojiVerificationCard(emojis);
                    }
                    if show_stats.get() {
                        CallMetricsPill(&call_inner, palette);
                        MicLevelMeter(call_inner.mic_level, palette.secret_green);
                    }
                    CallActionButtons(
                        call_inner.state,
                        call_inner.muted,
                        call_inner.speaker,
                        palette,
                        d_outer.clone(),
                    );
                },
            );
        },
    );
}

#[composable]
fn CallAvatarWithPulse(
    peer_name: String,
    color_idx: u8,
    ringing: bool,
    ring_color: Color,
    palette: CrangramPalette,
) {
    let phase = remember(|| mutableStateOf(0_u8)).with(|s| *s);
    LaunchedEffect(ringing, async move |_| {
        if !ringing {
            return;
        }
        loop {
            delay(Duration::from_millis(650)).await;
            phase.set((phase.get() + 1) % 3);
        }
    });
    let current_phase = phase.get();
    Box(
        Modifier::empty().size_points(148.0, 148.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if ringing {
                let extra = match current_phase {
                    0 => 0.0,
                    1 => 10.0,
                    _ => 20.0,
                };
                let alpha = match current_phase {
                    0 => 0x60,
                    1 => 0x3D,
                    _ => 0x1E,
                };
                let pulse_color = Color::from_rgba_u8(0x2E, 0xBD, 0x54, alpha);
                Canvas(Modifier::empty().fill_max_size(), move |scope| {
                    let center = Point {
                        x: scope.size().width * 0.5,
                        y: scope.size().height * 0.5,
                    };
                    scope.draw_circle_stroked(
                        Brush::solid(pulse_color),
                        center,
                        54.0 + extra,
                        Stroke::new(3.0),
                    );
                });
            }
            Avatar(
                peer_name.clone(),
                AvatarSpec {
                    color_index: color_idx,
                    size: 96.0,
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
        Modifier::empty()
            .background(Color::from_rgba_u8(255, 255, 255, 20))
            .rounded_corners(14.0)
            .border(
                1.0,
                Brush::solid(Color::from_rgba_u8(255, 255, 255, 36)),
                RoundedCornerShape::uniform(14.0),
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
                    for glyph in emojis {
                        Text(
                            glyph,
                            Modifier::empty(),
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
    Box(
        Modifier::empty()
            .background(Color::from_rgba_u8(255, 255, 255, 16))
            .rounded_corners(12.0)
            .padding_symmetric(12.0, 6.0),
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
fn MicLevelMeter(level: f32, active_color: Color) {
    let clamped = level.clamp(0.0, 1.0);
    Canvas(Modifier::empty().width(200.0).height(8.0), move |scope| {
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
    on_click: impl Fn() + 'static,
) {
    let white = Color::from_rgb_u8(255, 255, 255);
    let label_color = Color::from_rgb_u8(206, 222, 238);
    let click = Rc::new(on_click);
    Column(
        Modifier::empty(),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(6.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            let click_inner = Rc::clone(&click);
            VectorIconButton(icon, IconButtonSpec::round(bg, white, size), move || {
                click_inner();
            });
            Text(
                label,
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, label_color),
            );
        },
    );
}

#[composable]
fn CallActionButtons(
    state: CallState,
    muted: bool,
    speaker: bool,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    Row(
        Modifier::empty(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(22.0))
            .vertical_alignment(VerticalAlignment::Top),
        move || {
            if state == CallState::IncomingRinging {
                let d1 = dispatch.clone();
                LabeledCallButton(
                    IconKind::PhoneHangup,
                    "Decline",
                    palette.danger_red,
                    62.0,
                    move || d1.send(ClientCommand::HangupCall),
                );
                let d2 = dispatch.clone();
                LabeledCallButton(
                    IconKind::Phone,
                    "Accept",
                    palette.secret_green,
                    62.0,
                    move || d2.send(ClientCommand::AcceptCall),
                );
            } else {
                let d_mute = dispatch.clone();
                LabeledCallButton(
                    if muted {
                        IconKind::MicOff
                    } else {
                        IconKind::Mic
                    },
                    if muted { "Unmute" } else { "Mute" },
                    if muted {
                        palette.warning_amber
                    } else {
                        Color::from_rgba_u8(255, 255, 255, 36)
                    },
                    56.0,
                    move || d_mute.send(ClientCommand::ToggleCallMute),
                );
                let d_spk = dispatch.clone();
                LabeledCallButton(
                    IconKind::Speaker,
                    "Speaker",
                    if speaker {
                        palette.accent
                    } else {
                        Color::from_rgba_u8(255, 255, 255, 36)
                    },
                    56.0,
                    move || d_spk.send(ClientCommand::ToggleCallSpeaker),
                );
                let d_end = dispatch.clone();
                LabeledCallButton(
                    IconKind::PhoneHangup,
                    "End",
                    palette.danger_red,
                    62.0,
                    move || d_end.send(ClientCommand::HangupCall),
                );
            }
        },
    );
}
