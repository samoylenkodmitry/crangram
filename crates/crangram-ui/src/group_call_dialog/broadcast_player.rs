//! Live room playback. The player owns the media clock and signals each transition.

use crangram_client::{
    ActiveGroupCall, BroadcastIntent, BroadcastPart, BroadcastPlayback, BroadcastSource,
    BroadcastTile, BroadcastVideo, GroupCallMediaMode,
};
use cranpose::{
    DisposableEffect, LaunchedEffect, PlayerDisplayMode,
    prelude::{
        Alignment, Box, BoxSpec, BoxWithConstraints, BoxWithConstraintsScope, CollectEvents, Color,
        ContentFrame, ContentScale, GraphicsLayer, Modifier, MutableState, State, Text, composable,
        derivedStateOf, key, rememberMutableStateOf, rememberPlayer, rememberPlayerWith,
    },
    rememberCuesState, rememberPictureInPictureButtonState, rememberTracksState,
    request_player_display_mode,
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;
use cranpose_services::{
    AudioRole, MediaItem, Player, PlayerEvent, PlayerState, TrackType, rememberIsPlaying,
    rememberPlayerError, rememberPlayerEvents, rememberPlayerState,
};

use crate::{
    presentation::GroupCallViewModel,
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Window {
    requested: MutableState<bool>,
    is_floating: State<bool>,
    // Whether the system can float a player.
    is_supported: bool,
}

impl Window {
    pub(super) fn active(self) -> bool {
        self.is_floating.get()
    }
}

#[composable]
pub(super) fn rememberWindow(playback: Option<&BroadcastPlayback>) -> Window {
    let requested = rememberMutableStateOf(|| false);
    let system = rememberPictureInPictureButtonState();
    let active = system.is_in_picture_in_picture();
    let watching = playback.is_some();
    LaunchedEffect((active, watching), async move |_| {
        if !active || !watching {
            if active && requested.get_non_reactive() {
                drop(request_player_display_mode(PlayerDisplayMode::Normal));
            }
            requested.set(false);
        }
    });
    DisposableEffect((), move |scope| {
        scope.on_dispose(move || {
            if requested.get_non_reactive()
                && cranpose::player_display_mode() == PlayerDisplayMode::PictureInPicture
            {
                drop(request_player_display_mode(PlayerDisplayMode::Normal));
            }
        })
    });
    Window {
        requested,
        is_floating: derivedStateOf(move || requested.get() && system.is_in_picture_in_picture()),
        is_supported: system.is_enabled(),
    }
}

#[composable]
pub(super) fn BroadcastPlayer(
    room: &ActiveGroupCall,
    playback: Option<BroadcastPlayback>,
    window: Window,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    if let Some(playback) = playback {
        let generation = playback.generation;
        let floating = window.active();
        if !floating && room.media_mode == Some(GroupCallMediaMode::ParticipantStreams) {
            if playback.source != BroadcastSource::AudioOnly {
                Quality(generation, playback.quality, vm, palette);
            }
            Sources(room, generation, playback.source.clone(), vm, palette);
        }
        key(generation, move || {
            StreamFrame(playback.clone(), window, vm, palette);
        });
        if floating {
            return;
        }
        crate::media_route_controls::MediaRouteControl(
            crate::media_route_controls::RouteControlSurface::Call,
            palette,
        );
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
fn Quality(
    generation: u64,
    selected: crangram_client::BroadcastQuality,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    use crangram_client::BroadcastQuality::{High, Low, Medium};

    use crate::{switch_row::ChoiceRow, tab_lens::Segment};

    Text(
        "Video quality",
        Modifier::empty()
            .heading()
            .test_tag("group-call-video-quality"),
        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
    );
    ChoiceRow(
        vec![
            (Low, Segment::tagged("Low", "group-call-quality-low")),
            (
                Medium,
                Segment::tagged("Medium", "group-call-quality-medium"),
            ),
            (High, Segment::tagged("High", "group-call-quality-high")),
        ],
        selected,
        palette,
        move |quality| vm.get().on_broadcast_quality(generation, quality),
    );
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
        (
            BroadcastSource::Grid(std::sync::Arc::from([])),
            "Grid".to_owned(),
        ),
        (BroadcastSource::AudioOnly, "Audio only".to_owned()),
    ];
    if matches!(selected, BroadcastSource::Grid(_)) {
        Text(
            "Select people to show together",
            Modifier::empty(),
            text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
        );
    }
    for p in &room.participants {
        if let BroadcastSource::Grid(pinned) = &selected {
            if p.camera_endpoint.is_some()
                || p.presentation_endpoint.is_some()
                || pinned.contains(&p.peer)
            {
                choices.push((BroadcastSource::Camera(p.peer), p.display_name.clone()));
            }
            continue;
        }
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
    if !matches!(selected, BroadcastSource::Grid(_))
        && !choices.iter().any(|(source, _)| *source == selected)
    {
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
                let source = source.clone();
                let toggle = match (&selected, &source) {
                    (BroadcastSource::Grid(_), BroadcastSource::Camera(peer)) => Some(*peer),
                    _ => None,
                };
                let active = match (&selected, &source) {
                    (BroadcastSource::Grid(peers), BroadcastSource::Camera(peer)) => {
                        peers.contains(peer)
                    }
                    (BroadcastSource::Grid(_), BroadcastSource::Grid(_)) => true,
                    _ => source == selected,
                };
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
                    move || {
                        if let Some(peer) = toggle {
                            vm.get().on_toggle_publisher(generation, peer);
                        } else if !active {
                            vm.get().on_broadcast_source(generation, source.clone());
                        }
                    },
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
fn PublisherGrid(
    clock: Player,
    tiles: Vec<BroadcastTile>,
    window: Window,
    palette: CrangramPalette,
) {
    use cranpose::prelude::{Column, ColumnSpec, Row, RowSpec};
    if window.active() {
        if let Some(video) = tiles.into_iter().find_map(|tile| tile.video) {
            key(video.id, move || {
                PublisherFrame(clock.clone(), video.clone(), window, palette)
            });
        } else {
            Listening(palette);
        }
        return;
    }
    let columns = tiles.len().saturating_sub(1).isqrt() + 1;
    let tiles: std::sync::Arc<[BroadcastTile]> = tiles.into();
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("group-call-grid"),
        ColumnSpec::new(),
        move || {
            for start in (0..tiles.len()).step_by(columns) {
                let items = std::sync::Arc::clone(&tiles);
                let master = clock.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new(),
                    move || {
                        for tile in items[start..].iter().take(columns) {
                            let tile = tile.clone();
                            let player = master.clone();
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new(),
                                move || {
                                    if let Some(video) = &tile.video {
                                        let audio = player.clone();
                                        let track = video.clone();
                                        key(track.id, move || {
                                            PublisherFrame(
                                                audio.clone(),
                                                track.clone(),
                                                window,
                                                palette,
                                            )
                                        });
                                    } else {
                                        Text(
                                            "Waiting for video",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::MEDIUM,
                                                palette.text_secondary,
                                            ),
                                        );
                                    }
                                    Text(
                                        tile.name.clone(),
                                        Modifier::empty(),
                                        text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                                    );
                                },
                            );
                        }
                    },
                );
            }
        },
    );
}

#[composable]
fn PublisherFrame(clock: Player, video: BroadcastVideo, window: Window, palette: CrangramPalette) {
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
        VideoFrame(view, video.rotation, window);
    }
}

#[composable]
fn VideoFrame(player: Player, rotation: i32, window: Window) {
    let degrees = rotation as f32;
    let aspect = cranpose::rememberPresentationState(&player).aspect_ratio();
    // A quarter turn needs the full square to avoid clipping a rotated landscape frame.
    let width_per_height = match (rotation, aspect) {
        (0 | 180, Some(ratio)) if ratio > 1.0 => ratio,
        _ => 1.0,
    };
    let floating = window.active();
    let cues = rememberCuesState(&player).cues();
    let caption = cues
        .cues
        .iter()
        .map(|cue| cue.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let bounds = if floating {
        Modifier::empty().fill_max_size()
    } else {
        Modifier::empty().fill_max_width()
    };
    BoxWithConstraints(bounds, move |scope| {
        let player = player.clone();
        let caption = caption.clone();
        let frame = if floating {
            Modifier::empty().fill_max_size()
        } else {
            Modifier::empty()
                .fill_max_width()
                .height(scope.max_width().0 / width_per_height)
        };
        Box(
            frame,
            BoxSpec::new().content_alignment(Alignment::CENTER),
            move || {
                ContentFrame(
                    player.clone(),
                    Modifier::empty()
                        .fill_max_size()
                        .graphics_layer(move || GraphicsLayer {
                            rotation_z: degrees,
                            ..Default::default()
                        })
                        .test_tag("group-call-video"),
                    ContentScale::Fit,
                    || {},
                );
                if !caption.trim().is_empty() {
                    Text(
                        caption.clone(),
                        Modifier::empty()
                            .align(Alignment::BOTTOM_CENTER)
                            .background(Color::from_rgba_u8(0, 0, 0, 196))
                            .padding(6.0)
                            .test_tag("group-call-subtitle"),
                        text_style(
                            14.0,
                            FontWeight::MEDIUM,
                            Color::from_rgba_u8(255, 255, 255, 255),
                        ),
                    );
                }
            },
        );
    });
}

fn item(part: &BroadcastPart) -> MediaItem {
    MediaItem::from_bytes(part.media.to_arc(), part.mime)
}

#[composable]
fn StreamFrame(
    playback: BroadcastPlayback,
    window: Window,
    vm: Handle<GroupCallViewModel>,
    palette: CrangramPalette,
) {
    let player = rememberPlayer();
    let generation = playback.generation;
    let intent = playback.intent;
    let installed = rememberMutableStateOf(|| None::<u64>);
    let queued = rememberMutableStateOf(|| None::<u64>);
    let events = rememberPlayerEvents(&player);
    let playlist = player.clone();
    CollectEvents(events, player.id(), move |event| {
        let Some(id) = installed.get() else { return };
        match event {
            PlayerEvent::PlayWhenReadyChanged(ready) => {
                // Clearing a finished playlist is not a user pause.
                if playlist.media_item_count() != 0
                    && playlist.play_when_ready() == ready
                    && matches!(
                        playlist.playback_state(),
                        PlayerState::Ready | PlayerState::Buffering
                    )
                {
                    let next = if ready {
                        BroadcastIntent::Play
                    } else {
                        BroadcastIntent::Pause
                    };
                    vm.get().on_broadcast_intent(generation, next);
                }
                return;
            }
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
    cranpose::KeepScreenOn(playing && !failed);
    let tracks = rememberTracksState(&player);
    if !window.active() {
        if window.is_supported
            && playback.current.as_ref().is_some_and(|part| {
                part.video.is_some()
                    || part.companion.is_some()
                    || part.grid.iter().any(|tile| tile.video.is_some())
                    || part.mime.starts_with("video/")
            })
        {
            PillButton(
                "Picture in picture".into(),
                palette.surface_elevated,
                palette.accent_text,
                Modifier::empty().test_tag("group-call-pip"),
                move || {
                    if request_player_display_mode(PlayerDisplayMode::PictureInPicture).is_ok() {
                        window.requested.set(true);
                    }
                },
            );
        }
        if tracks.is_enabled() && tracks.tracks().contains_type(TrackType::Text) {
            let off = tracks
                .selection()
                .disabled_track_types
                .contains(&TrackType::Text);
            PillButton(
                if off {
                    "Show captions"
                } else {
                    "Hide captions"
                }
                .into(),
                palette.surface_elevated,
                palette.accent_text,
                Modifier::empty().test_tag("group-call-captions"),
                move || tracks.set_subtitles_enabled(off),
            );
        }
        let control = player.clone();
        PillButton(
            if failed {
                "Retry playback"
            } else if intent == BroadcastIntent::Play {
                "Pause"
            } else {
                "Play"
            }
            .into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("group-call-playback-toggle"),
            move || {
                let choice = if failed || intent == BroadcastIntent::Pause {
                    BroadcastIntent::Play
                } else {
                    BroadcastIntent::Pause
                };
                vm.get().on_broadcast_intent(generation, choice);
                if failed {
                    control.prepare();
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
        if !current.grid.is_empty() {
            PublisherGrid(
                player.clone(),
                std::mem::take(&mut current.grid),
                window,
                palette,
            );
        } else if let Some(companion) = current.companion.take() {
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
                            Box(Modifier::empty().weight(1.0), BoxSpec::new(), move || {
                                PublisherFrame(audio.clone(), media.clone(), window, palette);
                            });
                        });
                    }
                },
            );
        } else if let Some(video) = current.video.take() {
            let clock = player.clone();
            key(video.id, move || {
                PublisherFrame(clock.clone(), video.clone(), window, palette)
            });
        } else if current.mime == "audio/ogg" {
            if !failed {
                Listening(palette);
            }
        } else {
            VideoFrame(player.clone(), current.rotation, window);
        }
        let next = playback.next;
        LaunchedEffect(
            (current.id, next.as_ref().map(|part| part.id), intent),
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
                }
                match intent {
                    BroadcastIntent::Play if !player.play_when_ready() && !failed => player.play(),
                    BroadcastIntent::Pause if player.play_when_ready() => player.pause(),
                    _ => {}
                }
            },
        );
    }
}
