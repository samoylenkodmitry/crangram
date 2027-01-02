// Video player modal, persistent cross-chat audio bar and inline looping GIFs.

#[cfg(feature = "video")]
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::Duration;

mod image_gif;
mod round_video;
#[cfg(feature = "video")]
mod sponsorship;
use coroflow::{Dispatchers, with_context};
use crangram_client::{
    AudioStepTrigger,
    model::{ChatId, SharedBytes},
    storage::{animation_mime, load_cached_message_media},
};
use cranpose::{
    AsyncImage, DisposableEffect, LaunchedEffect,
    prelude::{
        Alignment, Box, BoxSpec, CollectEvents, Color, Column, ColumnSpec, ContentScale,
        GraphicsLayer, ImageRequest, LinearArrangement, Modifier, Row, RowSpec, Text,
        TextWithOptions, VerticalAlignment, composable, mutableStateOf, rememberKeyed,
        rememberMutableStateOf, window_insets,
    },
    text::FontWeight,
    widgets::{DialogSpec, FlowRow, FlowSpec},
};
#[cfg(feature = "video")]
use cranpose::{
    PlayerDisplayMode,
    prelude::{
        AudioPlayerBar, AudioPlayerSpec, Brush, Canvas, ContentFrame, Key, KeyEventType,
        MediaPlayback, PlayMedia, PlayMediaAt, PlaybackNotice, Stroke, StrokeCap,
        UnhandledKeyEvents, VideoPlayer, VideoPlayerSpec, rememberMuteButtonState,
        rememberPlayPauseButtonState, rememberPlaybackSpeedState, rememberPlaybackStatus,
        rememberPlaybackTimeline, rememberPlayer, rememberPlayerWith,
    },
    rememberPictureInPictureButtonState, request_player_display_mode,
};
use cranpose_coroflow::{Handle, StateFlowCollect};
#[cfg(feature = "video")]
use cranpose_services::{
    AudioRole, MediaItem, Player, PlayerEvent, PlayerState, TrackSelectionParameters, TrackType,
    rememberPlayerError, rememberPlayerEvents, rememberPlayerState,
};
use cranpose_services::{
    MediaArtwork, MediaCommand, MediaMetadata, acquire_background_work, rememberMediaCommands,
    set_media_metadata,
};
pub(crate) use round_video::{InlineRoundVideoSurface, NOTE_SIZE, RoundVideoHost};

#[cfg(feature = "video")]
use crate::presentation::{VideoCursor, VideoQualityChoice};
#[cfg(not(feature = "video"))]
use crate::{icons::VectorIcon, widgets::format_duration};
use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton, VectorIconButtonWithModifier},
    motion::{Entrance, entering},
    presentation::{
        ActiveAudio, ActiveRoundVideo, ActiveVideo, AudioTransport, MediaPlayerViewModel,
        VideoDisplayMode, VideoRotation,
    },
    switch_row::{InlineSwitch, SwitchLabel},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, content_image_key, single_line_options},
};

// PlayMedia compares the identity of the byte source. A redraw must keep the current item.
#[cfg(feature = "video")]
#[composable]
fn rememberStreamItem(stream: &crangram_client::MediaStream, mime: &str) -> MediaItem {
    rememberKeyed((stream.clone(), mime.to_owned()), |(stream, mime)| {
        MediaItem::from_source(stream.clone(), mime)
    })
}

#[composable]
pub(crate) fn PaidAlbumVideo(
    key: crangram_client::PaidItem,
    video: crangram_client::PaidVideo,
    vm: Handle<crate::presentation::ChatViewModel>,
    palette: CrangramPalette,
    bounds: Modifier,
) {
    #[cfg(feature = "video")]
    {
        let stream = rememberKeyed((key, video.size), |(item, size)| {
            crangram_client::MediaStream::new(item.chat, item.message_id, *size)
        });
        let media = rememberStreamItem(&stream, &video.mime_type);
        LaunchedEffect(stream.clone(), async move |_| {
            vm.get().on_paid_video(key, stream);
        });
        let player = rememberPlayer();
        PlayMedia(player.clone(), media, MediaPlayback::Once);
        VideoPlayer(
            player,
            bounds.test_tag("paid-video-player"),
            VideoPlayerSpec::new("Album".to_owned()).with_scrub_preview(true),
            || {},
            || {},
        );
        let _ = palette;
    }
    #[cfg(not(feature = "video"))]
    {
        let _ = (key, video, vm);
        Text(
            "Video playback unavailable",
            bounds,
            text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
        );
    }
}

fn build_audio_metadata(audio: &ActiveAudio, artwork: MediaArtwork) -> MediaMetadata {
    let mut metadata = MediaMetadata::titled(&audio.title).artwork(artwork);
    if let Some(artist) = audio.performer.as_deref() {
        metadata = metadata.artist(artist);
    }
    if let Some(duration) = seconds(audio.duration_secs) {
        metadata = metadata.duration(duration);
    }
    metadata
}

fn read_stream_prefix(stream: &crangram_client::MediaStream) -> Vec<u8> {
    if let Some(cached) = load_cached_message_media(stream.chat(), stream.message_id()) {
        let len = cached
            .as_slice()
            .len()
            .min(crate::audio_artwork::ARTWORK_PROBE_BYTES);
        return cached.as_slice()[..len].to_vec();
    }
    let target = usize::try_from(stream.size())
        .unwrap_or(crate::audio_artwork::ARTWORK_PROBE_BYTES)
        .min(crate::audio_artwork::ARTWORK_PROBE_BYTES);
    let mut buf = vec![0u8; target];
    let mut offset = 0usize;
    while offset < target {
        match stream.read_at(
            offset as u64,
            &mut buf[offset..],
            Duration::from_millis(500),
        ) {
            Ok(0) | Err(_) => break,
            Ok(read) => offset += read,
        }
    }
    buf.truncate(offset);
    buf
}

#[composable]
pub(crate) fn GlobalAudioBar(media_vm: Handle<MediaPlayerViewModel>, palette: CrangramPalette) {
    let state = media_vm.get().state().collectAsStateWithLifecycle().get();
    if state.audio_queue_open {
        crate::audio_queue_sheet::AudioQueueSheet(state.audio_queue, media_vm, palette);
    }
    let Some(audio) = state.active_audio else {
        return;
    };
    if let AudioTransport::Interrupted(position) = audio.transport {
        if !media_vm
            .get()
            .call_audio()
            .collectAsStateWithLifecycle()
            .get()
        {
            let elapsed = crate::widgets::format_duration(position.as_secs() as u32);
            Row(
                audio_bar_modifier(&audio, media_vm, palette),
                RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let source = audio.stream.clone();
                    PillButton(
                        format!("Resume at {elapsed}"),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("resume-interrupted-audio")
                            .content_description(format!("Resume {} at {elapsed}", audio.title)),
                        move || media_vm.get().on_resume_audio(&source),
                    );
                    AudioBarActions(media_vm, palette);
                },
            );
        }
        return;
    }
    let embedded_artwork = rememberKeyed(audio.stream.clone(), |_| {
        mutableStateOf(None::<MediaArtwork>)
    });
    let probe_audio = audio.clone();
    LaunchedEffect(audio.stream.clone(), async move |_| {
        let fallback =
            build_audio_metadata(&probe_audio, crate::audio_artwork::default_audio_artwork());
        set_media_metadata(fallback);
        let stream = probe_audio.stream.clone();
        let extracted = with_context(&Dispatchers::io(), async move {
            let prefix = read_stream_prefix(&stream);
            crate::audio_artwork::extract_embedded_artwork(&prefix)
        })
        .await;
        if let Ok(Some(art)) = extracted {
            embedded_artwork.set(Some(art.clone()));
            set_media_metadata(build_audio_metadata(&probe_audio, art));
        }
    });
    CollectEvents(rememberMediaCommands(), (), move |cmd| match cmd {
        MediaCommand::Next => media_vm.get().on_audio_next(AudioStepTrigger::Manual),
        MediaCommand::Previous => media_vm.get().on_audio_previous(),
        MediaCommand::Stop => media_vm.get().on_close_audio(),
        // The primary Cranpose player already applies transport commands to the active item.
        MediaCommand::TogglePlayPause
        | MediaCommand::Play
        | MediaCommand::Pause
        | MediaCommand::SeekTo(_) => {}
    });
    DisposableEffect((), |scope| {
        let lease = acquire_background_work("CranGram audio");
        scope.on_dispose(move || drop(lease))
    });
    GlobalAudioBarContent(
        audio,
        state.audio_toggle_nonce,
        embedded_artwork.get(),
        media_vm,
        palette,
    );
}

#[cfg(feature = "video")]
#[composable]
fn GlobalAudioBarContent(
    audio: ActiveAudio,
    toggle_nonce: u64,
    embedded_artwork: Option<MediaArtwork>,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let player = rememberPlayer();
    let duration = seconds(audio.duration_secs);
    let initial_metadata =
        build_audio_metadata(&audio, crate::audio_artwork::default_audio_artwork());
    let item = rememberStreamItem(&audio.stream, &audio.mime_type).with_metadata(initial_metadata);
    ObserveAudioTransport(player.clone(), &audio, &item, media_vm);
    PlayMediaAt(
        player.clone(),
        item,
        MediaPlayback::Once,
        audio.start_position,
    );
    let observed = player.clone();
    let source = audio.stream.clone();
    DisposableEffect((player.id(), source.clone()), move |scope| {
        scope.on_dispose(move || {
            if observed.playback_state() != PlayerState::Ended {
                media_vm
                    .get()
                    .on_audio_interrupted(&source, observed.current_position());
            }
        })
    });
    let play_pause = rememberPlayPauseButtonState(&player);
    let playback_state = rememberPlayerState(&player).value();
    // Re-publish embedded artwork once the player opens so PlayMedia's initial fallback
    // metadata can never overwrite an earlier off-thread ID3/MP4/FLAC cover extraction.
    let meta_audio = audio.clone();
    LaunchedEffect(
        (
            audio.stream.clone(),
            playback_state,
            embedded_artwork.is_some(),
        ),
        async move |_| {
            if let Some(art) = embedded_artwork {
                set_media_metadata(build_audio_metadata(&meta_audio, art));
            }
        },
    );
    LaunchedEffect((audio.stream.clone(), toggle_nonce), async move |_| {
        if toggle_nonce > 0 {
            play_pause.on_click();
        }
    });
    Column(
        audio_bar_modifier(&audio, media_vm, palette),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let retry_source = audio.stream.clone();
            AudioPlayerBar(
                player.clone(),
                Modifier::empty(),
                AudioPlayerSpec {
                    title: audio.title.clone(),
                    artist: audio.performer.clone(),
                    stated_duration: duration,
                },
                move || {
                    if matches!(audio.transport, AudioTransport::Failed(_)) {
                        let source = retry_source.clone();
                        VectorIconButtonWithModifier(
                            IconKind::Refresh,
                            IconButtonSpec::compact(Color::TRANSPARENT, palette.accent_text, 30.0),
                            Modifier::empty()
                                .test_tag("audio-retry")
                                .content_description("Retry audio"),
                            move || media_vm.get().on_retry_audio(&source),
                        );
                    }
                    AudioBarActions(media_vm, palette);
                },
            );
        },
    );
}

#[cfg(feature = "video")]
#[composable]
fn ObserveAudioTransport(
    player: Player,
    audio: &ActiveAudio,
    item: &MediaItem,
    media_vm: Handle<MediaPlayerViewModel>,
) {
    let stream = audio.stream.clone();
    let source = item.source.clone();
    let events = rememberPlayerEvents(&player);
    // The same player serves consecutive tracks. An old Ended snapshot must never
    // advance a new source, including a replay of the same Telegram message.
    CollectEvents(events, (player.id(), stream.clone()), move |event| {
        if !matches!(
            event,
            PlayerEvent::PlaybackStateChanged(_)
                | PlayerEvent::IsPlayingChanged(_)
                | PlayerEvent::PlayWhenReadyChanged(_)
                | PlayerEvent::Error(_)
        ) || player.current_media_item().and_then(|it| it.source) != source
        {
            return;
        }
        let state = player.playback_state();
        if state == PlayerState::Ended {
            if matches!(event, PlayerEvent::PlaybackStateChanged(PlayerState::Ended)) {
                media_vm.get().on_audio_ended(&stream);
            }
            return;
        }
        let transport = if player.player_error().is_some() {
            AudioTransport::Failed(player.current_position())
        } else if player.is_playing() {
            AudioTransport::Playing
        } else if player.play_when_ready() {
            AudioTransport::Loading
        } else {
            AudioTransport::Paused
        };
        media_vm.get().on_audio_transport(&stream, transport);
    });
}

fn audio_bar_modifier(
    audio: &ActiveAudio,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) -> Modifier {
    let chat = audio.stream.chat();
    let message_id = audio.stream.message_id();
    crate::glass::floating_bar(entering(Modifier::empty(), Entrance::Piece(0)), palette)
        .test_tag("global-audio-bar")
        .content_description(format!("Show {} in chat", audio.title))
        .clickable(move |_| media_vm.get().on_open_audio_source(chat, message_id))
}

#[composable]
fn AudioBarActions(media_vm: Handle<MediaPlayerViewModel>, palette: CrangramPalette) {
    let spec = IconButtonSpec::compact(Color::TRANSPARENT, palette.text_secondary, 30.0);
    crate::media_route_controls::MediaRouteControl(
        crate::media_route_controls::RouteControlSurface::AudioBar,
        palette,
    );
    VectorIconButtonWithModifier(
        IconKind::Menu,
        spec,
        Modifier::empty()
            .test_tag("audio-bar-queue-btn")
            .content_description("Open audio queue"),
        move || media_vm.get().on_audio_queue_panel(true),
    );
    VectorIconButtonWithModifier(
        IconKind::Close,
        spec,
        Modifier::empty()
            .content_description("Close audio player")
            .test_tag("close-audio-player"),
        move || media_vm.get().on_close_audio(),
    );
}

pub(crate) fn seconds(whole: i32) -> Option<Duration> {
    u64::try_from(whole).ok().map(Duration::from_secs)
}

#[cfg(not(feature = "video"))]
#[composable]
fn GlobalAudioBarContent(
    audio: ActiveAudio,
    _toggle_nonce: u64,
    _embedded_artwork: Option<MediaArtwork>,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let bar = audio_bar_modifier(&audio, media_vm, palette);
    let display = match audio.performer.as_deref() {
        Some(artist) => format!("{} — {artist}", audio.title),
        None => audio.title,
    };
    let dur = format_duration(audio.duration_secs.max(0) as u32);
    Column(bar, ColumnSpec::new(), move || {
        let display_row = display.clone();
        let dur_row = dur.clone();
        Row(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(12.0, 6.0),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                VectorIcon(IconKind::Speaker, palette.accent, 18.0);
                TextWithOptions(
                    format!("{display_row} · {dur_row}"),
                    Modifier::empty()
                        .weight(1.0)
                        .test_tag("global-audio-bar-title"),
                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    single_line_options(),
                );
                AudioBarActions(media_vm, palette);
            },
        );
    });
}

// The dark ground covers the window. The controls keep clear of the bars of the system.
fn player_background() -> Modifier {
    let insets = window_insets().safe_area;
    Modifier::empty()
        .fill_max_size()
        .background(Color::from_rgba_u8(0x06, 0x0A, 0x0F, 0xF5))
        .test_tag("video-player-modal")
        .padding_each(insets.left, insets.top, insets.right, insets.bottom)
        .padding(16.0)
}

// The display mode changes the surface. Only a new file may replace the media item.
#[derive(Clone, PartialEq)]
struct VideoPlayback {
    #[cfg(feature = "video")]
    player: cranpose_services::Player,
}

#[cfg(feature = "video")]
#[composable]
fn rememberVideoPlayback(
    video: &ActiveVideo,
    captions_enabled: bool,
    media_vm: Handle<MediaPlayerViewModel>,
) -> VideoPlayback {
    let player = cranpose::prelude::key(video.animation.is_some(), || {
        if video.animation.is_some() {
            rememberPlayerWith(|builder| builder.with_audio_role(AudioRole::Muted))
        } else {
            rememberPlayer()
        }
    });
    let item = rememberStreamItem(&video.stream, &video.mime_type);
    if video.animation.is_some() {
        PlayMediaAt(
            player.clone(),
            item,
            MediaPlayback::Loop,
            video.cursor.position,
        );
    } else {
        let handle = player.clone();
        let stream = video.stream.clone();
        let duration = video.duration_secs;
        let cursor = video.cursor;
        DisposableEffect((player.id(), stream.clone()), move |scope| {
            // A prepared Cranpose player opens a replacement immediately.
            let needs_prepare = handle.playback_state() == PlayerState::Idle;
            handle.set_media_items(vec![item], 0, cursor.position);
            if needs_prepare {
                handle.prepare();
            }
            if cursor.playing {
                handle.play();
            } else {
                handle.pause();
            }
            scope.on_dispose(move || {
                let position = if handle.playback_state() == PlayerState::Ended {
                    Duration::ZERO
                } else {
                    handle.current_position()
                };
                media_vm
                    .get()
                    .on_video_position(&stream, duration, position);
            })
        });
    }
    if video.automatic_quality && video.animation.is_none() {
        AutomaticVideoQuality(video, &player, media_vm);
    }
    let track_player = player.clone();
    LaunchedEffect((player.id(), captions_enabled), async move |_| {
        apply_video_track_preferences(&track_player, captions_enabled);
    });
    VideoPlayback { player }
}

#[cfg(feature = "video")]
fn video_cursor(player: &cranpose_services::Player) -> VideoCursor {
    VideoCursor {
        position: player.current_position(),
        playing: player.play_when_ready(),
    }
}

#[cfg(feature = "video")]
#[composable]
fn AutomaticVideoQuality(
    video: &ActiveVideo,
    player: &cranpose_services::Player,
    media_vm: Handle<MediaPlayerViewModel>,
) {
    let stream = &video.stream;
    let choices = stream.video_qualities().collectAsStateWithLifecycle().get();
    if choices.len() < 2 {
        return;
    }
    let rate = stream.video_bandwidth().collectAsStateWithLifecycle().get();
    let Some(rate) = rate else { return };
    let state = rememberPlayerState(player).value();
    let speed = rememberPlaybackSpeedState(player).playback_speed();
    let paused = rememberPlayPauseButtonState(player).show_play();
    if paused || !matches!(state, PlayerState::Ready | PlayerState::Buffering) {
        return;
    }
    let Some(duration) = player.duration().or_else(|| seconds(video.duration_secs)) else {
        return;
    };
    if duration.is_zero() || player.buffered_position() >= duration {
        return;
    }
    let Ok(play_time) = Duration::try_from_secs_f64(duration.as_secs_f64() / f64::from(speed))
    else {
        return;
    };
    let Some(choice) = crangram_client::VideoQuality::for_bandwidth(
        &choices,
        play_time,
        rate,
        &player.track_selection_parameters(),
    ) else {
        return;
    };
    if stream.video_quality().unwrap_or(choices[0]) == choice {
        return;
    }
    let source = stream.clone();
    let handle = player.clone();
    LaunchedEffect((source.clone(), choice, rate), async move |_| {
        let cursor = video_cursor(&handle);
        if cursor.playing
            && matches!(
                handle.playback_state(),
                PlayerState::Ready | PlayerState::Buffering
            )
            && handle.buffered_position() < duration
            && source.video_bandwidth().value() == Some(rate)
        {
            media_vm
                .get()
                .on_video_quality(&source, VideoQualityChoice::Measured(choice), cursor);
        }
    });
}

#[composable]
pub(crate) fn VideoPlayerSlot(media_vm: Handle<MediaPlayerViewModel>, palette: CrangramPalette) {
    let state = media_vm.get().state().collectAsStateWithLifecycle().get();
    let Some(video) = state.active_video else {
        return;
    };
    if let Some(source) = &video.animation {
        if matches!(source, GifSource::Loading) {
            let request = video.stream.clone();
            LaunchedEffect(request.clone(), async move |_| {
                let file = image_gif::cached(request.chat(), request.message_id()).await;
                media_vm.get().on_animation_loaded(&request, file);
            });
        }
        if matches!(source, GifSource::Loading | GifSource::Missing)
            || video.mime_type.eq_ignore_ascii_case("image/gif")
        {
            image_gif::Viewer(video, media_vm, palette);
            return;
        }
    }
    let rotation = state.video_rotation;
    let captions_enabled = state.video_captions_enabled;
    #[cfg(feature = "video")]
    let playback = rememberVideoPlayback(&video, captions_enabled, media_vm);
    #[cfg(not(feature = "video"))]
    let playback = VideoPlayback {};
    let want_pip = state.video_display_mode == VideoDisplayMode::PictureInPicture;

    #[cfg(feature = "video")]
    let system_pip_active = {
        let pip_btn = rememberPictureInPictureButtonState();
        let os_pip = pip_btn.is_in_picture_in_picture();
        let os_supported = pip_btn.is_enabled();
        let prev_os_pip = rememberMutableStateOf(|| false);
        LaunchedEffect((want_pip, os_pip, os_supported), async move |_| {
            let was_os_pip = prev_os_pip.get_non_reactive();
            if was_os_pip && !os_pip && want_pip {
                media_vm.get().on_expand_video_from_pip();
            } else if os_supported && want_pip && !os_pip {
                drop(request_player_display_mode(
                    PlayerDisplayMode::PictureInPicture,
                ));
            } else if os_supported && !want_pip && os_pip {
                drop(request_player_display_mode(PlayerDisplayMode::Normal));
            }
            prev_os_pip.set(os_pip);
        });
        DisposableEffect((), |scope| {
            scope.on_dispose(|| {
                if cranpose::player_display_mode() == PlayerDisplayMode::PictureInPicture {
                    drop(request_player_display_mode(PlayerDisplayMode::Normal));
                }
            })
        });
        os_supported && os_pip
    };
    #[cfg(not(feature = "video"))]
    let system_pip_active = false;

    let pip_surface = if system_pip_active {
        PipHostSurface::SystemWindow
    } else {
        PipHostSurface::InAppOverlay
    };

    #[cfg(feature = "video")]
    sponsorship::Session(
        &playback.player,
        &video,
        want_pip || system_pip_active,
        media_vm,
    );
    if want_pip {
        VideoPipMiniPlayer(video, rotation, playback, pip_surface, media_vm, palette);
        return;
    }
    crate::glass::GlassDialog(
        DialogSpec::default().with_window_insets(false),
        move |_| media_vm.get().on_close_video(),
        move || {
            VideoPlayerModalBody(
                video.clone(),
                rotation,
                captions_enabled,
                playback.clone(),
                media_vm,
                palette,
            );
        },
    );
}

#[cfg(feature = "video")]
fn apply_video_track_preferences(player: &cranpose_services::Player, captions_enabled: bool) {
    let mut params = TrackSelectionParameters::default();
    params = if captions_enabled {
        params.with_enabled_type(TrackType::Text)
    } else {
        params.with_disabled_type(TrackType::Text)
    };
    player.set_track_selection_parameters(params);
}

#[cfg(feature = "video")]
#[composable]
fn VideoPlayerModalBody(
    video: ActiveVideo,
    rotation: VideoRotation,
    captions_enabled: bool,
    playback: VideoPlayback,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let player = playback.player;
    UnhandledKeyEvents(move |event| {
        let closes = event.type_() == KeyEventType::KeyDown && event.key() == Key::Escape;
        if closes {
            media_vm.get().on_close_video();
        }
        closes
    });
    let (chat, message_id) = (video.stream.chat(), video.stream.message_id());
    let ordinary_video = video.animation.is_none();
    let spec = VideoPlayerSpec {
        stated_duration: seconds(video.duration_secs),
        ..VideoPlayerSpec::new(video.title.clone()).with_scrub_preview(ordinary_video)
    };
    let angle = rotation.degrees();
    Box(player_background(), BoxSpec::new(), move || {
        let player_inner = player.clone();
        let thumb = video.thumb_bytes.clone();
        let title = video.title.clone();
        let quality_stream = video.stream.clone();
        let automatic = video.automatic_quality;
        let spec_inner = spec.clone();
        Column(
            Modifier::empty().fill_max_size(),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
            move || {
                let player_view = player_inner.clone();
                let thumb_view = thumb.clone();
                let title_view = title.clone();
                let spec_view = spec_inner.clone();
                Box(
                    Modifier::empty().fill_max_width().weight(1.0),
                    BoxSpec::new(),
                    move || {
                        let thumb_view = thumb_view.clone();
                        let title_view = title_view.clone();
                        let player_view = player_view.clone();
                        let spec_view = spec_view.clone();
                        Box(
                            Modifier::empty().fill_max_size().graphics_layer(move || {
                                GraphicsLayer {
                                    rotation_z: angle,
                                    ..Default::default()
                                }
                            }),
                            BoxSpec::new(),
                            move || {
                                let thumb_shutter = thumb_view.clone();
                                let title_shutter = title_view.clone();
                                VideoPlayer(
                                    player_view.clone(),
                                    Modifier::empty().fill_max_size(),
                                    spec_view.clone(),
                                    move || {
                                        ThumbShutter(
                                            chat,
                                            message_id,
                                            thumb_shutter.clone(),
                                            title_shutter.clone(),
                                            ContentScale::Fit,
                                        );
                                    },
                                    move || VideoActions(chat, message_id, media_vm, palette),
                                );
                            },
                        );
                        if ordinary_video {
                            sponsorship::Overlay(chat, media_vm, palette);
                        }
                    },
                );
                let quality_player = player_inner.clone();
                let stream = quality_stream.clone();
                VideoControlsBar(
                    move || {
                        VideoQualityMenu(
                            stream.clone(),
                            automatic,
                            quality_player.clone(),
                            media_vm,
                            palette,
                        );
                        VideoTimeLink(chat, message_id, quality_player.clone(), media_vm);
                    },
                    rotation,
                    captions_enabled,
                    media_vm,
                    palette,
                );
            },
        );
    });
}

#[cfg(feature = "video")]
#[composable]
fn VideoTimeLink(
    chat: ChatId,
    message_id: i64,
    player: cranpose_services::Player,
    media_vm: Handle<MediaPlayerViewModel>,
) {
    let actions = media_vm
        .get()
        .save_actions()
        .collectAsStateWithLifecycle()
        .get();
    if actions.time_link != Some((chat, message_id)) {
        return;
    }
    let copied = rememberKeyed((chat, message_id), |_| mutableStateOf(None::<u32>));
    let label = copied.get().map_or_else(
        || "Copy link at current time".to_owned(),
        |seconds| format!("Copied at {}", crate::widgets::format_duration(seconds)),
    );
    PillButton(
        label,
        Color::from_rgba_u8(255, 255, 255, 28),
        Color::from_rgb_u8(245, 248, 252),
        Modifier::empty().test_tag("video-copy-time"),
        move || {
            let at = player.current_position();
            if let Some(link) = media_vm.get().video_link(chat, message_id, at) {
                cranpose::clipboard_session::clipboard_write_text(&link);
                copied.set(u32::try_from(at.as_secs()).ok());
            }
        },
    );
}

#[cfg(feature = "video")]
#[composable]
fn RetryVideo(
    stream: &crangram_client::MediaStream,
    player: &Player,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let source = stream.clone();
    let handle = player.clone();
    PillButton(
        "Retry video".to_owned(),
        palette.accent,
        palette.text_on_accent,
        Modifier::empty().test_tag("video-retry"),
        move || {
            if handle.player_error().is_some() {
                media_vm.get().on_video_quality(
                    &source,
                    VideoQualityChoice::Retry,
                    video_cursor(&handle),
                );
            }
        },
    );
}

#[cfg(feature = "video")]
#[composable]
fn VideoQualityMenu(
    stream: crangram_client::MediaStream,
    automatic: bool,
    player: cranpose_services::Player,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let failed = rememberPlayerError(&player).read(Option::is_some);
    if failed {
        RetryVideo(&stream, &player, media_vm, palette);
    }
    let choices = stream.video_qualities().collectAsStateWithLifecycle().get();
    let Some(&original) = choices.first() else {
        return;
    };
    let active = stream.video_quality().unwrap_or(original);
    let expanded = rememberMutableStateOf(|| false);
    let pill = Color::from_rgba_u8(255, 255, 255, 28);
    let fg = Color::from_rgb_u8(245, 248, 252);
    if !expanded.get() {
        if failed && active != original {
            let source = stream.clone();
            let handle = player.clone();
            PillButton(
                format!("Try original · {}p", original.pixels),
                pill,
                fg,
                Modifier::empty().test_tag("video-retry-original"),
                move || {
                    if handle.player_error().is_some() {
                        media_vm.get().on_video_quality(
                            &source,
                            VideoQualityChoice::Fixed(original),
                            video_cursor(&handle),
                        );
                    }
                },
            );
        }
        PillButton(
            if automatic {
                format!("Auto · {}p", active.pixels)
            } else {
                format!("Quality: {}p", active.pixels)
            },
            pill,
            fg,
            Modifier::empty().test_tag("video-quality-btn"),
            move || expanded.set(true),
        );
        return;
    }
    let source = stream.clone();
    let handle = player.clone();
    PillButton(
        "Auto".into(),
        if automatic { palette.accent } else { pill },
        fg,
        Modifier::empty()
            .test_tag("video-quality-auto")
            .semantics(move |s| s.selected = Some(automatic)),
        move || {
            expanded.set(false);
            media_vm.get().on_video_quality(
                &source,
                VideoQualityChoice::Automatic,
                video_cursor(&handle),
            );
        },
    );
    for (index, choice) in choices.iter().copied().enumerate() {
        let source = stream.clone();
        let handle = player.clone();
        let selected = !automatic && active == choice;
        let label = if index == 0 {
            format!("Original · {}p", choice.pixels)
        } else {
            format!("{}p", choice.pixels)
        };
        PillButton(
            label,
            if selected { palette.accent } else { pill },
            fg,
            Modifier::empty()
                .test_tag(format!("video-quality-{}", choice.pixels))
                .semantics(move |s| s.selected = Some(selected)),
            move || {
                expanded.set(false);
                if !selected {
                    media_vm.get().on_video_quality(
                        &source,
                        VideoQualityChoice::Fixed(choice),
                        video_cursor(&handle),
                    );
                }
            },
        );
    }
}

#[composable]
fn VideoControlsBar(
    quality: impl Fn() + 'static,
    rotation: VideoRotation,
    captions_enabled: bool,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let dark_pill = Color::from_rgba_u8(255, 255, 255, 28);
    let active_pill = palette.accent;
    let light_fg = Color::from_rgb_u8(245, 248, 252);
    FlowRow(
        Modifier::empty()
            .fill_max_width()
            .test_tag("video-controls-bar"),
        FlowSpec::new()
            .main_axis_spacing(8.0)
            .cross_axis_spacing(6.0),
        move || {
            PillButton(
                format!("Rotate {}", rotation.label()),
                if rotation == VideoRotation::Deg0 {
                    dark_pill
                } else {
                    active_pill
                },
                light_fg,
                Modifier::empty().test_tag("video-rotate-btn"),
                move || media_vm.get().on_rotate_video(),
            );
            InlineSwitch(
                SwitchLabel::new("Captions", "video-captions-btn"),
                captions_enabled,
                light_fg,
                move |_| media_vm.get().on_toggle_video_captions(),
            );
            quality();
            PillButton(
                "PiP".to_owned(),
                dark_pill,
                light_fg,
                Modifier::empty().test_tag("video-pip-btn"),
                move || media_vm.get().on_toggle_video_pip(),
            );
            crate::media_route_controls::MediaRouteControl(
                crate::media_route_controls::RouteControlSurface::VideoOverlay,
                palette,
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PipHostSurface {
    InAppOverlay,
    SystemWindow,
}

#[composable]
fn VideoPipMiniPlayer(
    video: ActiveVideo,
    rotation: VideoRotation,
    playback: VideoPlayback,
    system_pip: PipHostSurface,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let insets = window_insets().safe_area;
    let chat = video.stream.chat();
    let message_id = video.stream.message_id();
    let title = video.title;
    let thumb = video.thumb_bytes;
    let angle = rotation.degrees();

    #[cfg(feature = "video")]
    let (pip_player, pip_stream) = (playback.player, video.stream);
    #[cfg(not(feature = "video"))]
    let _ = playback;

    let is_system_pip = system_pip == PipHostSurface::SystemWindow;
    Box(
        if is_system_pip {
            Modifier::empty()
                .fill_max_size()
                .background(Color::from_rgba_u8(6, 10, 15, 255))
                .test_tag("video-system-pip-surface")
        } else {
            Modifier::empty().fill_max_size().padding_each(
                insets.left + 12.0,
                insets.top + 12.0,
                insets.right + 12.0,
                insets.bottom + 72.0,
            )
        },
        BoxSpec::new().content_alignment(if is_system_pip {
            Alignment::CENTER
        } else {
            Alignment::BOTTOM_END
        }),
        move || {
            let title_card = title.clone();
            let thumb_card = thumb.clone();
            #[cfg(feature = "video")]
            let (player_card, stream_card) = (pip_player.clone(), pip_stream.clone());
            Column(
                if is_system_pip {
                    Modifier::empty()
                        .fill_max_size()
                        .test_tag("video-pip-overlay")
                        .padding(6.0)
                } else {
                    crate::glass::panel(
                        Modifier::empty().width(248.0).test_tag("video-pip-overlay"),
                        16.0,
                        Color::from_rgba_u8(12, 18, 28, 232),
                    )
                    .padding(8.0)
                },
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    let thumb_frame = thumb_card.clone();
                    let title_frame = title_card.clone();
                    #[cfg(feature = "video")]
                    let player_frame = player_card.clone();
                    Box(
                        if is_system_pip {
                            Modifier::empty()
                                .fill_max_width()
                                .weight(1.0)
                                .clip_to_bounds()
                                .graphics_layer(move || GraphicsLayer {
                                    rotation_z: angle,
                                    ..Default::default()
                                })
                        } else {
                            Modifier::empty()
                                .fill_max_width()
                                .height(132.0)
                                .clip_to_bounds()
                                .graphics_layer(move || GraphicsLayer {
                                    rotation_z: angle,
                                    ..Default::default()
                                })
                        },
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            #[cfg(feature = "video")]
                            {
                                let thumb_shutter = thumb_frame.clone();
                                let title_shutter = title_frame.clone();
                                ContentFrame(
                                    player_frame.clone(),
                                    Modifier::empty().fill_max_size(),
                                    ContentScale::Fit,
                                    move || {
                                        ThumbShutter(
                                            chat,
                                            message_id,
                                            thumb_shutter.clone(),
                                            title_shutter.clone(),
                                            ContentScale::Fit,
                                        );
                                    },
                                );
                            }
                            #[cfg(not(feature = "video"))]
                            ThumbShutter(
                                chat,
                                message_id,
                                thumb_frame.clone(),
                                title_frame.clone(),
                                ContentScale::Fit,
                            );
                        },
                    );
                    #[cfg(feature = "video")]
                    if !is_system_pip && rememberPlayerError(&player_card).read(Option::is_some) {
                        RetryVideo(&stream_card, &player_card, media_vm, palette);
                    }
                    let title_bar = title_card.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            TextWithOptions(
                                title_bar.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(
                                    12.0,
                                    FontWeight::SEMI_BOLD,
                                    Color::from_rgb_u8(240, 244, 248),
                                ),
                                single_line_options(),
                            );
                            PillButton(
                                "Expand".to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                Modifier::empty().test_tag("video-pip-expand-btn"),
                                move || media_vm.get().on_expand_video_from_pip(),
                            );
                            PillButton(
                                "Close".to_owned(),
                                Color::from_rgba_u8(255, 255, 255, 28),
                                Color::from_rgb_u8(245, 248, 252),
                                Modifier::empty().test_tag("video-pip-close-btn"),
                                move || media_vm.get().on_close_video(),
                            );
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn VideoActions(
    chat: ChatId,
    message_id: i64,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let actions = media_vm
        .get()
        .save_actions()
        .collectAsStateWithLifecycle()
        .get();
    if actions.video == Some((chat, message_id)) {
        PillButton(
            "Save".to_string(),
            palette.accent,
            palette.text_on_accent,
            Modifier::empty().test_tag("video-player-save"),
            move || media_vm.get().on_export_media(chat, message_id),
        );
    }
    VectorIconButton(
        IconKind::Close,
        IconButtonSpec::round(
            Color::from_rgba_u8(255, 255, 255, 34),
            Color::from_rgb_u8(245, 248, 252),
            36.0,
        ),
        move || media_vm.get().on_close_video(),
    );
}

#[cfg(not(feature = "video"))]
#[composable]
fn VideoPlayerModalBody(
    video: ActiveVideo,
    rotation: VideoRotation,
    captions_enabled: bool,
    _playback: VideoPlayback,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let chat = video.stream.chat();
    let message_id = video.stream.message_id();
    let title = video.title;
    let thumb = video.thumb_bytes;
    let angle = rotation.degrees();
    Column(
        player_background(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
        move || {
            let title_hdr = title.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    TextWithOptions(
                        title_hdr.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(
                            15.0,
                            FontWeight::SEMI_BOLD,
                            Color::from_rgb_u8(240, 244, 248),
                        ),
                        single_line_options(),
                    );
                    VideoActions(chat, message_id, media_vm, palette);
                },
            );
            let thumb_box = thumb.clone();
            let title_box = title.clone();
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .graphics_layer(move || GraphicsLayer {
                        rotation_z: angle,
                        ..Default::default()
                    }),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    ThumbShutter(
                        chat,
                        message_id,
                        thumb_box.clone(),
                        title_box.clone(),
                        ContentScale::Fit,
                    );
                },
            );
            VideoControlsBar(|| {}, rotation, captions_enabled, media_vm, palette);
            Text(
                "Video playback is unavailable on this build.",
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, Color::from_rgb_u8(200, 210, 220)),
            );
        },
    );
}

pub(crate) use crate::presentation::GifSource;

pub(crate) fn gif_can_stream(data: &crate::media_cards::VideoViewData) -> bool {
    data.is_gif
        && cfg!(feature = "video")
        && !data.chat.is_secret()
        && crangram_client::storage::gif_supports_ranges(&data.mime_type, data.size_bytes)
}

#[composable]
pub(crate) fn rememberGifSource(
    data: &crate::media_cards::VideoViewData,
) -> cranpose::prelude::MutableState<GifSource> {
    let identity = (
        data.chat,
        data.message_id,
        data.size_bytes,
        data.mime_type.clone(),
        data.file_name.clone(),
    );
    rememberKeyed(identity, |_| mutableStateOf(GifSource::Loading))
}

#[composable]
pub(crate) fn InlineGifSurface(
    data: crate::media_cards::VideoViewData,
    clip: cranpose::prelude::MutableState<GifSource>,
    has_parts: bool,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let can_stream = gif_can_stream(&data);
    let crate::media_cards::VideoViewData {
        chat,
        message_id,
        file_name,
        thumb_bytes,
        ..
    } = data;
    let size = data.size_bytes;
    // A progress row can disappear before the message reports a completed file.
    // Keep a running MP4 reader through that transition. An image waits for all its bytes.
    let identity = (
        chat,
        message_id,
        size,
        data.mime_type.clone(),
        file_name.clone(),
    );
    let ready = data.downloaded || (has_parts && can_stream);
    LaunchedEffect((identity, ready, data.downloaded), async move |_| {
        if !ready
            || matches!(
                clip.get_non_reactive(),
                GifSource::Cached(_) | GifSource::Stream(_)
            )
        {
            return;
        }
        if data.downloaded
            && let Some(bytes) = image_gif::cached(chat, message_id).await
        {
            clip.set(GifSource::Cached(bytes));
        } else if can_stream {
            clip.set(GifSource::Stream(
                media_vm.get().stream(chat, message_id, size),
            ));
        } else {
            clip.set(GifSource::Missing);
        }
    });
    let source = clip.get();
    if source == GifSource::Missing {
        ThumbShutter(chat, message_id, thumb_bytes, file_name, ContentScale::Crop);
        if data.mime_type.eq_ignore_ascii_case("image/gif") {
            image_gif::Missing(chat, message_id, media_vm, palette);
        } else {
            GifHint("GIF preview unavailable", palette);
        }
        return;
    }
    if let GifSource::Cached(bytes) = &source
        && animation_mime(bytes, &data.mime_type).eq_ignore_ascii_case("image/gif")
    {
        image_gif::Inline(bytes, file_name, chat, message_id, thumb_bytes, palette);
        return;
    }
    // An image that turns out to be a video must still respect the GIF switch.
    if !crate::motion::local_autoplay().current().gifs {
        ThumbShutter(chat, message_id, thumb_bytes, file_name, ContentScale::Crop);
        if source == GifSource::Loading {
            GifHint("Opening GIF…", palette);
        }
        return;
    }
    #[cfg(feature = "video")]
    {
        let item = match &source {
            GifSource::Cached(bytes) => Some(MediaItem::from_bytes(
                bytes.to_arc(),
                animation_mime(bytes, &data.mime_type),
            )),
            GifSource::Stream(stream) => Some(rememberStreamItem(stream, &data.mime_type)),
            GifSource::Loading | GifSource::Missing => None,
        };
        if let Some(item) = item {
            let streaming = matches!(source, GifSource::Stream(_));
            let player = rememberPlayerWith(|builder| builder.with_audio_role(AudioRole::Muted));
            PlayMedia(player.clone(), item, MediaPlayback::Loop);
            let error = rememberPlayerError(&player);
            ContentFrame(
                player.clone(),
                Modifier::empty().fill_max_size(),
                ContentScale::Crop,
                move || {
                    ThumbShutter(
                        chat,
                        message_id,
                        thumb_bytes.clone(),
                        file_name.clone(),
                        ContentScale::Crop,
                    );
                    if error.read(Option::is_some) {
                        let retry = player.clone();
                        PillButton(
                            "Retry GIF".to_owned(),
                            palette.surface_elevated,
                            palette.text_primary,
                            Modifier::empty().test_tag(format!("gif-retry-{message_id}")),
                            move || {
                                if streaming {
                                    // Only the client can resume demand for a failed range.
                                    let stream = media_vm.get().stream(chat, message_id, size);
                                    clip.set(GifSource::Stream(stream));
                                } else {
                                    retry.prepare();
                                    retry.play();
                                }
                            },
                        );
                    } else {
                        GifHint("Opening GIF…", palette);
                    }
                },
            );
            return;
        }
        ThumbShutter(chat, message_id, thumb_bytes, file_name, ContentScale::Crop);
        GifHint("Opening GIF…", palette);
    }
    #[cfg(not(feature = "video"))]
    {
        ThumbShutter(chat, message_id, thumb_bytes, file_name, ContentScale::Crop);
        GifHint(
            if source == GifSource::Loading {
                "Opening GIF…"
            } else {
                "GIF preview unavailable"
            },
            palette,
        );
    }
}

#[composable]
fn GifHint(text: &'static str, palette: CrangramPalette) {
    Text(
        text,
        crate::glass::pill(Modifier::empty(), palette.surface_elevated)
            .padding_symmetric(12.0, 6.0),
        text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
    );
}

#[cfg(feature = "video")]
#[composable]
pub(crate) fn CachedVideoPreview(
    data: &crate::media_cards::VideoViewData,
    vm: Handle<MediaPlayerViewModel>,
) {
    let chat = data.chat;
    let id = data.message_id;
    let Ok(size) = u64::try_from(data.size_bytes) else {
        return;
    };
    let identity = (chat, id, size);
    let source = rememberKeyed(identity, |_| mutableStateOf(None));
    LaunchedEffect(identity, async move |_| {
        source.set(Some(vm.get().cached_video(chat, id, size)));
    });
    let name = data.file_name.clone();
    let thumb = data.thumb_bytes.clone();
    let Some(stream) = source.get() else {
        ThumbShutter(chat, id, thumb, name, ContentScale::Crop);
        return;
    };
    let player = rememberPlayerWith(|builder| builder.with_audio_role(AudioRole::Muted));
    let mime = crangram_client::storage::playable_mime(&data.mime_type, &name);
    let item = rememberStreamItem(&stream, &mime);
    PlayMedia(player.clone(), item, MediaPlayback::Loop);
    let error = rememberPlayerError(&player);
    ContentFrame(
        player,
        Modifier::empty()
            .fill_max_size()
            .test_tag(format!("video-preview-{id}")),
        ContentScale::Crop,
        move || {
            ThumbShutter(chat, id, thumb.clone(), name.clone(), ContentScale::Crop);
            crate::icons::VectorIcon(IconKind::Play, Color::from_rgb_u8(255, 255, 255), 24.0);
        },
    );
    if error.read(Option::is_none) {
        Box(
            Modifier::empty()
                .align(Alignment::TOP_END)
                .padding(6.0)
                .background(Color::from_rgba_u8(6, 16, 30, 155))
                .rounded_corners(12.0)
                .content_description("Muted video preview")
                .padding(4.0),
            BoxSpec::new(),
            move || {
                crate::icons::VectorIcon(IconKind::Muted, Color::from_rgb_u8(255, 255, 255), 16.0)
            },
        );
    }
}

#[composable]
pub(crate) fn ThumbShutter(
    chat: ChatId,
    message_id: i64,
    thumb_bytes: Option<SharedBytes>,
    alt: String,
    scale: ContentScale,
) {
    if let Some(raw) = thumb_bytes.filter(|b| !b.is_empty()) {
        let prefix = format!("vid-thumb-{}-{message_id}", chat.stable_key());
        let key = content_image_key(&prefix, &raw);
        let request = ImageRequest::bytes(key, raw.to_arc());
        AsyncImage(
            request,
            Some(alt),
            Modifier::empty().fill_max_size(),
            scale,
            || {},
            |_| {},
        );
    }
}

/// Keep the still visible until Cranpose presents the first frame.
#[composable]
pub(crate) fn LivePhotoSurface(
    clip: SharedBytes,
    message_id: i64,
    mode: crangram_client::LivePhotoMode,
    playing: cranpose::prelude::MutableState<bool>,
    failed: cranpose::prelude::MutableState<bool>,
) {
    #[cfg(feature = "video")]
    {
        let player = rememberPlayerWith(|builder| builder.with_audio_role(AudioRole::Muted));
        let playback = if mode == crangram_client::LivePhotoMode::Loop {
            MediaPlayback::Loop
        } else {
            MediaPlayback::Once
        };
        PlayMedia(
            player.clone(),
            MediaItem::from_bytes(clip.to_arc(), "video/mp4"),
            playback,
        );
        let state = rememberPlayerState(&player).value();
        let error = rememberPlayerError(&player).read(Option::is_some);
        LaunchedEffect((state, error, mode), async move |_| {
            if error {
                failed.set(true);
            } else if state == PlayerState::Ended {
                playing.set(false);
            }
        });
        ContentFrame(
            player,
            Modifier::empty()
                .fill_max_size()
                .test_tag(format!("live-photo-player-{message_id}")),
            ContentScale::Crop,
            || {},
        );
    }
    #[cfg(not(feature = "video"))]
    {
        let _ = (clip, mode, playing);
        LaunchedEffect(message_id, async move |_| failed.set(true));
    }
}
