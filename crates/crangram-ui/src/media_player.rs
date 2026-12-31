// Video player modal, persistent cross-chat audio bar, inline looping GIFs, and circular video notes.

#[cfg(feature = "video")]
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::Duration;

use coroflow::{Dispatchers, with_context};
#[cfg(feature = "video")]
use crangram_client::storage::sniff_media_mime;
use crangram_client::{
    AudioStepTrigger,
    model::{ChatId, SharedBytes},
    storage::load_cached_message_media,
};
use cranpose::{
    AsyncImage, DisposableEffect, LaunchedEffect,
    prelude::{
        Alignment, Box, BoxSpec, CollectEvents, Color, Column, ColumnSpec, ContentScale,
        GraphicsLayer, ImageRequest, LinearArrangement, Modifier, Row, RowSpec, Text,
        TextWithOptions, VerticalAlignment, composable, rememberMutableStateOf, window_insets,
    },
    text::FontWeight,
    widgets::{DialogSpec, FlowRow, FlowSpec},
};
#[cfg(feature = "video")]
use cranpose::{
    PlayerDisplayMode,
    prelude::{
        AudioPlayerBar, AudioPlayerSpec, Brush, Canvas, ContentFrame, Key, KeyEventType,
        MediaPlayback, PlayMedia, PlaybackNotice, Point, Stroke, StrokeCap, UnhandledKeyEvents,
        VideoPlayer, VideoPlayerSpec, mutableStateOf, rememberKeyed, rememberMuteButtonState,
        rememberPlayPauseButtonState, rememberPlaybackSpeedState, rememberPlaybackStatus,
        rememberPlaybackTimeline, rememberPlayer, rememberPlayerWith,
    },
    rememberPictureInPictureButtonState, request_player_display_mode,
};
use cranpose_coroflow::{Handle, StateFlowCollect};
#[cfg(feature = "video")]
use cranpose_services::{
    AudioRole, MediaItem, PlayerState, TrackSelectionParameters, TrackType, rememberPlayerError,
    rememberPlayerState,
};
use cranpose_services::{
    MediaArtwork, MediaCommand, MediaMetadata, acquire_background_work, rememberMediaCommands,
    set_media_metadata,
};

#[cfg(not(feature = "video"))]
use crate::{icons::VectorIcon, widgets::format_duration};
use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton, VectorIconButtonWithModifier},
    motion::{Entrance, entering},
    presentation::{
        ActiveAudio, ActiveRoundVideo, ActiveVideo, MediaPlayerViewModel, VideoDisplayMode,
        VideoQualityPreset, VideoRotation,
    },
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
    let Some(audio) = state.active_audio else {
        return;
    };
    let embedded_artwork = rememberMutableStateOf(|| Option::<MediaArtwork>::None);
    let probe_audio = audio.clone();
    LaunchedEffect(audio.stream.clone(), async move |_| {
        embedded_artwork.set(None);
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
    if state.audio_queue_open {
        crate::audio_queue_sheet::AudioQueueSheet(state.audio_queue, media_vm, palette);
    }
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
    PlayMedia(
        player.clone(),
        rememberStreamItem(&audio.stream, &audio.mime_type).with_metadata(initial_metadata),
        MediaPlayback::Once,
    );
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
    LaunchedEffect((audio.stream.clone(), playback_state), async move |_| {
        if playback_state == PlayerState::Ended {
            media_vm.get().on_audio_next(AudioStepTrigger::AutoEnd);
        }
    });
    Column(
        audio_bar_modifier(&audio, media_vm, palette),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            AudioPlayerBar(
                player.clone(),
                Modifier::empty(),
                AudioPlayerSpec {
                    title: audio.title.clone(),
                    artist: audio.performer.clone(),
                    stated_duration: duration,
                },
                move || AudioBarActions(media_vm, palette),
            );
        },
    );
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
    VectorIconButton(IconKind::Close, spec, move || {
        media_vm.get().on_close_audio();
    });
}

fn seconds(whole: i32) -> Option<Duration> {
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

#[composable]
pub(crate) fn VideoPlayerSlot(media_vm: Handle<MediaPlayerViewModel>, palette: CrangramPalette) {
    let state = media_vm.get().state().collectAsStateWithLifecycle().get();
    let Some(video) = state.active_video else {
        return;
    };
    let rotation = state.video_rotation;
    let captions_enabled = state.video_captions_enabled;
    let quality = state.video_quality;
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

    if want_pip {
        VideoPipMiniPlayer(
            video,
            rotation,
            captions_enabled,
            quality,
            pip_surface,
            media_vm,
            palette,
        );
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
                quality,
                media_vm,
                palette,
            );
        },
    );
}

#[cfg(feature = "video")]
fn apply_video_track_preferences(
    player: &cranpose_services::Player,
    captions_enabled: bool,
    quality: VideoQualityPreset,
) {
    let mut params = TrackSelectionParameters::default();
    params = if captions_enabled {
        params.with_enabled_type(TrackType::Text)
    } else {
        params.with_disabled_type(TrackType::Text)
    };
    if let Some((width, height, bitrate)) = quality.cap() {
        params = params.with_max_video_size(width, height);
        params.max_video_bitrate = Some(bitrate);
    }
    player.set_track_selection_parameters(params);
}

#[cfg(feature = "video")]
#[composable]
fn VideoPlayerModalBody(
    video: ActiveVideo,
    rotation: VideoRotation,
    captions_enabled: bool,
    quality: VideoQualityPreset,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let player = rememberPlayer();
    let item = rememberStreamItem(&video.stream, &video.mime_type);
    if video.is_gif {
        PlayMedia(player.clone(), item, MediaPlayback::Loop);
    } else {
        let handle = player.clone();
        let stream = video.stream.clone();
        let duration = video.duration_secs;
        let start = video.start;
        DisposableEffect((player.id(), stream.clone()), move |scope| {
            handle.set_media_items(vec![item], 0, start);
            handle.prepare();
            handle.play();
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
    let track_player = player.clone();
    LaunchedEffect((player.id(), captions_enabled, quality), async move |_| {
        apply_video_track_preferences(&track_player, captions_enabled, quality);
    });
    UnhandledKeyEvents(move |event| {
        let closes = event.type_() == KeyEventType::KeyDown && event.key() == Key::Escape;
        if closes {
            media_vm.get().on_close_video();
        }
        closes
    });
    let (chat, message_id) = (video.stream.chat(), video.stream.message_id());
    let spec = VideoPlayerSpec {
        stated_duration: seconds(video.duration_secs),
        ..VideoPlayerSpec::new(video.title.clone()).with_scrub_preview(!video.is_gif)
    };
    let angle = rotation.degrees();
    Box(player_background(), BoxSpec::new(), move || {
        let player_inner = player.clone();
        let thumb = video.thumb_bytes.clone();
        let title = video.title.clone();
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
                    Modifier::empty()
                        .fill_max_width()
                        .weight(1.0)
                        .graphics_layer(move || GraphicsLayer {
                            rotation_z: angle,
                            ..Default::default()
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
                VideoControlsBar(rotation, captions_enabled, quality, media_vm, palette);
            },
        );
    });
}

#[composable]
fn VideoControlsBar(
    rotation: VideoRotation,
    captions_enabled: bool,
    quality: VideoQualityPreset,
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
            PillButton(
                if captions_enabled {
                    "CC: On".to_owned()
                } else {
                    "CC: Off".to_owned()
                },
                if captions_enabled {
                    active_pill
                } else {
                    dark_pill
                },
                light_fg,
                Modifier::empty().test_tag("video-captions-btn"),
                move || media_vm.get().on_toggle_video_captions(),
            );
            PillButton(
                format!("Quality: {}", quality.label()),
                if quality == VideoQualityPreset::Auto {
                    dark_pill
                } else {
                    active_pill
                },
                light_fg,
                Modifier::empty().test_tag("video-quality-btn"),
                move || media_vm.get().on_cycle_video_quality(),
            );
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
    captions_enabled: bool,
    quality: VideoQualityPreset,
    system_pip: PipHostSurface,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let insets = window_insets().safe_area;
    let chat = video.stream.chat();
    let message_id = video.stream.message_id();
    let title = video.title.clone();
    let thumb = video.thumb_bytes.clone();
    let angle = rotation.degrees();

    #[cfg(feature = "video")]
    let pip_player = {
        let player = rememberPlayer();
        let item = rememberStreamItem(&video.stream, &video.mime_type);
        let handle = player.clone();
        let stream = video.stream.clone();
        let duration = video.duration_secs;
        let start = video.start;
        DisposableEffect((player.id(), stream.clone()), move |scope| {
            handle.set_media_items(vec![item], 0, start);
            handle.prepare();
            handle.play();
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
        let track_player = player.clone();
        LaunchedEffect((player.id(), captions_enabled, quality), async move |_| {
            apply_video_track_preferences(&track_player, captions_enabled, quality);
        });
        player
    };
    #[cfg(not(feature = "video"))]
    let _ = (captions_enabled, quality);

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
            let player_card = pip_player.clone();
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
    quality: VideoQualityPreset,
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
            VideoControlsBar(rotation, captions_enabled, quality, media_vm, palette);
            Text(
                "Video playback is unavailable on this build.",
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, Color::from_rgb_u8(200, 210, 220)),
            );
        },
    );
}

#[cfg(feature = "video")]
#[derive(Clone, PartialEq)]
enum GifSource {
    Loading,
    Missing,
    Cached(SharedBytes),
    Stream(crangram_client::MediaStream),
}

#[composable]
pub(crate) fn InlineGifSurface(
    data: crate::media_cards::VideoViewData,
    has_parts: bool,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let crate::media_cards::VideoViewData {
        chat,
        message_id,
        file_name,
        thumb_bytes,
        ..
    } = data;
    #[cfg(feature = "video")]
    {
        let size = data.size_bytes;
        let can_stream =
            !chat.is_secret() && size > 0 && data.mime_type.eq_ignore_ascii_case("video/mp4");
        // The downloads flow can drop its row before the message reports completion.
        // Progress determines when we can open a source, never when we dispose it.
        let identity = (chat, message_id, size, can_stream);
        let clip = rememberKeyed(identity, |_| mutableStateOf(GifSource::Loading));
        let ready = has_parts || data.downloaded;
        LaunchedEffect((identity, ready), async move |_| {
            if !ready || clip.get() != GifSource::Loading {
                return;
            }
            if data.downloaded {
                let read = async move { load_cached_message_media(chat, message_id) };
                if let Ok(Some(bytes)) = with_context(&Dispatchers::io(), read).await {
                    clip.set(GifSource::Cached(bytes));
                    return;
                }
            }
            if can_stream {
                clip.set(GifSource::Stream(
                    media_vm.get().stream(chat, message_id, size),
                ));
            } else {
                clip.set(GifSource::Missing);
            }
        });
        let source = clip.get();
        let item = match &source {
            GifSource::Cached(bytes) => Some(MediaItem::from_bytes(
                bytes.to_arc(),
                sniff_media_mime(bytes, &file_name),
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
        let hint = if source == GifSource::Missing {
            "Tap to open GIF"
        } else {
            "Opening GIF…"
        };
        GifHint(hint, palette);
    }
    #[cfg(not(feature = "video"))]
    {
        let _ = (has_parts, media_vm);
        ThumbShutter(chat, message_id, thumb_bytes, file_name, ContentScale::Crop);
        GifHint("GIF preview unavailable", palette);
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

#[composable]
pub(crate) fn InlineRoundVideoSurface(
    round: ActiveRoundVideo,
    thumb_bytes: Option<SharedBytes>,
    palette: CrangramPalette,
    on_finished: Callback,
) {
    #[cfg(feature = "video")]
    {
        let player = rememberPlayer();
        PlayMedia(
            player.clone(),
            rememberStreamItem(&round.stream, &round.mime_type),
            MediaPlayback::Once,
        );
        let play_pause = rememberPlayPauseButtonState(&player);
        let mute_state = rememberMuteButtonState(&player);
        let speed_state = rememberPlaybackSpeedState(&player);
        let status = rememberPlaybackStatus(&player);
        let timeline = rememberPlaybackTimeline(&player, None);
        let playback_state = rememberPlayerState(&player).value();
        let finish_cb = on_finished.clone();
        LaunchedEffect((round.stream.clone(), playback_state), async move |_| {
            if playback_state == PlayerState::Ended {
                finish_cb.call();
            }
        });
        let frac = timeline.fraction();
        let chat = round.stream.chat();
        let msg_id = round.stream.message_id();
        let is_muted = mute_state.is_muted();
        let speed = speed_state.playback_speed();
        let next_speed = next_round_video_speed(speed);
        let paused = play_pause.show_play();
        let pp_click = play_pause;
        let mute_click = mute_state;
        let speed_click = speed_state;
        let stop_cb = on_finished;
        Box(
            Modifier::empty()
                .fill_max_size()
                .test_tag("round-video-active-surface"),
            BoxSpec::new().content_alignment(Alignment::CENTER),
            move || {
                let shutter_thumb = thumb_bytes.clone();
                ContentFrame(
                    player.clone(),
                    Modifier::empty().fill_max_size(),
                    ContentScale::Crop,
                    move || {
                        ThumbShutter(
                            chat,
                            msg_id,
                            shutter_thumb.clone(),
                            "Video note".to_string(),
                            ContentScale::Crop,
                        );
                    },
                );
                PlaybackNotice(status);
                let accent = palette.accent;
                Canvas(Modifier::empty().fill_max_size(), move |scope| {
                    let size = scope.size();
                    let radius = size.width.min(size.height) * 0.5 - 3.0;
                    if radius <= 2.0 || frac <= 0.005 {
                        return;
                    }
                    scope.draw_arc(
                        Brush::solid(accent),
                        Point::new(size.width * 0.5, size.height * 0.5),
                        radius,
                        -FRAC_PI_2,
                        frac * TAU,
                        Stroke {
                            width: 3.5,
                            cap: StrokeCap::Round,
                            ..Stroke::default()
                        },
                    );
                });
                let pp_btn = pp_click.clone();
                let mute_btn = mute_click.clone();
                let speed_btn = speed_click.clone();
                let stop_btn = stop_cb.clone();
                RoundVideoControlBar(
                    paused,
                    is_muted,
                    speed,
                    palette,
                    Callback::new(move || pp_btn.on_click()),
                    Callback::new(move || mute_btn.on_click()),
                    Callback::new(move || speed_btn.update_playback_speed(next_speed)),
                    stop_btn,
                );
            },
        );
        return;
    }
    #[cfg(not(feature = "video"))]
    {
        let paused = rememberMutableStateOf(|| false);
        let muted = rememberMutableStateOf(|| false);
        let speed = rememberMutableStateOf(|| 1.0_f32);
        let chat = round.stream.chat();
        let msg_id = round.stream.message_id();
        Box(
            Modifier::empty()
                .fill_max_size()
                .test_tag("round-video-active-surface"),
            BoxSpec::new().content_alignment(Alignment::CENTER),
            move || {
                ThumbShutter(
                    chat,
                    msg_id,
                    thumb_bytes.clone(),
                    "Video note".to_string(),
                    ContentScale::Crop,
                );
                RoundVideoControlBar(
                    paused.get(),
                    muted.get(),
                    speed.get(),
                    palette,
                    Callback::new(move || paused.set(!paused.get_non_reactive())),
                    Callback::new(move || muted.set(!muted.get_non_reactive())),
                    Callback::new(move || {
                        let cur = speed.get_non_reactive();
                        speed.set(next_round_video_speed(cur));
                    }),
                    on_finished.clone(),
                );
            },
        );
    }
}

fn next_round_video_speed(speed: f32) -> f32 {
    if speed < 1.25 {
        1.5
    } else if speed < 1.75 {
        2.0
    } else {
        1.0
    }
}

#[composable]
#[expect(
    clippy::too_many_arguments,
    reason = "round video controls need separate playback state flags and callbacks"
)]
fn RoundVideoControlBar(
    paused: bool,
    muted: bool,
    speed: f32,
    palette: CrangramPalette,
    on_toggle_pause: Callback,
    on_toggle_mute: Callback,
    on_cycle_speed: Callback,
    on_stop: Callback,
) {
    let speed_label = if (speed - 1.5).abs() < 0.1 {
        "1.5x"
    } else if speed >= 1.75 {
        "2x"
    } else {
        "1x"
    };
    Row(
        Modifier::empty()
            .align(Alignment::BOTTOM_CENTER)
            .padding_each(0.0, 0.0, 0.0, 10.0)
            .rounded_corners(14.0)
            .background(Color::rgba(0.04, 0.08, 0.14, 0.76))
            .padding_symmetric(8.0, 4.0)
            .test_tag("round-video-controls"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let pause_cb = on_toggle_pause.clone();
            Text(
                if paused { "Play" } else { "Pause" },
                Modifier::empty()
                    .test_tag("round-video-pause-btn")
                    .clickable(move |_| pause_cb.call()),
                text_style(11.0, FontWeight::SEMI_BOLD, palette.text_on_accent),
            );
            let mute_cb = on_toggle_mute.clone();
            Text(
                if muted { "Unmute" } else { "Mute" },
                Modifier::empty()
                    .test_tag("round-video-mute-btn")
                    .clickable(move |_| mute_cb.call()),
                text_style(11.0, FontWeight::SEMI_BOLD, palette.text_on_accent),
            );
            let speed_cb = on_cycle_speed.clone();
            Text(
                speed_label,
                Modifier::empty()
                    .test_tag("round-video-speed-btn")
                    .clickable(move |_| speed_cb.call()),
                text_style(11.0, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            let stop_cb = on_stop.clone();
            Text(
                "Stop",
                Modifier::empty()
                    .test_tag("round-video-stop-btn")
                    .clickable(move |_| stop_cb.call()),
                text_style(11.0, FontWeight::SEMI_BOLD, palette.danger_red),
            );
        },
    );
}

#[composable]
fn ThumbShutter(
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
