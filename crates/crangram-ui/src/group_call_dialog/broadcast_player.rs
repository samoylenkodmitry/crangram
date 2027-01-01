//! Live room playback. The player owns the media clock and signals each transition.

use crangram_client::{
    ActiveGroupCall, BroadcastPart, BroadcastPlayback, BroadcastSource, BroadcastVideo,
    GroupCallMediaMode,
};
use cranpose::{
    LaunchedEffect,
    prelude::{
        BoxWithConstraints, BoxWithConstraintsScope, CollectEvents, ContentFrame, ContentScale,
        GraphicsLayer, Modifier, Text, composable, key, rememberMutableStateOf, rememberPlayer,
        rememberPlayerWith,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;
use cranpose_services::{
    AudioRole, MediaItem, Player, PlayerEvent, PlayerState, rememberIsPlaying, rememberPlayerError,
    rememberPlayerEvents, rememberPlayerState,
};

use crate::{
    presentation::GroupCallViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[composable]
pub(super) fn BroadcastPlayer(
    room: &ActiveGroupCall,
    playback: Option<BroadcastPlayback>,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    if let Some(playback) = playback {
        let generation = playback.generation;
        if room.media_mode == Some(GroupCallMediaMode::ParticipantStreams) {
            Sources(room, generation, playback.source, vm, palette);
        }
        key(generation, move || {
            StreamFrame(playback.clone(), vm, palette);
        });
        PillButton(
            "Stop watching".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("group-call-stop"),
            move || vm.get().on_stop_broadcast(generation),
        );
    } else {
        let call = room.call_ref;
        PillButton(
            "Watch broadcast".into(),
            palette.accent,
            palette.text_on_accent,
            Modifier::empty().test_tag("group-call-watch"),
            move || vm.get().on_watch(call),
        );
    }
}

#[composable]
fn Sources(
    room: &ActiveGroupCall,
    generation: u64,
    selected: BroadcastSource,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let mut choices = vec![
        (BroadcastSource::Auto, "Auto".to_owned()),
        (BroadcastSource::Pair, "Two speakers".to_owned()),
        (BroadcastSource::AudioOnly, "Audio only".to_owned()),
    ];
    for p in &room.participants {
        if p.camera_endpoint.is_some() {
            choices.push((
                BroadcastSource::Camera(p.peer),
                format!("Camera · {}", p.display_name),
            ));
        }
        if p.presentation_endpoint.is_some() {
            choices.push((
                BroadcastSource::Screen(p.peer),
                format!("Screen · {}", p.display_name),
            ));
        }
    }
    if !choices.iter().any(|(source, _)| *source == selected) {
        Text(
            "Waiting for the selected video",
            Modifier::empty(),
            text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
    FlowRow(
        Modifier::empty()
            .fill_max_width()
            .test_tag("group-call-sources"),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(6.0),
        move || {
            for (source, label) in &choices {
                let source = *source;
                let active = source == selected;
                PillButton(
                    label.clone(),
                    if active {
                        palette.accent
                    } else {
                        palette.surface_elevated
                    },
                    if active {
                        palette.text_on_accent
                    } else {
                        palette.accent_text
                    },
                    Modifier::empty().semantics(move |config| config.selected = Some(active)),
                    move || vm.get().on_broadcast_source(generation, source),
                );
            }
        },
    );
}

#[composable]
fn Listening(palette: CrangramPalette) {
    Text(
        "Live audio",
        Modifier::empty().test_tag("group-call-live-audio"),
        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
    );
}

#[composable]
fn PublisherFrame(clock: Player, video: BroadcastVideo, palette: CrangramPalette) {
    let view = rememberPlayerWith(|builder| builder.with_audio_role(AudioRole::Muted));
    let prepare = view.clone();
    LaunchedEffect(video.id, async move |_| {
        prepare.set_media_item(MediaItem::from_bytes(video.media.to_arc(), video.mime));
        prepare.prepare();
    });
    let playing = rememberIsPlaying(&clock).value();
    let ready = rememberPlayerState(&view).value() == PlayerState::Ready;
    let follower = view.clone();
    // A camera may arrive late. Start at the audio position once its decoder is ready.
    LaunchedEffect((playing, ready), async move |_| {
        if playing && ready && !follower.play_when_ready() {
            follower.seek_to(clock.current_position());
            follower.play();
        } else if !playing && follower.play_when_ready() {
            follower.pause();
        }
    });
    if rememberPlayerError(&view).read(Option::is_some) {
        Listening(palette);
    } else {
        VideoFrame(view, video.rotation);
    }
}

#[composable]
fn VideoFrame(player: Player, rotation: i32) {
    let degrees = rotation as f32;
    let aspect = cranpose::rememberPresentationState(&player).aspect_ratio();
    // A quarter turn needs the full square to avoid clipping a rotated landscape frame.
    let width_per_height = match (rotation, aspect) {
        (0 | 180, Some(ratio)) if ratio > 1.0 => ratio,
        _ => 1.0,
    };
    let view = player;
    BoxWithConstraints(Modifier::empty().fill_max_width(), move |scope| {
        ContentFrame(
            view.clone(),
            Modifier::empty()
                .fill_max_width()
                .height(scope.max_width().0 / width_per_height)
                .graphics_layer(move || GraphicsLayer {
                    rotation_z: degrees,
                    ..Default::default()
                })
                .test_tag("group-call-video"),
            ContentScale::Fit,
            || {},
        );
    });
}

fn item(part: &BroadcastPart) -> MediaItem {
    MediaItem::from_bytes(part.media.to_arc(), part.mime)
}

#[composable]
fn StreamFrame(
    playback: BroadcastPlayback,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let player = rememberPlayer();
    let installed = rememberMutableStateOf(|| None::<u64>);
    let queued = rememberMutableStateOf(|| None::<u64>);
    let events = rememberPlayerEvents(&player);
    let playlist = player.clone();
    CollectEvents(events, player.id(), move |event| {
        let Some(id) = installed.get() else { return };
        match event {
            PlayerEvent::MediaItemTransition { index: 1 } => {
                let Some(next) = queued.get() else { return };
                playlist.remove_media_item(0);
                installed.set(Some(next));
                queued.set(None);
            }
            PlayerEvent::PlaybackStateChanged(PlayerState::Ended) => {
                // Hold the completed ID until the next snapshot, even if a download
                // finishes before the client processes this event.
                playlist.clear_media_items();
                queued.set(None);
            }
            _ => return,
        }
        vm.get().on_part_ended(id);
    });
    let failed = rememberPlayerError(&player).read(Option::is_some);
    let playing = rememberIsPlaying(&player).value();
    let paused = rememberMutableStateOf(|| false);
    cranpose::KeepScreenOn(playing && !failed);
    if playback.current.is_some() {
        let control = player.clone();
        PillButton(
            if failed {
                "Retry playback"
            } else if playing {
                "Pause"
            } else {
                "Play"
            }
            .into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("group-call-playback-toggle"),
            move || {
                paused.set(playing);
                if playing {
                    control.pause();
                } else {
                    if failed {
                        control.prepare();
                    }
                    control.play();
                }
            },
        );
    }
    if failed || playback.current.is_none() {
        Text(
            if failed {
                "Could not play the broadcast"
            } else {
                "Loading broadcast…"
            },
            Modifier::empty().test_tag("group-call-playback-status"),
            text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
    if let Some(mut current) = playback.current {
        if let Some(companion) = current.companion.take() {
            let primary = current.video.take();
            let clock = player.clone();
            cranpose::prelude::Row(
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("group-call-pair"),
                cranpose::prelude::RowSpec::new(),
                move || {
                    for track in primary.iter().chain(std::iter::once(&companion)) {
                        let track = track.clone();
                        let master = clock.clone();
                        key(track.id, move || {
                            let media = track.clone();
                            let audio = master.clone();
                            cranpose::prelude::Box(
                                Modifier::empty().weight(1.0),
                                cranpose::prelude::BoxSpec::new(),
                                move || {
                                    PublisherFrame(audio.clone(), media.clone(), palette);
                                },
                            );
                        });
                    }
                },
            );
        } else if let Some(video) = current.video.take() {
            let clock = player.clone();
            key(video.id, move || {
                PublisherFrame(clock.clone(), video.clone(), palette)
            });
        } else if current.mime == "audio/ogg" {
            if !failed {
                Listening(palette);
            }
        } else {
            VideoFrame(player.clone(), current.rotation);
        }
        let next = playback.next;
        LaunchedEffect(
            (current.id, next.as_ref().map(|part| part.id)),
            async move |_| {
                let start = installed.get() != Some(current.id);
                if start {
                    player.set_media_item(item(&current));
                    installed.set(Some(current.id));
                    queued.set(None);
                }
                if let Some(next) = next
                    && queued.get().is_none()
                    && player.media_item_count() == 1
                {
                    player.add_media_item(item(&next));
                    queued.set(Some(next.id));
                }
                if start {
                    player.prepare();
                    if !paused.get_non_reactive() {
                        player.play();
                    }
                }
            },
        );
    }
}
