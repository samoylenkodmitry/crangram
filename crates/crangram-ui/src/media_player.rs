// Video player modal, persistent cross-chat audio bar, inline looping GIFs, and circular video notes.

#[cfg(feature = "video")]
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    time::Duration,
};

#[cfg(feature = "video")]
use coroflow::{Dispatchers, with_context};
use crangram_client::model::{ChatId, SharedBytes};
#[cfg(feature = "video")]
use crangram_client::storage::{load_cached_message_media, sniff_media_mime};
use cranpose::{
    AsyncImage,
    prelude::{
        Alignment, Box, BoxSpec, Color, ContentScale, ImageRequest, Modifier, composable,
        window_insets,
    },
    widgets::DialogSpec,
};
#[cfg(feature = "video")]
use cranpose::{
    LaunchedEffect,
    prelude::{
        AudioPlayerBar, AudioPlayerSpec, Brush, Canvas, ContentFrame, Key, KeyEventType,
        MediaPlayback, PlayMedia, PlaybackNotice, Point, Stroke, StrokeCap, UnhandledKeyEvents,
        VideoPlayer, VideoPlayerSpec, produceState, rememberPlayPauseButtonState,
        rememberPlaybackStatus, rememberPlaybackTimeline, rememberPlayer,
    },
};
#[cfg(not(feature = "video"))]
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};
#[cfg(feature = "video")]
use cranpose_services::{MediaItem, PlayerState, rememberPlayerState};

#[cfg(not(feature = "video"))]
use crate::{
    icons::VectorIcon,
    theme::text_style,
    widgets::{format_duration, single_line_options},
};
use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    motion::{Entrance, entering},
    presentation::{ActiveAudio, ActiveRoundVideo, ActiveVideo, MediaPlayerViewModel},
    theme::CrangramPalette,
    widgets::{Callback, PillButton, content_image_key},
};

#[composable]
pub(crate) fn GlobalAudioBar(media_vm: Handle<MediaPlayerViewModel>, palette: CrangramPalette) {
    let state = media_vm.get().state().collectAsStateWithLifecycle().get();
    let Some(audio) = state.active_audio else {
        return;
    };
    GlobalAudioBarContent(audio, state.audio_toggle_nonce, media_vm, palette);
}

#[cfg(feature = "video")]
#[composable]
fn GlobalAudioBarContent(
    audio: ActiveAudio,
    toggle_nonce: u64,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let player = rememberPlayer();
    PlayMedia(
        player.clone(),
        MediaItem::from_source(audio.stream.clone(), &*audio.mime_type),
        MediaPlayback::Once,
    );
    let play_pause = rememberPlayPauseButtonState(&player);
    LaunchedEffect((audio.stream.clone(), toggle_nonce), async move |_| {
        if toggle_nonce > 0 {
            play_pause.on_click();
        }
    });
    let (chat, message_id) = (audio.stream.chat(), audio.stream.message_id());
    Box(
        crate::glass::floating_bar(entering(Modifier::empty(), Entrance::Piece(0)), palette)
            .test_tag("global-audio-bar"),
        BoxSpec::new(),
        move || {
            AudioPlayerBar(
                player.clone(),
                Modifier::empty(),
                AudioPlayerSpec {
                    title: audio.title.clone(),
                    artist: audio.performer.clone(),
                    stated_duration: seconds(audio.duration_secs),
                },
                move || AudioBarActions(chat, message_id, media_vm, palette),
            );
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
                        Modifier::empty().weight(1.0),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    AudioBarActions(chat, message_id, media_vm, palette);
                },
            );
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
    crate::glass::GlassDialog(
        DialogSpec::default().with_window_insets(false),
        move |_| media_vm.get().on_close_video(),
        move || {
            VideoPlayerModalBody(video.clone(), media_vm, palette);
        },
    );
}

#[cfg(feature = "video")]
#[composable]
fn VideoPlayerModalBody(
    video: ActiveVideo,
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
        cranpose::DisposableEffect((player.id(), stream.clone()), move |scope| {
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
    VideoPlayer(
        player,
        player_background(),
        spec,
        move || {
            ThumbShutter(
                chat,
                message_id,
                video.thumb_bytes.clone(),
                video.title.clone(),
                ContentScale::Fit,
            );
        },
        move || VideoActions(chat, message_id, media_vm, palette),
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
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let chat = video.stream.chat();
    let message_id = video.stream.message_id();
    let title = video.title;
    let thumb = video.thumb_bytes;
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
                Modifier::empty().fill_max_width().weight(1.0),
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
            Text(
                "Video playback is unavailable on this build — tap Save to export.",
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, Color::from_rgb_u8(200, 210, 220)),
            );
        },
    );
}

#[composable]
pub(crate) fn InlineGifSurface(
    chat: ChatId,
    message_id: i64,
    file_name: String,
    thumb_bytes: Option<SharedBytes>,
) {
    #[cfg(feature = "video")]
    {
        let cached = produceState(None, (chat, message_id), move |clip| async move {
            let read = async move { load_cached_message_media(chat, message_id) };
            clip.set(
                with_context(&Dispatchers::io(), read)
                    .await
                    .unwrap_or_default(),
            );
        });
        if let Some(bytes) = cached.get() {
            let player = rememberPlayer();
            let mime = sniff_media_mime(&bytes, &file_name);
            PlayMedia(
                player.clone(),
                MediaItem::from_bytes(bytes.to_arc(), mime),
                MediaPlayback::Loop,
            );
            let thumb_shutter = thumb_bytes;
            let alt = file_name;
            ContentFrame(
                player,
                Modifier::empty().fill_max_size(),
                ContentScale::Crop,
                move || {
                    ThumbShutter(
                        chat,
                        message_id,
                        thumb_shutter.clone(),
                        alt.clone(),
                        ContentScale::Crop,
                    );
                },
            );
            return;
        }
    }
    ThumbShutter(chat, message_id, thumb_bytes, file_name, ContentScale::Crop);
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
        let status = rememberPlaybackStatus(&player);
        let timeline = rememberPlaybackTimeline(&player, None);
        let playback_state = rememberPlayerState(&player).value();
        let finish_cb = on_finished;
        LaunchedEffect((round.stream.clone(), playback_state), async move |_| {
            if playback_state == PlayerState::Ended {
                finish_cb.call();
            }
        });
        let frac = timeline.fraction();
        let chat = round.stream.chat();
        let msg_id = round.stream.message_id();
        Box(
            Modifier::empty().fill_max_size(),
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
            },
        );
        return;
    }
    #[cfg(not(feature = "video"))]
    {
        let _ = (palette, on_finished);
        ThumbShutter(
            round.stream.chat(),
            round.stream.message_id(),
            thumb_bytes,
            "Video note".to_string(),
            ContentScale::Crop,
        );
    }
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
