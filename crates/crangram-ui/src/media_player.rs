// Video player modal, persistent cross-chat audio bar, inline looping GIFs, and circular video notes.

#[cfg(feature = "video")]
use std::{cell::Cell, f32::consts::PI, rc::Rc, time::Duration};

#[cfg(feature = "video")]
use coroflow::{Dispatchers, with_context};
#[cfg(feature = "video")]
use crangram_client::MediaStream;
use crangram_client::model::{ChatId, SharedBytes};
#[cfg(feature = "video")]
use crangram_client::storage::{load_cached_message_media, sniff_media_mime};
#[cfg(feature = "video")]
use cranpose::widgets::CircularProgressIndicator;
use cranpose::{
    AsyncImage,
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, ContentScale, ImageRequest,
        LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions, VerticalAlignment,
        composable, window_insets,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
#[cfg(feature = "video")]
use cranpose::{
    LaunchedEffect,
    prelude::{
        Brush, Canvas, ContentFrame, CornerRadii, DrawStyle, Key, KeyEventType, Path, Point, Rect,
        Size, Stroke, StrokeCap, UnhandledKeyEvents, produceState, remember,
        rememberMuteButtonState, rememberPlayPauseButtonState, rememberPlaybackSpeedState,
        rememberPlayer, rememberProgressStateWithTickInterval,
    },
};
use cranpose_coroflow::{Handle, StateFlowCollect};
#[cfg(feature = "video")]
use cranpose_services::{
    MediaItem, Player, PlayerState, RepeatMode, rememberPlayerError, rememberPlayerState,
};

#[cfg(feature = "video")]
use crate::icons::AccentIconButton;
#[cfg(not(feature = "video"))]
use crate::icons::VectorIcon;
use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    motion::{Entrance, entering},
    presentation::{ActiveAudio, ActiveRoundVideo, ActiveVideo, MediaPlayerViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, content_image_key, format_duration, single_line_options},
};

#[cfg(feature = "video")]
const PROGRESS_TICK: Duration = Duration::from_millis(160);

/// What a player with a file that still arrives shows.
#[cfg(feature = "video")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum StreamStatus {
    Waits,
    Plays,
    Failed,
}

#[cfg(feature = "video")]
#[composable]
fn rememberStreamStatus(player: &Player) -> StreamStatus {
    let state = rememberPlayerState(player).value();
    let error = rememberPlayerError(player).value();
    if let Some(error) = error {
        log::warn!("a file does not play: {error}");
        return StreamStatus::Failed;
    }
    match state {
        PlayerState::Idle | PlayerState::Buffering => StreamStatus::Waits,
        PlayerState::Ready | PlayerState::Ended => StreamStatus::Plays,
    }
}

// The player lets go of the stream when it closes, which ends the download.
#[cfg(feature = "video")]
#[composable]
fn PlayStream(player: &Player, stream: &MediaStream, mime_type: &str, repeat_mode: RepeatMode) {
    let player = player.clone();
    let item = MediaItem::from_source(stream.clone(), mime_type);
    LaunchedEffect(stream.clone(), async move |_| {
        player.set_repeat_mode(repeat_mode);
        // Only a GIF repeats, and a GIF has no sound.
        player.set_muted(repeat_mode == RepeatMode::One);
        player.set_media_item(item);
        player.prepare();
        player.play();
    });
}

#[cfg(feature = "video")]
#[composable]
fn PlayerNotice(status: StreamStatus) {
    let white = Color::from_rgb_u8(255, 255, 255);
    match status {
        StreamStatus::Waits => {
            CircularProgressIndicator(
                Modifier::empty()
                    .size_points(34.0, 34.0)
                    .test_tag("player-waits"),
                white,
                3.0,
            );
        }
        StreamStatus::Failed => {
            Text(
                "This file does not play here",
                Modifier::empty()
                    .background(Color::from_rgba_u8(12, 26, 44, 190))
                    .rounded_corners(12.0)
                    .padding_symmetric(14.0, 8.0)
                    .test_tag("player-failed"),
                text_style(13.5, FontWeight::MEDIUM, white),
            );
        }
        StreamStatus::Plays => {}
    }
}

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
    PlayStream(&player, &audio.stream, &audio.mime_type, RepeatMode::Off);
    let status = rememberStreamStatus(&player);

    let play_pause = rememberPlayPauseButtonState(&player);
    let speed = rememberPlaybackSpeedState(&player);
    let progress = rememberProgressStateWithTickInterval(&player, PROGRESS_TICK);

    let toggle_pp = play_pause.clone();
    LaunchedEffect((audio.stream.clone(), toggle_nonce), async move |_| {
        if toggle_nonce > 0 {
            toggle_pp.on_click();
        }
    });

    let fraction = progress.fraction().unwrap_or(0.0);
    let elapsed_secs = progress.current_position().as_secs() as u32;
    let total_secs = progress
        .duration()
        .map_or_else(|| audio.duration_secs.max(0) as u32, |d| d.as_secs() as u32);
    let time_label = if status == StreamStatus::Failed {
        "Does not play".to_owned()
    } else {
        format!(
            "{} / {}",
            format_duration(elapsed_secs),
            format_duration(total_secs)
        )
    };
    let speed_label = format_speed(speed.playback_speed());
    let next_speed = next_audio_speed(speed.playback_speed());
    let bar_size = remember(|| Rc::new(Cell::new(Size::default()))).with(Rc::clone);
    let chat = audio.stream.chat();
    let message_id = audio.stream.message_id();
    let title = audio.title;
    let performer = audio.performer;

    Column(
        crate::glass::floating_bar(entering(Modifier::empty(), Entrance::Piece(0)), palette)
            .test_tag("global-audio-bar"),
        ColumnSpec::new(),
        move || {
            let pp_btn = play_pause.clone();
            let sp_btn = speed.clone();
            let prog_scrub = progress.clone();
            let sz_ref = Rc::clone(&bar_size);
            let title_row = title.clone();
            let perf_row = performer.clone();
            let time_row = time_label.clone();
            let speed_row = speed_label.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(12.0, 6.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let pp_click = pp_btn.clone();
                    Box(
                        Modifier::empty(),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            let pp_click = pp_click.clone();
                            AccentIconButton(
                                if pp_click.show_play() {
                                    IconKind::Play
                                } else {
                                    IconKind::Pause
                                },
                                IconButtonSpec::compact(
                                    palette.accent,
                                    palette.text_on_accent,
                                    36.0,
                                ),
                                move || pp_click.on_click(),
                            );
                            if status == StreamStatus::Waits {
                                CircularProgressIndicator(
                                    Modifier::empty()
                                        .size_points(42.0, 42.0)
                                        .test_tag("player-waits"),
                                    palette.accent,
                                    2.5,
                                );
                            }
                        },
                    );
                    let title_col = title_row.clone();
                    let perf_col = perf_row.clone();
                    let time_col = time_row.clone();
                    let prog_col = prog_scrub.clone();
                    let sz_col = Rc::clone(&sz_ref);
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                        move || {
                            let title_top = title_col.clone();
                            let perf_top = perf_col.clone();
                            let time_top = time_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    let display = match perf_top.as_deref() {
                                        Some(artist) => format!("{title_top} — {artist}"),
                                        None => title_top.clone(),
                                    };
                                    TextWithOptions(
                                        display,
                                        Modifier::empty().weight(1.0),
                                        text_style(
                                            12.5,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_primary,
                                        ),
                                        single_line_options(),
                                    );
                                    Text(
                                        time_top.clone(),
                                        Modifier::empty().padding_each(8.0, 0.0, 0.0, 0.0),
                                        text_style(
                                            11.0,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                    );
                                },
                            );
                            let prog_seek = prog_col.clone();
                            ScrubTrack(
                                fraction,
                                Rc::clone(&sz_col),
                                palette.accent,
                                palette.divider,
                                move |frac| prog_seek.seek_to_fraction(frac),
                            );
                        },
                    );
                    let sp_click = sp_btn.clone();
                    let speed_text = speed_row.clone();
                    Box(
                        Modifier::empty()
                            .background(palette.accent_soft)
                            .rounded_corners(10.0)
                            .clickable(move |_: Point| sp_click.update_playback_speed(next_speed))
                            .padding_symmetric(8.0, 4.0),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            Text(
                                speed_text.clone(),
                                Modifier::empty(),
                                text_style(11.5, FontWeight::BOLD, palette.accent_text),
                            );
                        },
                    );
                    VectorIconButton(
                        IconKind::Download,
                        IconButtonSpec::compact(palette.surface, palette.text_secondary, 30.0),
                        move || media_vm.get().on_export_media(chat, message_id),
                    );
                    VectorIconButton(
                        IconKind::Close,
                        IconButtonSpec::compact(palette.surface, palette.text_secondary, 30.0),
                        move || media_vm.get().on_close_audio(),
                    );
                },
            );
        },
    );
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
                    VectorIconButton(
                        IconKind::Download,
                        IconButtonSpec::compact(palette.surface, palette.text_secondary, 30.0),
                        move || media_vm.get().on_export_media(chat, message_id),
                    );
                    VectorIconButton(
                        IconKind::Close,
                        IconButtonSpec::compact(palette.surface, palette.text_secondary, 30.0),
                        move || media_vm.get().on_close_audio(),
                    );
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
    let repeat_mode = if video.is_gif {
        RepeatMode::One
    } else {
        RepeatMode::Off
    };
    PlayStream(&player, &video.stream, &video.mime_type, repeat_mode);
    let status = rememberStreamStatus(&player);

    let play_pause = rememberPlayPauseButtonState(&player);
    let mute = rememberMuteButtonState(&player);
    let speed = rememberPlaybackSpeedState(&player);
    let progress = rememberProgressStateWithTickInterval(&player, PROGRESS_TICK);

    let key_pp = play_pause.clone();
    let key_mute = mute.clone();
    UnhandledKeyEvents(move |event| {
        if event.type_() != KeyEventType::KeyDown {
            return false;
        }
        match event.key() {
            Key::Spacebar => {
                key_pp.on_click();
                true
            }
            Key::M => {
                key_mute.on_click();
                true
            }
            Key::Escape => {
                media_vm.get().on_close_video();
                true
            }
            _ => false,
        }
    });

    let fraction = progress.fraction().unwrap_or(0.0);
    let elapsed_secs = progress.current_position().as_secs() as u32;
    let total_secs = progress
        .duration()
        .map_or_else(|| video.duration_secs.max(0) as u32, |d| d.as_secs() as u32);
    let time_label = format!(
        "{} / {}",
        format_duration(elapsed_secs),
        format_duration(total_secs)
    );
    let speed_label = format_speed(speed.playback_speed());
    let next_speed = next_video_speed(speed.playback_speed());
    let scrub_size = remember(|| Rc::new(Cell::new(Size::default()))).with(Rc::clone);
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
                    Row(
                        Modifier::empty(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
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
                        },
                    );
                },
            );

            let player_surface = player.clone();
            let thumb_shutter = thumb.clone();
            let title_alt = title.clone();
            let tap_pp = play_pause.clone();
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .weight(1.0)
                    .rounded_corners(12.0)
                    .clip_to_bounds()
                    .clickable(move |_: Point| tap_pp.on_click()),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    let shutter_bytes = thumb_shutter.clone();
                    let shutter_alt = title_alt.clone();
                    ContentFrame(
                        player_surface.clone(),
                        Modifier::empty().fill_max_size(),
                        ContentScale::Fit,
                        move || {
                            ThumbShutter(
                                chat,
                                message_id,
                                shutter_bytes.clone(),
                                shutter_alt.clone(),
                                ContentScale::Fit,
                            );
                        },
                    );
                    PlayerNotice(status);
                },
            );

            let pp_ctrl = play_pause.clone();
            let mute_ctrl = mute.clone();
            let speed_ctrl = speed.clone();
            let prog_ctrl = progress.clone();
            let scrub_ref = Rc::clone(&scrub_size);
            let time_ctrl = time_label.clone();
            let speed_lbl = speed_label.clone();
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .background(Color::from_rgba_u8(255, 255, 255, 18))
                    .rounded_corners(14.0)
                    .padding_symmetric(14.0, 10.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let prog_seek = prog_ctrl.clone();
                    ScrubTrack(
                        fraction,
                        Rc::clone(&scrub_ref),
                        palette.accent,
                        Color::from_rgba_u8(255, 255, 255, 64),
                        move |frac| prog_seek.seek_to_fraction(frac),
                    );
                    let pp_row = pp_ctrl.clone();
                    let mute_row = mute_ctrl.clone();
                    let speed_row = speed_ctrl.clone();
                    let time_row = time_ctrl.clone();
                    let speed_text = speed_lbl.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let pp_btn = pp_row.clone();
                            let time_left = time_row.clone();
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    let pp_click = pp_btn.clone();
                                    VectorIconButton(
                                        if pp_btn.show_play() {
                                            IconKind::Play
                                        } else {
                                            IconKind::Pause
                                        },
                                        IconButtonSpec::round(
                                            palette.accent,
                                            palette.text_on_accent,
                                            38.0,
                                        ),
                                        move || pp_click.on_click(),
                                    );
                                    Text(
                                        time_left.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            12.5,
                                            FontWeight::MEDIUM,
                                            Color::from_rgb_u8(230, 236, 242),
                                        ),
                                    );
                                },
                            );
                            let mute_right = mute_row.clone();
                            let speed_right = speed_row.clone();
                            let speed_right_lbl = speed_text.clone();
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    let sp_click = speed_right.clone();
                                    let speed_pill = speed_right_lbl.clone();
                                    Box(
                                        Modifier::empty()
                                            .background(Color::from_rgba_u8(255, 255, 255, 28))
                                            .rounded_corners(10.0)
                                            .clickable(move |_: Point| {
                                                sp_click.update_playback_speed(next_speed);
                                            })
                                            .padding_symmetric(10.0, 5.0),
                                        BoxSpec::new().content_alignment(Alignment::CENTER),
                                        move || {
                                            Text(
                                                speed_pill.clone(),
                                                Modifier::empty(),
                                                text_style(
                                                    12.0,
                                                    FontWeight::BOLD,
                                                    Color::from_rgb_u8(245, 248, 252),
                                                ),
                                            );
                                        },
                                    );
                                    let m_click = mute_right.clone();
                                    VectorIconButton(
                                        if mute_right.is_muted() {
                                            IconKind::Muted
                                        } else {
                                            IconKind::Speaker
                                        },
                                        IconButtonSpec::round(
                                            Color::from_rgba_u8(255, 255, 255, 28),
                                            Color::from_rgb_u8(245, 248, 252),
                                            34.0,
                                        ),
                                        move || m_click.on_click(),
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
                    Row(
                        Modifier::empty(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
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
                        },
                    );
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
            let load_player = player.clone();
            let load_bytes = bytes.clone();
            LaunchedEffect(
                (chat, message_id, load_bytes.fingerprint()),
                async move |_| {
                    load_player.set_repeat_mode(RepeatMode::One);
                    load_player.set_muted(true);
                    load_player.set_media_item(MediaItem::from_bytes(load_bytes.to_arc(), mime));
                    load_player.prepare();
                    load_player.play();
                },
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
        PlayStream(&player, &round.stream, &round.mime_type, RepeatMode::Off);
        let status = rememberStreamStatus(&player);
        let progress = rememberProgressStateWithTickInterval(&player, PROGRESS_TICK);
        let playback_state = rememberPlayerState(&player).value();
        let finish_cb = on_finished;
        LaunchedEffect((round.stream.clone(), playback_state), async move |_| {
            if playback_state == PlayerState::Ended {
                finish_cb.call();
            }
        });
        let frac = progress.fraction().unwrap_or(0.0);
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
                PlayerNotice(status);
                let accent = palette.accent;
                Canvas(Modifier::empty().fill_max_size(), move |scope| {
                    let size = scope.size();
                    let radius = size.width.min(size.height) * 0.5 - 3.0;
                    if radius <= 2.0 || frac <= 0.005 {
                        return;
                    }
                    let cx = size.width * 0.5;
                    let cy = size.height * 0.5;
                    let segments = ((frac.clamp(0.0, 1.0) * 60.0).ceil() as usize).max(2);
                    let sweep = frac.clamp(0.0, 1.0) * 2.0 * PI;
                    let mut path = Path::new();
                    for idx in 0..=segments {
                        let angle = -PI * 0.5 + sweep * (idx as f32 / segments as f32);
                        let pt = Point {
                            x: cx + radius * angle.cos(),
                            y: cy + radius * angle.sin(),
                        };
                        if idx == 0 {
                            path.move_to(pt);
                        } else {
                            path.line_to(pt);
                        }
                    }
                    scope.draw_path(
                        &path,
                        Brush::solid(accent),
                        DrawStyle::Stroke(Stroke {
                            width: 3.5,
                            cap: StrokeCap::Round,
                            ..Stroke::default()
                        }),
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

#[cfg(feature = "video")]
#[composable]
fn ScrubTrack(
    fraction: f32,
    track_size: Rc<Cell<Size>>,
    active_color: Color,
    track_color: Color,
    on_seek: impl Fn(f32) + 'static,
) {
    let sz_report = Rc::clone(&track_size);
    let sz_read = Rc::clone(&track_size);
    let clamped = fraction.clamp(0.0, 1.0);
    Canvas(
        Modifier::empty()
            .fill_max_width()
            .height(16.0)
            .report_size(sz_report)
            .clickable(move |pt: Point| {
                let w = sz_read.get().width;
                if w > 0.0 {
                    on_seek((pt.x / w).clamp(0.0, 1.0));
                }
            }),
        move |scope| {
            let size = scope.size();
            let bar_h = 4.0;
            let bar_y = (size.height - bar_h) * 0.5;
            scope.draw_round_rect_at(
                Rect::from_origin_size(
                    Point { x: 0.0, y: bar_y },
                    Size {
                        width: size.width,
                        height: bar_h,
                    },
                ),
                Brush::solid(track_color),
                CornerRadii::uniform(2.0),
            );
            let filled_w = (size.width * clamped).clamp(0.0, size.width);
            if filled_w > 0.0 {
                scope.draw_round_rect_at(
                    Rect::from_origin_size(
                        Point { x: 0.0, y: bar_y },
                        Size {
                            width: filled_w,
                            height: bar_h,
                        },
                    ),
                    Brush::solid(active_color),
                    CornerRadii::uniform(2.0),
                );
            }
            let knob_r = 5.5;
            let knob_x = filled_w.clamp(knob_r, (size.width - knob_r).max(knob_r));
            scope.draw_circle(
                Brush::solid(active_color),
                Point {
                    x: knob_x,
                    y: size.height * 0.5,
                },
                knob_r,
            );
        },
    );
}

#[cfg(feature = "video")]
fn format_speed(speed: f32) -> String {
    if (speed - 0.5).abs() < 0.05 {
        "0.5x".to_string()
    } else if (speed - 1.5).abs() < 0.05 {
        "1.5x".to_string()
    } else if (speed - 2.0).abs() < 0.05 {
        "2x".to_string()
    } else {
        "1x".to_string()
    }
}

#[cfg(feature = "video")]
fn next_audio_speed(current: f32) -> f32 {
    if current < 1.25 {
        1.5
    } else if current < 1.75 {
        2.0
    } else {
        1.0
    }
}

#[cfg(feature = "video")]
fn next_video_speed(current: f32) -> f32 {
    if current < 0.75 {
        1.0
    } else if current < 1.25 {
        1.5
    } else if current < 1.75 {
        2.0
    } else {
        0.5
    }
}
