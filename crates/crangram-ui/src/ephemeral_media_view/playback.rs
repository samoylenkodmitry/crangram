//! The restricted viewer owns its decoder. It never publishes a transport or a seek control.
use std::rc::Rc;

use crangram_client::{EphemeralMediaKind, EphemeralMediaViewer, SharedBytes};
use cranpose::{
    LaunchedEffect,
    prelude::{
        Brush, Canvas, Column, ColumnSpec, ContentFrame, ContentScale, CornerRadii,
        HorizontalAlignment, LinearArrangement, MediaPlayback, Modifier, PlayMedia, PlaybackNotice,
        Point, Rect, Size, Text, composable, remember, rememberPlayPauseButtonState,
        rememberPlaybackStatus, rememberPlaybackTimeline, rememberPlayerWith,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{
    AudioRole, MediaItem, Player, PlayerState, rememberIsPlaying, rememberPlayerState,
};

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[composable]
pub(super) fn EphemeralNote(
    viewer: &EphemeralMediaViewer,
    bytes: SharedBytes,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let (chat, message_id) = (viewer.chat, viewer.message_id);
    let kind = viewer.kind;
    let title = kind.title(viewer.mode);
    let duration = crate::media_player::seconds(viewer.duration_secs);
    // The outer composition key owns one immutable item across countdown and layout changes.
    let item = remember(|| MediaItem::from_bytes(bytes.to_arc(), viewer.mime_type.clone()))
        .with(Clone::clone);
    let waveform = remember(|| Rc::<[f32]>::from(viewer.waveform.as_slice())).with(Rc::clone);
    let player = rememberPlayerWith(|builder| builder.with_audio_role(AudioRole::Private));
    PlayMedia(player.clone(), item, MediaPlayback::Once);
    let call_audio = vm.get().call_audio().collectAsState().get();
    let state = rememberPlayerState(&player).value();
    let interrupted = player.clone();
    let playing = rememberIsPlaying(&player).value();
    LaunchedEffect((player.id(), call_audio, state, playing), async move |_| {
        if call_audio && interrupted.play_when_ready() {
            interrupted.pause();
        }
    });
    LaunchedEffect((player.id(), state), async move |_| {
        if state == PlayerState::Ended {
            vm.get().on_finish_ephemeral_playback(chat, message_id);
        }
    });
    Column(
        Modifier::empty()
            .fill_max_width()
            .rounded_corners(14.0)
            .background(palette.surface)
            .padding(16.0)
            .test_tag("ephemeral-viewer-playback"),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(12.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            Text(
                title,
                Modifier::empty(),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            if let EphemeralMediaKind::Video { is_round } = kind {
                let (bounds, scale) = if is_round {
                    let side = crate::media_player::NOTE_SIZE;
                    (
                        Modifier::empty()
                            .size_points(side, side)
                            .rounded_corners(side * 0.5),
                        ContentScale::Crop,
                    )
                } else {
                    (
                        Modifier::empty()
                            .fill_max_width()
                            .height(260.0)
                            .rounded_corners(14.0),
                        ContentScale::Fit,
                    )
                };
                ContentFrame(
                    player.clone(),
                    bounds.clip_to_bounds().test_tag("ephemeral-video-frame"),
                    scale,
                    || {},
                );
            }
            PlaybackNotice(rememberPlaybackStatus(&player));
            let timeline = rememberPlaybackTimeline(&player, duration);
            Text(
                timeline.label(),
                Modifier::empty().test_tag("ephemeral-elapsed"),
                text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            let progress = timeline.fraction();
            let wf_bars = Rc::clone(&waveform);
            Canvas(
                Modifier::empty().fill_max_width().height(28.0),
                move |scope| {
                    let size = scope.size();
                    if wf_bars.is_empty() {
                        let radii = CornerRadii::uniform(4.0);
                        scope.draw_round_rect(Brush::solid(palette.surface_elevated), radii);
                        let fill_w = size.width * progress;
                        if fill_w > 0.0 {
                            scope.draw_round_rect_at(
                                Rect::from_origin_size(
                                    Point { x: 0.0, y: 0.0 },
                                    Size {
                                        width: fill_w,
                                        height: size.height,
                                    },
                                ),
                                Brush::solid(palette.accent),
                                radii,
                            );
                        }
                    } else {
                        let count = wf_bars.len().max(1) as f32;
                        let step = size.width / count;
                        let bar_w = (step * 0.65).max(2.0);
                        for (idx, &amp) in wf_bars.iter().enumerate() {
                            let frac = (idx as f32 + 0.5) / count;
                            let h = (size.height * amp.clamp(0.15, 1.0)).max(4.0);
                            let y = (size.height - h) * 0.5;
                            let color = if frac <= progress {
                                palette.accent
                            } else {
                                palette.text_secondary.with_alpha(0.4)
                            };
                            scope.draw_round_rect_at(
                                Rect::from_origin_size(
                                    Point {
                                        x: idx as f32 * step,
                                        y,
                                    },
                                    Size {
                                        width: bar_w,
                                        height: h,
                                    },
                                ),
                                Brush::solid(color),
                                CornerRadii::uniform(bar_w * 0.5),
                            );
                        }
                    }
                },
            );

            if call_audio {
                Text(
                    "Paused for call",
                    Modifier::empty().test_tag("ephemeral-call-paused"),
                    text_style(14.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            } else if state == PlayerState::Ready {
                PauseOrResume(player.clone(), palette, vm);
            }
        },
    );
}

#[composable]
fn PauseOrResume(player: Player, palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    let control = rememberPlayPauseButtonState(&player);
    if !control.is_enabled() {
        return;
    }
    PillButton(
        if control.show_play() {
            "Resume"
        } else {
            "Pause"
        }
        .to_owned(),
        palette.accent,
        palette.text_on_accent,
        Modifier::empty().test_tag("ephemeral-pause-resume"),
        move || {
            // The decoder can finish between the last frame and the touch.
            if !vm.get().call_audio().value() && player.playback_state() == PlayerState::Ready {
                control.on_click();
            }
        },
    );
}
