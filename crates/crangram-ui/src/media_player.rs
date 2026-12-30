// Video player modal, persistent cross-chat audio bar, inline looping GIFs, and circular video notes.

#[cfg(feature = "video")]
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    time::Duration,
};

#[cfg(feature = "video")]
use coroflow::{Dispatchers, with_context};
#[cfg(feature = "video")]
use crangram_client::storage::{load_cached_message_media, sniff_media_mime};
use crangram_client::{
    AudioQueueState, AudioRepeatMode, AudioStepTrigger,
    model::{ChatId, SharedBytes},
};
#[cfg(not(feature = "video"))]
use cranpose::prelude::rememberMutableStateOf;
use cranpose::{
    AsyncImage, DisposableEffect,
    prelude::{
        Alignment, Box, BoxSpec, CollectEvents, Color, Column, ColumnSpec, ContentScale,
        GraphicsLayer, ImageRequest, LinearArrangement, Modifier, Row, RowSpec, Text,
        TextWithOptions, VerticalAlignment, composable, window_insets,
    },
    text::FontWeight,
    widgets::{DialogSpec, FlowRow, FlowSpec},
};
#[cfg(feature = "video")]
use cranpose::{
    LaunchedEffect,
    prelude::{
        AudioPlayerBar, AudioPlayerSpec, Brush, Canvas, ContentFrame, Key, KeyEventType,
        MediaPlayback, PlayMedia, PlaybackNotice, Point, Stroke, StrokeCap, UnhandledKeyEvents,
        VideoPlayer, VideoPlayerSpec, produceState, rememberMuteButtonState,
        rememberPlayPauseButtonState, rememberPlaybackSpeedState, rememberPlaybackStatus,
        rememberPlaybackTimeline, rememberPlayer, rememberPlayerWith,
    },
};
use cranpose_coroflow::{Handle, StateFlowCollect};
#[cfg(feature = "video")]
use cranpose_services::{
    AudioRole, MediaItem, MediaMetadata, PlayerState, TrackSelectionParameters, TrackType,
    rememberPlayerError, rememberPlayerState,
};
use cranpose_services::{MediaCommand, acquire_background_work, rememberMediaCommands};

#[cfg(not(feature = "video"))]
use crate::{icons::VectorIcon, widgets::format_duration};
use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    motion::{Entrance, entering},
    presentation::{
        ActiveAudio, ActiveRoundVideo, ActiveVideo, MediaPlayerViewModel, VideoDisplayMode,
        VideoQualityPreset, VideoRotation,
    },
    theme::{CrangramPalette, text_style},
    widgets::{Callback, GlassHairline, PillButton, content_image_key, single_line_options},
};

#[composable]
pub(crate) fn GlobalAudioBar(media_vm: Handle<MediaPlayerViewModel>, palette: CrangramPalette) {
    let state = media_vm.get().state().collectAsStateWithLifecycle().get();
    let Some(audio) = state.active_audio else {
        return;
    };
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
        state.audio_queue,
        state.audio_queue_open,
        media_vm,
        palette,
    );
}

#[cfg(feature = "video")]
#[composable]
fn GlobalAudioBarContent(
    audio: ActiveAudio,
    toggle_nonce: u64,
    queue: AudioQueueState,
    queue_open: bool,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let player = rememberPlayer();
    let duration = seconds(audio.duration_secs);
    let mut metadata = MediaMetadata::titled(&audio.title);
    if let Some(artist) = audio.performer.as_deref() {
        metadata = metadata.artist(artist);
    }
    if let Some(duration) = duration {
        metadata = metadata.duration(duration);
    }
    PlayMedia(
        player.clone(),
        MediaItem::from_source(audio.stream.clone(), &*audio.mime_type).with_metadata(metadata),
        MediaPlayback::Once,
    );
    let play_pause = rememberPlayPauseButtonState(&player);
    let playback_state = rememberPlayerState(&player).value();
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
    let (chat, message_id) = (audio.stream.chat(), audio.stream.message_id());
    Column(
        crate::glass::floating_bar(entering(Modifier::empty(), Entrance::Piece(0)), palette)
            .test_tag("global-audio-bar"),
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
                move || AudioBarActions(chat, message_id, media_vm, palette),
            );
            AudioQueueControlsRow(queue.clone(), queue_open, media_vm, palette);
            if queue_open {
                AudioQueueDrawer(queue.clone(), media_vm, palette);
            }
        },
    );
}

#[composable]
fn AudioQueueControlsRow(
    queue: AudioQueueState,
    queue_open: bool,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let shuffle_on = queue.shuffle;
    let repeat_mode = queue.repeat;
    let track_count = queue.tracks.len();
    FlowRow(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(10.0, 4.0)
            .test_tag("audio-queue-controls"),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(4.0),
        move || {
            PillButton(
                "Prev".to_owned(),
                palette.surface,
                palette.text_primary,
                Modifier::empty().test_tag("audio-bar-prev-btn"),
                move || media_vm.get().on_audio_previous(),
            );
            PillButton(
                "Next".to_owned(),
                palette.surface,
                palette.text_primary,
                Modifier::empty().test_tag("audio-bar-next-btn"),
                move || media_vm.get().on_audio_next(AudioStepTrigger::Manual),
            );
            PillButton(
                if shuffle_on {
                    "Shuffle: On".to_owned()
                } else {
                    "Shuffle: Off".to_owned()
                },
                if shuffle_on {
                    palette.accent_soft
                } else {
                    palette.surface
                },
                if shuffle_on {
                    palette.accent_text
                } else {
                    palette.text_primary
                },
                Modifier::empty().test_tag("audio-bar-shuffle-btn"),
                move || media_vm.get().on_toggle_audio_shuffle(),
            );
            PillButton(
                repeat_mode.label().to_owned(),
                if repeat_mode == AudioRepeatMode::Off {
                    palette.surface
                } else {
                    palette.accent_soft
                },
                if repeat_mode == AudioRepeatMode::Off {
                    palette.text_primary
                } else {
                    palette.accent_text
                },
                Modifier::empty().test_tag("audio-bar-repeat-btn"),
                move || media_vm.get().on_cycle_audio_repeat(),
            );
            PillButton(
                format!("Queue ({track_count})"),
                if queue_open {
                    palette.accent_soft
                } else {
                    palette.surface
                },
                if queue_open {
                    palette.accent_text
                } else {
                    palette.text_primary
                },
                Modifier::empty().test_tag("audio-bar-queue-btn"),
                move || media_vm.get().on_toggle_audio_queue_panel(),
            );
        },
    );
}

#[composable]
fn AudioQueueDrawer(
    queue: AudioQueueState,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let active_idx = queue.current_index;
    let tracks = queue.tracks;
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(10.0, 6.0)
            .test_tag("audio-queue-panel"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            GlassHairline(palette, 0.0, 0.0);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    TextWithOptions(
                        "Up Next",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                        single_line_options(),
                    );
                    PillButton(
                        "Clear".to_owned(),
                        palette.danger_soft,
                        palette.danger_red,
                        Modifier::empty().test_tag("audio-queue-clear-btn"),
                        move || media_vm.get().on_clear_audio_queue(),
                    );
                },
            );
            for (idx, track) in tracks.iter().take(8).enumerate() {
                let is_active = active_idx == Some(idx);
                let title = match track.performer.as_deref() {
                    Some(artist) => format!("{} — {artist}", track.title),
                    None => track.title.clone(),
                };
                let item_tag = format!("audio-queue-item-{idx}");
                let remove_tag = format!("audio-queue-remove-{idx}");
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .rounded_corners(10.0)
                        .background(if is_active {
                            palette.accent_soft
                        } else {
                            palette.surface
                        })
                        .padding_symmetric(8.0, 4.0)
                        .test_tag(&item_tag)
                        .clickable(move |_| media_vm.get().on_select_queue_track(idx)),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        TextWithOptions(
                            title.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(
                                12.0,
                                if is_active {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::NORMAL
                                },
                                if is_active {
                                    palette.accent_text
                                } else {
                                    palette.text_primary
                                },
                            ),
                            single_line_options(),
                        );
                        Text(
                            "Remove",
                            Modifier::empty()
                                .padding_symmetric(6.0, 2.0)
                                .test_tag(&remove_tag)
                                .clickable(move |_| media_vm.get().on_remove_queue_track(idx)),
                            text_style(11.0, FontWeight::MEDIUM, palette.danger_red),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn AudioBarActions(
    chat: ChatId,
    message_id: i64,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let spec = IconButtonSpec::compact(Color::TRANSPARENT, palette.text_secondary, 30.0);
    VectorIconButton(IconKind::Download, spec, move || {
        media_vm.get().on_export_media(chat, message_id);
    });
    VectorIconButton(IconKind::Close, spec, move || {
        media_vm.get().on_close_audio();
    });
}

#[cfg(feature = "video")]
fn seconds(whole: i32) -> Option<Duration> {
    u64::try_from(whole).ok().map(Duration::from_secs)
}

#[cfg(not(feature = "video"))]
#[composable]
fn GlobalAudioBarContent(
    audio: ActiveAudio,
    _toggle_nonce: u64,
    queue: AudioQueueState,
    queue_open: bool,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let chat = audio.stream.chat();
    let message_id = audio.stream.message_id();
    let display = match audio.performer.as_deref() {
        Some(artist) => format!("{} — {artist}", audio.title),
        None => audio.title,
    };
    let dur = format_duration(audio.duration_secs.max(0) as u32);
    Column(
        crate::glass::floating_bar(entering(Modifier::empty(), Entrance::Piece(0)), palette)
            .test_tag("global-audio-bar"),
        ColumnSpec::new(),
        move || {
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
                    AudioBarActions(chat, message_id, media_vm, palette);
                },
            );
            AudioQueueControlsRow(queue.clone(), queue_open, media_vm, palette);
            if queue_open {
                AudioQueueDrawer(queue.clone(), media_vm, palette);
            }
        },
    );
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
    if state.video_display_mode == VideoDisplayMode::PictureInPicture {
        VideoPipMiniPlayer(
            video,
            rotation,
            captions_enabled,
            quality,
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
    let item = MediaItem::from_source(video.stream.clone(), &*video.mime_type);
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
        ..VideoPlayerSpec::new(video.title.clone())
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
        },
    );
}

#[composable]
fn VideoPipMiniPlayer(
    video: ActiveVideo,
    rotation: VideoRotation,
    captions_enabled: bool,
    quality: VideoQualityPreset,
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
        let item = MediaItem::from_source(video.stream.clone(), &*video.mime_type);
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

    Box(
        Modifier::empty().fill_max_size().padding_each(
            insets.left + 12.0,
            insets.top + 12.0,
            insets.right + 12.0,
            insets.bottom + 72.0,
        ),
        BoxSpec::new().content_alignment(Alignment::BOTTOM_END),
        move || {
            let title_card = title.clone();
            let thumb_card = thumb.clone();
            #[cfg(feature = "video")]
            let player_card = pip_player.clone();
            Column(
                crate::glass::panel(
                    Modifier::empty().width(248.0).test_tag("video-pip-overlay"),
                    16.0,
                    Color::from_rgba_u8(12, 18, 28, 232),
                )
                .padding(8.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    let thumb_frame = thumb_card.clone();
                    let title_frame = title_card.clone();
                    #[cfg(feature = "video")]
                    let player_frame = player_card.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .height(132.0)
                            .clip_to_bounds()
                            .graphics_layer(move || GraphicsLayer {
                                rotation_z: angle,
                                ..Default::default()
                            }),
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
    PillButton(
        "Save".to_string(),
        palette.accent,
        palette.text_on_accent,
        Modifier::empty(),
        move || media_vm.get().on_export_media(chat, message_id),
    );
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
                "Video playback is unavailable on this build — tap Save to export.",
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
}

#[composable]
pub(crate) fn InlineGifSurface(
    chat: ChatId,
    message_id: i64,
    file_name: String,
    thumb_bytes: Option<SharedBytes>,
    palette: CrangramPalette,
) {
    #[cfg(feature = "video")]
    {
        let cached = produceState(
            GifSource::Loading,
            (chat, message_id),
            move |clip| async move {
                let read = async move { load_cached_message_media(chat, message_id) };
                let bytes = with_context(&Dispatchers::io(), read)
                    .await
                    .unwrap_or_default();
                clip.set(bytes.map_or(GifSource::Missing, GifSource::Cached));
            },
        );
        let source = cached.get();
        if let GifSource::Cached(bytes) = source {
            let player = rememberPlayerWith(|builder| builder.with_audio_role(AudioRole::Muted));
            let mime = sniff_media_mime(&bytes, &file_name);
            PlayMedia(
                player.clone(),
                MediaItem::from_bytes(bytes.to_arc(), mime),
                MediaPlayback::Loop,
            );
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
                                retry.prepare();
                                retry.play();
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
            MediaItem::from_source(round.stream.clone(), &*round.mime_type),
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
