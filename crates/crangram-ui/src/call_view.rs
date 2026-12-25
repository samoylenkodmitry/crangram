// VoIP call overlay: compact top banner when minimized and full-screen call controls when expanded.

use crangram_client::model::{ClientCommand, VoipCallView};
use crangram_voip::protocol::{CallEndReason, CallMedia, CallState, EndpointKind};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, HorizontalAlignment,
        LinearArrangement, Modifier, Point, Rect, RoundedCornerShape, Row, RowSpec, Size, Text,
        VerticalAlignment, composable,
    },
    text::FontWeight,
};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::{Avatar, AvatarSpec, Callback, Dispatch, IconChip, PillButton, format_duration},
};

#[composable]
pub(crate) fn CallOverlay(
    call: VoipCallView,
    minimized: bool,
    palette: CrangramPalette,
    on_toggle_minimized: Callback,
    dispatch: Dispatch,
) {
    if minimized {
        MinimizedCallBanner(call, palette, on_toggle_minimized, dispatch);
    } else {
        FullScreenCallView(call, palette, on_toggle_minimized, dispatch);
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

#[composable]
fn MinimizedCallBanner(
    call: VoipCallView,
    palette: CrangramPalette,
    on_expand: Callback,
    dispatch: Dispatch,
) {
    let status = call_status_label(&call);
    let expand_click = on_expand.clone();
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.secret_green)
            .clickable(move |_: Point| expand_click.call())
            .padding_symmetric(14.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                format!("📞 {} · {status}", call.peer_name),
                Modifier::empty().weight(1.0),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_on_accent),
            );
            let exp = on_expand.clone();
            PillButton(
                "Expand".to_string(),
                Color::from_rgba_u8(255, 255, 255, 50),
                palette.text_on_accent,
                Modifier::empty(),
                move || exp.call(),
            );
            let d = dispatch.clone();
            PillButton(
                "End".to_string(),
                palette.danger_red,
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
    let status = call_status_label(&call);
    let color_idx = (call.peer_user_id.unsigned_abs() % 8) as u8;
    let endpoint_label = match call.active_endpoint {
        Some(EndpointKind::PeerToPeer) => "P2P",
        Some(EndpointKind::Reflector) => "Reflector",
        None => "Negotiating",
    };
    Box(
        Modifier::empty()
            .fill_max_size()
            .background(Color::from_rgb_u8(0x0B, 0x15, 0x20))
            .padding(24.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let call_inner = call.clone();
            let status_inner = status.clone();
            let min_outer = on_minimize.clone();
            let d_outer = dispatch.clone();
            Column(
                Modifier::empty().width_in(300.0, 440.0).fill_max_width(),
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
                            Box(
                                Modifier::empty()
                                    .background(Color::from_rgba_u8(0x2A, 0xAB, 0xEE, 0x38))
                                    .rounded_corners(12.0)
                                    .padding_symmetric(10.0, 4.0),
                                BoxSpec::new(),
                                move || {
                                    Text(
                                        endpoint_label,
                                        Modifier::empty(),
                                        text_style(12.0, FontWeight::SEMI_BOLD, palette.accent),
                                    );
                                },
                            );
                        },
                    );
                    Avatar(
                        call_inner.peer_name.clone(),
                        AvatarSpec {
                            color_index: color_idx,
                            size: 96.0,
                            online: false,
                            is_secret: false,
                        },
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
                                    Color::from_rgb_u8(168, 190, 212),
                                ),
                            );
                        },
                    );
                    if let Some(emojis) = call_inner.emojis {
                        EmojiVerificationCard(emojis);
                    }
                    CallMetricsPill(&call_inner, palette);
                    MicLevelMeter(call_inner.mic_level, palette.secret_green);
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
                text_style(12.0, FontWeight::MEDIUM, Color::from_rgb_u8(170, 192, 214)),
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
    Canvas(Modifier::empty().width(200.0).height(6.0), move |scope| {
        let size = scope.size();
        scope.draw_rect(Brush::solid(Color::from_rgba_u8(255, 255, 255, 32)));
        let w = size.width * clamped;
        if w > 0.0 {
            scope.draw_rect_at(
                Rect::from_origin_size(
                    Point { x: 0.0, y: 0.0 },
                    Size {
                        width: w,
                        height: size.height,
                    },
                ),
                Brush::solid(active_color),
            );
        }
    });
}

#[composable]
fn CallActionButtons(
    state: CallState,
    muted: bool,
    speaker: bool,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    let white = Color::from_rgb_u8(255, 255, 255);
    Row(
        Modifier::empty(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(22.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if state == CallState::IncomingRinging {
                let d1 = dispatch.clone();
                IconChip(
                    "✕".to_string(),
                    palette.danger_red,
                    white,
                    62.0,
                    move || {
                        d1.send(ClientCommand::HangupCall);
                    },
                );
                let d2 = dispatch.clone();
                IconChip(
                    "📞".to_string(),
                    palette.secret_green,
                    white,
                    62.0,
                    move || {
                        d2.send(ClientCommand::AcceptCall);
                    },
                );
            } else {
                let d_mute = dispatch.clone();
                IconChip(
                    if muted { "🔇" } else { "🎙" }.to_string(),
                    if muted {
                        palette.warning_amber
                    } else {
                        Color::from_rgba_u8(255, 255, 255, 36)
                    },
                    white,
                    56.0,
                    move || d_mute.send(ClientCommand::ToggleCallMute),
                );
                let d_spk = dispatch.clone();
                IconChip(
                    "🔊".to_string(),
                    if speaker {
                        palette.accent
                    } else {
                        Color::from_rgba_u8(255, 255, 255, 36)
                    },
                    white,
                    56.0,
                    move || d_spk.send(ClientCommand::ToggleCallSpeaker),
                );
                let d_end = dispatch.clone();
                IconChip(
                    "✕".to_string(),
                    palette.danger_red,
                    white,
                    62.0,
                    move || {
                        d_end.send(ClientCommand::HangupCall);
                    },
                );
            }
        },
    );
}
