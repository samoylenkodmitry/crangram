// Rich message attachment cards: stickers, videos/GIFs, audio tracks, web previews, polls, contacts, and maps.

use std::{rc::Rc, sync::Arc, time::Duration};

use coroflow::{Dispatchers, with_context};
use crangram_client::{
    decode_webm_sticker, is_webm_payload,
    model::{ChatId, PollOptionView, SharedBytes, TextSpan, TextStyleKind},
};
use cranpose::{
    AsyncImage, LottieAnimation, LottieAnimationAtProgress, LottiePlaybackConfig,
    liquid::LiquidMotion,
    prelude::{
        Alignment, AnimatedVisibility, Box, BoxSpec, Brush, Canvas, ClickableText, Color, Column,
        ColumnSpec, ContentScale, CornerRadii, ImageBitmap, ImageRequest, LaunchedEffect,
        LinearArrangement, LinkedText, Modifier, Point, Rect, Row, RowSpec, Size, Text,
        TextFieldState, TextOptions, TextOverflow, TextWithOptions, VerticalAlignment, composable,
        expand_horizontally, fade_in, fade_out, key, local_uri_handler, remember,
        rememberLottieComposition, rememberMutableStateOf, scale_in, scale_out,
        shrink_horizontally,
    },
    text::{AnnotatedString, FontWeight, LinkAnnotation},
    widgets::{CircularProgressIndicator, FlowRow, FlowSpec},
};
use cranpose_animation::{animateColorAsState, animateFloatAsState};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner};

use crate::{
    file_progress::{DownloadRing, rememberDownloadPercent},
    icons::{IconButtonSpec, IconKind, MorphingIcon, VectorIcon, VectorIconButton},
    media_player::{InlineGifSurface, InlineRoundVideoSurface, NOTE_SIZE},
    motion::colour_shift,
    presentation::{
        AudioPlayRequest, AudioTransport, ChatViewModel, MediaPlayerViewModel, VideoPlayRequest,
    },
    theme::{CrangramPalette, link_style, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, InputFieldSpec, PillButton, StyledTextField,
        content_image_key, format_bytes, format_compact_u32, format_duration, single_line_options,
    },
};

#[derive(Clone, PartialEq)]
pub(crate) struct VideoViewData {
    pub(crate) can_save: bool,
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) file_name: String,
    pub(crate) mime_type: String,
    pub(crate) duration_secs: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) is_gif: bool,
    pub(crate) is_round: bool,
    pub(crate) size_bytes: i64,
    pub(crate) thumb_bytes: Option<SharedBytes>,
    pub(crate) downloaded: bool,
    pub(crate) downloading: bool,
    pub(crate) spoiler: bool,
    pub(crate) max_width: f32,
}

#[derive(Clone, PartialEq)]
pub(crate) struct VenueViewData {
    pub(crate) title: String,
    pub(crate) address: String,
    pub(crate) lat: f64,
    pub(crate) lon: f64,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct InfoCardViewData {
    pub(crate) badge: String,
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) outgoing: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct AudioViewData {
    pub(crate) can_save: bool,
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) title: String,
    pub(crate) performer: Option<String>,
    pub(crate) mime_type: String,
    pub(crate) duration_secs: i32,
    pub(crate) size_bytes: i64,
    pub(crate) downloaded: bool,
    pub(crate) downloading: bool,
    pub(crate) outgoing: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct WebPageViewData {
    pub(crate) size: crangram_client::PreviewSize,
    pub(crate) message: Option<(ChatId, i64)>,
    pub(crate) url: String,
    pub(crate) site_name: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) photo_bytes: Option<SharedBytes>,
    pub(crate) outgoing: bool,
    pub(crate) has_instant_view: bool,
    pub(crate) on_instant_view: Option<Callback>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct PollViewData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) question: String,
    pub(crate) question_entities: Vec<TextSpan>,
    pub(crate) options: Vec<PollOptionView>,
    pub(crate) total_voters: i32,
    pub(crate) closed: bool,
    pub(crate) public_voters: bool,
    pub(crate) quiz: bool,
    pub(crate) multiple_choice: bool,
    pub(crate) revoting_disabled: bool,
    pub(crate) hide_results_until_close: bool,
    pub(crate) open_answers: bool,
    pub(crate) creator: bool,
    pub(crate) solution: Option<String>,
    pub(crate) solution_entities: Vec<TextSpan>,
    pub(crate) attached_media: Option<crangram_client::model::PollEmbeddedMedia>,
    pub(crate) solution_media: Option<crangram_client::model::PollEmbeddedMedia>,
    pub(crate) outgoing: bool,
}

pub(crate) fn is_lottie_payload(bytes: &[u8]) -> bool {
    (bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b)
        || bytes
            .iter()
            .copied()
            .find(|b| !b.is_ascii_whitespace())
            .is_some_and(|b| b == b'{')
}

#[derive(Clone)]
struct WebmStickerBitmaps {
    key: String,
    frames: Arc<[(u32, ImageBitmap)]>,
}

impl PartialEq for WebmStickerBitmaps {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.frames.len() == other.frames.len()
    }
}

#[composable]
pub(crate) fn WebmStickerCanvas(
    raw: SharedBytes,
    alt: String,
    fallback_size: f32,
    palette: CrangramPalette,
) {
    let payload_key = content_image_key("webm", &raw);
    let decoded = rememberMutableStateOf(|| None::<WebmStickerBitmaps>);
    let frame_idx = rememberMutableStateOf(|| 0usize);
    let raw_for_decode = raw.to_arc();
    let effect_key = payload_key.clone();

    LaunchedEffect(payload_key.clone(), move |_| async move {
        if decoded
            .get_non_reactive()
            .as_ref()
            .is_some_and(|ready| ready.key == effect_key)
        {
            return;
        }
        let outcome = with_context(&Dispatchers::default_pool(), async move {
            decode_webm_sticker(&raw_for_decode)
        })
        .await;
        if let Ok(Ok(sticker)) = outcome {
            let bitmaps: Vec<(u32, ImageBitmap)> = sticker
                .frames
                .into_iter()
                .filter_map(|frame| {
                    ImageBitmap::from_rgba8(sticker.width, sticker.height, frame.rgba.to_vec())
                        .ok()
                        .map(|bmp| (frame.duration_ms, bmp))
                })
                .collect();
            if !bitmaps.is_empty() {
                frame_idx.set(0);
                decoded.set(Some(WebmStickerBitmaps {
                    key: effect_key,
                    frames: Arc::from(bitmaps),
                }));
            }
        }
    });

    let active = decoded.get().filter(|ready| ready.key == payload_key);
    let Some(ready) = active else {
        Text(
            alt,
            Modifier::empty(),
            text_style(fallback_size, FontWeight::NORMAL, palette.text_primary),
        );
        return;
    };

    let pause_video_sticker =
        crate::motion::is_motion_reduced() || !crate::motion::is_video_autoplay_allowed();
    if ready.frames.len() > 1 && !pause_video_sticker {
        let durations: Arc<[u32]> = ready.frames.iter().map(|(ms, _)| *ms).collect();
        CollectFlow(
            (payload_key, ready.frames.len()),
            coroflow::flow(async move |emitter| {
                let mut idx = 0usize;
                loop {
                    let wait_ms = u64::from(durations[idx].max(16));
                    coroflow::delay(Duration::from_millis(wait_ms)).await;
                    idx = (idx + 1) % durations.len();
                    emitter.emit(idx).await;
                }
            }),
            move |next| frame_idx.set(next),
        );
    }

    let chosen = if pause_video_sticker {
        0
    } else {
        frame_idx.get() % ready.frames.len()
    };
    let bitmap = ready.frames[chosen].1.clone();
    Canvas(
        Modifier::empty()
            .size_points(148.0, 148.0)
            .test_tag("animated-sticker-webm")
            .content_description(format!("Animated video sticker {alt}")),
        move |scope| {
            let sz = scope.size();
            let bw = bitmap.width() as f32;
            let bh = bitmap.height() as f32;
            if sz.width <= 0.0 || sz.height <= 0.0 || bw <= 0.0 || bh <= 0.0 {
                return;
            }
            let scale = (sz.width / bw).min(sz.height / bh);
            let dw = bw * scale;
            let dh = bh * scale;
            let dst = Rect::from_origin_size(
                Point::new((sz.width - dw) * 0.5, (sz.height - dh) * 0.5),
                Size::new(dw, dh),
            );
            let src = Rect::from_origin_size(Point::ZERO, Size::new(bw, bh));
            scope.draw_image_src(bitmap.clone(), src, dst, 1.0, None);
        },
    );
}

#[composable]
pub(crate) fn StickerAttachment(
    chat: ChatId,
    message_id: i64,
    alt: String,
    animated: bool,
    bytes: Option<SharedBytes>,
    palette: CrangramPalette,
) {
    let alt = if alt.trim().is_empty() {
        "Sticker".to_owned()
    } else {
        alt
    };
    let fallback_size = if alt.chars().count() > 4 { 16.0 } else { 52.0 };
    Column(
        Modifier::empty().padding(4.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
        move || {
            let mut rendered_live_sticker = false;
            if let Some(raw) = bytes.clone().filter(|b| !b.is_empty()) {
                if is_lottie_payload(raw.as_slice())
                    && let Ok(composition) = rememberLottieComposition(raw.as_slice())
                {
                    rendered_live_sticker = true;
                    let sticker_mod = Modifier::empty()
                        .size_points(148.0, 148.0)
                        .test_tag("animated-sticker-lottie")
                        .content_description(format!("Animated sticker {alt}"));
                    if crate::motion::is_motion_reduced() {
                        LottieAnimationAtProgress(composition, 0.0, sticker_mod);
                    } else {
                        LottieAnimation(composition, sticker_mod, LottiePlaybackConfig::default());
                    }
                } else if is_webm_payload(raw.as_slice()) {
                    rendered_live_sticker = true;
                    WebmStickerCanvas(raw, alt.clone(), fallback_size, palette);
                } else {
                    let prefix = format!("sticker-{}-{message_id}", chat.stable_key());
                    let key = content_image_key(&prefix, &raw);
                    let request = ImageRequest::bytes(key, raw.to_arc());
                    let fallback_alt = alt.clone();
                    let err_alt = alt.clone();
                    AsyncImage(
                        request,
                        Some(format!("Sticker {alt}")),
                        Modifier::empty().size_points(148.0, 148.0),
                        ContentScale::Fit,
                        move || {
                            Text(
                                fallback_alt.clone(),
                                Modifier::empty(),
                                text_style(fallback_size, FontWeight::NORMAL, palette.text_primary),
                            );
                        },
                        move |_| {
                            Text(
                                err_alt.clone(),
                                Modifier::empty(),
                                text_style(fallback_size, FontWeight::NORMAL, palette.text_primary),
                            );
                        },
                    );
                }
            } else {
                Text(
                    alt.clone(),
                    Modifier::empty(),
                    text_style(fallback_size, FontWeight::NORMAL, palette.text_primary),
                );
            }
            if animated && !rendered_live_sticker {
                Text(
                    "ANIMATED",
                    Modifier::empty()
                        .background(palette.accent_soft)
                        .rounded_corners(6.0)
                        .padding_symmetric(6.0, 1.0),
                    text_style(9.5, FontWeight::BOLD, palette.accent_text),
                );
            }
        },
    );
}

#[composable]
pub(crate) fn rememberMediaReveal(
    spoiler: Option<(ChatId, i64)>,
    pixels: Option<&SharedBytes>,
) -> cranpose::prelude::MutableState<bool> {
    // An edit can replace one album tile without changing its message ID.
    key((spoiler, pixels.map(SharedBytes::fingerprint)), || {
        rememberMutableStateOf(|| spoiler.is_none())
    })
}

#[composable]
pub(crate) fn MediaSpoilerVeil(
    message_id: i64,
    width: f32,
    height: f32,
    corner_radius: f32,
    palette: CrangramPalette,
    on_reveal: Callback,
) {
    let veil_bg = if palette.is_dark {
        Color::from_rgba_u8(16, 26, 46, 234)
    } else {
        Color::from_rgba_u8(34, 52, 82, 224)
    };
    let pill_bg = Color::from_rgba_u8(8, 16, 30, 178);
    let compact = width < 140.0 || height < 90.0;

    Box(
        Modifier::empty()
            .fill_max_size()
            .background(veil_bg)
            .rounded_corners(corner_radius)
            .clip_to_bounds()
            .test_tag(format!("media-spoiler-veil-{message_id}"))
            .clickable(move |_: Point| on_reveal.call()),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Canvas(Modifier::empty().fill_max_size(), move |scope| {
                let sz = scope.size();
                if sz.width <= 1.0 || sz.height <= 1.0 {
                    return;
                }
                let cols = ((sz.width / 16.0) as usize).clamp(4, 16);
                let rows = ((sz.height / 16.0) as usize).clamp(4, 16);
                let seed_base = (message_id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                for row in 0..rows {
                    for col in 0..cols {
                        let hash = seed_base
                            .wrapping_add((row as u64).wrapping_mul(31))
                            .wrapping_add((col as u64).wrapping_mul(131))
                            .wrapping_mul(0xBF58_476D_1CE4_E5B9);
                        let jx = ((hash & 0xFF) as f32) / 255.0;
                        let jy = (((hash >> 8) & 0xFF) as f32) / 255.0;
                        let alpha = 0.18 + (((hash >> 16) & 0x7F) as f32 / 127.0) * 0.55;
                        let radius = 1.0 + (((hash >> 24) & 0x03) as f32) * 0.55;
                        let x = ((col as f32 + 0.15 + jx * 0.7) / cols as f32) * sz.width;
                        let y = ((row as f32 + 0.15 + jy * 0.7) / rows as f32) * sz.height;
                        scope.draw_circle(
                            Brush::solid(Color::rgba(0.86, 0.93, 1.0, alpha)),
                            Point { x, y },
                            radius,
                        );
                    }
                }
            });
            Row(
                Modifier::empty()
                    .background(pill_bg)
                    .rounded_corners(14.0)
                    .padding_symmetric(if compact { 8.0 } else { 12.0 }, 6.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Eye, Color::from_rgb_u8(245, 249, 255), 14.0);
                    TextWithOptions(
                        if compact {
                            "Spoiler"
                        } else {
                            "Spoiler · Tap to reveal"
                        },
                        Modifier::empty(),
                        text_style(
                            11.5,
                            FontWeight::SEMI_BOLD,
                            Color::from_rgb_u8(245, 249, 255),
                        ),
                        single_line_options(),
                    );
                },
            );
        },
    );
}

#[composable]
pub(crate) fn VideoAttachment(
    data: VideoViewData,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let media_state = media_vm.get().state().collectAsStateWithLifecycle().get();
    let spoiler_revealed = rememberMediaReveal(
        data.spoiler.then_some((data.chat, data.message_id)),
        data.thumb_bytes.as_ref(),
    );
    let veiled = data.spoiler && !spoiler_revealed.get();
    let ratio = if data.is_round {
        1.0
    } else if data.width > 0 && data.height > 0 {
        (data.width as f32 / data.height as f32).clamp(0.7, 2.0)
    } else {
        1.5
    };
    let box_w = if data.is_round {
        NOTE_SIZE
    } else {
        (data.max_width - 28.0).clamp(180.0, 260.0)
    };
    let box_h = if data.is_round {
        box_w
    } else {
        (box_w / ratio).clamp(110.0, 240.0)
    };
    let corner_radius = if data.is_round { box_w * 0.5 } else { 10.0 };
    let chat = data.chat;
    let message_id = data.message_id;
    let downloaded = data.downloaded;
    let loads = data.downloading;
    let busy = loads && !downloaded && data.is_gif;
    let active_round = if data.is_round {
        media_state
            .active_round
            .filter(|round| round.stream.is_of(chat, message_id))
    } else {
        None
    };
    if !veiled && let Some(round) = active_round {
        InlineRoundVideoSurface(round, data.thumb_bytes, palette, media_vm);
        return;
    }
    let percent = if !data.is_round && loads {
        rememberDownloadPercent(vm, chat, message_id)
    } else {
        None
    };
    let autoplay = crate::motion::local_autoplay().current();
    let resumed = cranpose::prelude::local_lifecycle_state().current()
        == cranpose::prelude::LifecycleState::Resumed;
    let preview_video = cfg!(feature = "video")
        && resumed
        && autoplay.videos
        && media_state.active_video.is_none()
        && media_state.active_round.is_none()
        && downloaded
        && data.can_save
        && !data.is_round
        && !data.is_gif
        && !data.spoiler
        && !chat.is_secret()
        && data.size_bytes > 0;
    let progressive = loads && crate::media_player::gif_can_stream(&data);
    let can_expand = data.is_gif && !veiled && (downloaded || (progressive && percent.is_some()));
    // Keep the range reader with the card when its player moves to the viewer.
    let still_gif = data.is_gif
        && !autoplay.gifs
        && downloaded
        && data.mime_type.eq_ignore_ascii_case("image/gif")
        && data
            .thumb_bytes
            .as_ref()
            .is_none_or(|bytes| bytes.is_empty());
    let clip = if data.is_gif
        && !veiled
        && (downloaded || progressive)
        && resumed
        && (autoplay.gifs || still_gif)
    {
        Some(crate::media_player::rememberGifSource(&data))
    } else {
        None
    };
    let inline_clip = clip.filter(|_| media_state.active_video.is_none());
    let image_gif = data.mime_type.eq_ignore_ascii_case("image/gif");
    let show_play = inline_clip.is_none()
        || (still_gif
            && inline_clip.is_some_and(|item| {
                item.read(|source| matches!(source, crate::media_player::GifSource::Cached(_)))
            }));
    let badge = if data.is_round {
        format_duration(data.duration_secs.max(0) as u32)
    } else if data.is_gif {
        if downloaded {
            "GIF".to_string()
        } else {
            format!("GIF · {}", format_bytes(data.size_bytes))
        }
    } else {
        format!(
            "{} · {}",
            format_duration(data.duration_secs.max(0) as u32),
            format_bytes(data.size_bytes)
        )
    };
    let tap_req = VideoPlayRequest {
        chat,
        message_id,
        file_name: data.file_name.clone(),
        mime_type: data.mime_type.clone(),
        size_bytes: data.size_bytes,
        duration_secs: data.duration_secs,
        is_gif: data.is_gif,
        is_round: data.is_round,
        thumb_bytes: data.thumb_bytes.clone(),
        downloaded,
    };

    Box(
        Modifier::empty()
            .size_points(box_w, box_h)
            .background(palette.code_bg)
            .rounded_corners(corner_radius)
            .clip_to_bounds()
            .test_tag(format!("video-card-{message_id}"))
            .clickable(move |_: Point| {
                if veiled {
                    spoiler_revealed.set(true);
                    return;
                }
                let source = clip.map(|source| source.get_non_reactive());
                if image_gif && matches!(source, Some(crate::media_player::GifSource::Missing)) {
                    return;
                }
                let reader = source.and_then(crate::media_player::GifSource::reader);
                if can_expand || reader.is_some() {
                    media_vm
                        .get()
                        .on_open_video_fullscreen(tap_req.clone(), reader);
                } else if !busy {
                    media_vm.get().on_play_video(tap_req.clone());
                }
            }),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if veiled {
                MediaSpoilerVeil(
                    message_id,
                    box_w,
                    box_h,
                    corner_radius,
                    palette,
                    Callback::new(move || spoiler_revealed.set(true)),
                );
                return;
            }
            if let Some(source) = inline_clip {
                InlineGifSurface(data.clone(), source, percent.is_some(), media_vm, palette);
            } else if preview_video {
                #[cfg(feature = "video")]
                crate::media_player::CachedVideoPreview(&data, media_vm);
            } else {
                crate::media_player::ThumbShutter(
                    chat,
                    message_id,
                    data.thumb_bytes.clone(),
                    data.file_name.clone(),
                    ContentScale::Crop,
                );
            }

            if show_play && !preview_video {
                Box(
                    crate::glass::panel(
                        Modifier::empty().size_points(46.0, 46.0),
                        23.0,
                        Color::from_rgba_u8(12, 26, 44, 150),
                    ),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        if busy {
                            CircularProgressIndicator(
                                Modifier::empty().size_points(20.0, 20.0),
                                Color::from_rgb_u8(255, 255, 255),
                                2.5,
                            );
                        } else {
                            let icon = if data.is_gif && !downloaded {
                                IconKind::Download
                            } else {
                                IconKind::Play
                            };
                            VectorIcon(icon, Color::from_rgb_u8(255, 255, 255), 20.0);
                        }
                    },
                );
            }

            let badge_inner = badge.clone();
            let badge_position = if data.is_round {
                Modifier::empty()
                    .align(Alignment::BOTTOM_CENTER)
                    .padding_each(0.0, 0.0, 0.0, box_h * 0.1)
                    .content_description(format!("Video note, {badge}"))
                    .test_tag("round-video-duration")
            } else {
                Modifier::empty().align(Alignment::TOP_START).padding(6.0)
            };
            Box(
                badge_position
                    .background(Color::from_rgba_u8(6, 16, 30, 138))
                    .rounded_corners(8.0)
                    .padding_symmetric(6.0, 2.0),
                BoxSpec::new(),
                move || {
                    Text(
                        badge_inner.clone(),
                        Modifier::empty(),
                        text_style(
                            10.0,
                            FontWeight::SEMI_BOLD,
                            Color::from_rgb_u8(255, 255, 255),
                        ),
                    );
                },
            );

            if downloaded && data.can_save && !data.is_round {
                Box(
                    Modifier::empty()
                        .align(Alignment::BOTTOM_END)
                        .padding(6.0)
                        .background(Color::from_rgba_u8(6, 16, 30, 155))
                        .rounded_corners(8.0)
                        .test_tag(format!("video-save-{message_id}"))
                        .clickable(move |_: Point| {
                            vm.get().on_export_media(chat, message_id);
                        })
                        .padding_symmetric(7.0, 3.0),
                    BoxSpec::new(),
                    move || {
                        Text(
                            "Save",
                            Modifier::empty(),
                            text_style(
                                10.5,
                                FontWeight::SEMI_BOLD,
                                Color::from_rgb_u8(255, 255, 255),
                            ),
                        );
                    },
                );
            } else if loads && !data.is_round {
                Box(
                    Modifier::empty()
                        .align(Alignment::BOTTOM_END)
                        .padding(6.0)
                        .background(Color::from_rgba_u8(6, 16, 30, 155))
                        .rounded_corners(15.0)
                        .test_tag(format!("video-stop-{message_id}"))
                        .clickable(move |_: Point| {
                            vm.get().on_stop_download(chat, message_id);
                        })
                        .padding(4.0),
                    BoxSpec::new(),
                    move || DownloadRing(percent, 22.0, Color::from_rgb_u8(255, 255, 255)),
                );
            }
        },
    );
}

#[composable]
pub(crate) fn AudioAttachment(
    data: AudioViewData,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let media_state = media_vm.get().state().collectAsStateWithLifecycle().get();
    let chat = data.chat;
    let message_id = data.message_id;
    let downloaded = data.downloaded;
    let is_pending = media_state.waiting_for(chat, message_id);
    // An Ogg file plays after all of it is here. The others play while they load.
    let busy = is_pending;
    let percent = if data.downloading {
        rememberDownloadPercent(vm, chat, message_id)
    } else {
        None
    };
    let transport = media_state
        .active_audio
        .as_ref()
        .filter(|audio| audio.stream.is_of(chat, message_id))
        .map(|audio| audio.transport);
    let is_active = transport.is_some();
    let show_pause = matches!(
        transport,
        Some(AudioTransport::Playing | AudioTransport::Loading)
    );

    let card_bg = if data.outgoing {
        palette.bubble_out_doc_bg
    } else {
        palette.code_bg
    };
    let meta_fg = if data.outgoing {
        palette.bubble_out_meta
    } else {
        palette.text_secondary
    };
    let dur_str = format_duration(data.duration_secs.max(0) as u32);
    let size_str = format_bytes(data.size_bytes);
    let status_suffix = match percent {
        Some(percent) => format!(" · {percent} %"),
        None if busy || data.downloading => " · Loading…".to_owned(),
        None => match transport {
            Some(AudioTransport::Playing) => " · Playing",
            Some(AudioTransport::Paused) => " · Paused",
            Some(AudioTransport::Loading) => " · Loading…",
            Some(AudioTransport::Failed(_)) => " · Tap to retry",
            None => "",
        }
        .to_owned(),
    };
    let sub = match data.performer.as_deref() {
        Some(artist) => format!("{artist} · {dur_str} · {size_str}{status_suffix}"),
        None => format!("{dur_str} · {size_str}{status_suffix}"),
    };
    let action = match transport {
        Some(AudioTransport::Playing | AudioTransport::Loading) => "Pause",
        Some(AudioTransport::Failed(_)) => "Retry",
        Some(AudioTransport::Paused) => "Resume",
        None if busy => "Loading",
        None => "Play",
    };
    let tap_req = AudioPlayRequest {
        chat,
        message_id,
        title: data.title.clone(),
        performer: data.performer.clone(),
        mime_type: data.mime_type.clone(),
        size_bytes: data.size_bytes,
        duration_secs: data.duration_secs,
        downloaded,
    };

    Row(
        Modifier::empty()
            .width_in(216.0, 290.0)
            .background(card_bg)
            .rounded_corners(10.0)
            .test_tag(format!("audio-card-{message_id}"))
            .content_description(format!("{action} {}", data.title))
            .clickable(move |_: Point| {
                if !busy {
                    media_vm.get().on_play_audio(tap_req.clone());
                }
            })
            .padding(8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty()
                    .size_points(40.0, 40.0)
                    .background(palette.accent)
                    .rounded_corners(20.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    if busy {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(20.0, 20.0),
                            palette.text_on_accent,
                            2.5,
                        );
                    } else {
                        MorphingIcon(
                            if show_pause {
                                IconKind::Pause
                            } else {
                                IconKind::Play
                            },
                            palette.text_on_accent,
                            19.0,
                        );
                    }
                },
            );
            let title_col = data.title.clone();
            let sub_col = sub.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        title_col.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        sub_col.clone(),
                        Modifier::empty(),
                        text_style(
                            11.5,
                            if is_active {
                                FontWeight::SEMI_BOLD
                            } else {
                                FontWeight::NORMAL
                            },
                            if is_active {
                                palette.accent_text
                            } else {
                                meta_fg
                            },
                        ),
                        TextOptions {
                            overflow: TextOverflow::Ellipsis,
                            soft_wrap: false,
                            max_lines: Some(1),
                            min_lines: 1,
                        },
                    );
                },
            );
            if downloaded && data.can_save {
                Box(
                    Modifier::empty().test_tag(format!("audio-save-{message_id}")),
                    BoxSpec::new(),
                    move || {
                        VectorIconButton(
                            IconKind::Download,
                            IconButtonSpec::compact(Color::from_rgba_u8(0, 0, 0, 0), meta_fg, 30.0),
                            move || vm.get().on_export_media(chat, message_id),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn WebPageAttachment(data: WebPageViewData, palette: CrangramPalette) {
    let uri = local_uri_handler().current();
    let card_bg = if data.outgoing {
        palette.bubble_out_reply_bg
    } else {
        palette.code_bg
    };
    let bar_color = if data.outgoing {
        palette.bubble_out_reply_bar
    } else {
        palette.accent
    };
    let title_color = if data.outgoing {
        palette.bubble_out_link
    } else {
        palette.accent_text
    };
    if data.url.is_empty() {
        return;
    }
    let small = data.size == crangram_client::PreviewSize::Small;
    let message = data.message;
    let mut panel = Modifier::empty()
        .fill_max_width()
        .background(card_bg)
        .rounded_corners(8.0);
    if message.is_some() {
        let url = data.url.clone();
        panel = panel.clickable(move |_: Point| {
            if let Err(err) = uri.open_uri(&url) {
                log::warn!("failed to open webpage preview: {err}");
            }
        });
    }
    Row(
        panel.padding(8.0),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Box(
                Modifier::empty()
                    .width(3.0)
                    .height_in(34.0, 180.0)
                    .background(bar_color)
                    .rounded_corners(1.5),
                BoxSpec::new(),
                || {},
            );
            let site = data.site_name.clone();
            let title = data.title.clone().or_else(|| {
                (site.is_none() && data.description.is_none()).then(|| data.url.clone())
            });
            let desc = data.description.clone();
            let photo = data.photo_bytes.clone();
            let has_instant_view = data.has_instant_view;
            let on_instant_view = data.on_instant_view.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    if let Some(s) = &site {
                        TextWithOptions(
                            s.clone(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::BOLD, title_color),
                            single_line_options(),
                        );
                    }
                    if let Some(t) = &title {
                        TextWithOptions(
                            t.clone(),
                            Modifier::empty(),
                            text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            TextOptions {
                                overflow: TextOverflow::Ellipsis,
                                soft_wrap: true,
                                max_lines: Some(2),
                                min_lines: 1,
                            },
                        );
                    }
                    if let Some(d) = &desc {
                        TextWithOptions(
                            d.clone(),
                            Modifier::empty(),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                            TextOptions {
                                overflow: TextOverflow::Ellipsis,
                                soft_wrap: true,
                                max_lines: Some(3),
                                min_lines: 1,
                            },
                        );
                    }
                    if !small {
                        WebPhoto(
                            message,
                            &photo,
                            Modifier::empty()
                                .padding_each(0.0, 4.0, 0.0, 0.0)
                                .fill_max_width()
                                .height(136.0),
                        );
                    }
                    if has_instant_view
                        && let Some((_, message_id)) = message
                        && let Some(open_iv) = on_instant_view.clone()
                    {
                        PillButton(
                            "Instant View".to_owned(),
                            palette.surface_elevated,
                            title_color,
                            Modifier::empty()
                                .fill_max_width()
                                .padding_each(0.0, 4.0, 0.0, 0.0)
                                .test_tag(format!("instant-view-open-{message_id}")),
                            move || open_iv.call(),
                        );
                    }
                },
            );
            if small {
                WebPhoto(
                    message,
                    &data.photo_bytes,
                    Modifier::empty().width(60.0).height(60.0),
                );
            }
        },
    );
}

#[composable]
fn WebPhoto(message: Option<(ChatId, i64)>, photo: &Option<SharedBytes>, modifier: Modifier) {
    let Some(raw) = photo.as_ref().filter(|raw| !raw.is_empty()) else {
        return;
    };
    let (prefix, tag) = match message {
        Some((chat, id)) => (
            format!("wp-{}-{id}", chat.stable_key()),
            format!("link-photo-{id}"),
        ),
        None => ("wp-composer".to_owned(), "preview-photo".to_owned()),
    };
    let request = ImageRequest::bytes(content_image_key(&prefix, raw), raw.to_arc());
    Box(
        modifier.test_tag(tag).rounded_corners(7.0).clip_to_bounds(),
        BoxSpec::new(),
        move || {
            AsyncImage(
                request.clone(),
                Some("Link preview".to_string()),
                Modifier::empty().fill_max_size(),
                ContentScale::Crop,
                || {},
                |_| {},
            );
        },
    );
}

#[composable]
pub(crate) fn PollAttachment(
    data: PollViewData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let pending_multi = rememberMutableStateOf(Vec::<Vec<u8>>::new);
    let confirm_close = rememberMutableStateOf(|| false);
    let new_option_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let has_voted = data.options.iter().any(|o| o.chosen);
    let kind_label = match (
        data.closed,
        data.quiz,
        data.multiple_choice,
        data.public_voters,
    ) {
        (true, true, _, _) => "Final quiz results",
        (true, false, _, _) => "Final results",
        (false, true, _, true) => "Public quiz",
        (false, true, _, false) => "Anonymous quiz",
        (false, false, true, true) => "Public multi-choice poll",
        (false, false, true, false) => "Multi-choice poll",
        (false, false, false, true) => "Public poll",
        (false, false, false, false) => "Anonymous poll",
    };
    let hide_results = data.hide_results_until_close && !data.closed;
    let show_results = data.closed || (has_voted && !hide_results);
    let multi_pick_mode = data.multiple_choice && !data.closed && !has_voted;
    let revoting_blocked = data.quiz || data.revoting_disabled;
    let total = data.total_voters.max(0);
    let row_bg = if data.outgoing {
        palette.bubble_out_doc_bg
    } else {
        palette.code_bg
    };
    let bar_fill = if data.outgoing {
        palette.bubble_out_reply_bar
    } else {
        palette.accent
    };
    let chat = data.chat;
    let message_id = data.message_id;
    let closed = data.closed;
    let public_voters = data.public_voters;
    let quiz = data.quiz;
    let open_answers = data.open_answers && !closed && !quiz;
    let can_close = !closed && (data.outgoing || data.creator);
    let question_entities = data.question_entities.clone();
    let solution = data.solution.clone();
    let solution_entities = data.solution_entities.clone();
    let attached_media = data.attached_media.clone();
    let solution_media = data.solution_media.clone();

    Column(
        Modifier::empty().width_in(220.0, 320.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let pending_list = pending_multi.get();
            if let Some(ref media) = attached_media {
                PollEmbeddedMediaPreview(
                    chat,
                    message_id,
                    "q",
                    media,
                    "poll-attached-media",
                    palette,
                );
            }
            PollRichText(
                data.question.clone(),
                question_entities.clone(),
                PollTextInteraction::InteractiveLinks,
                Modifier::empty().test_tag("poll-question-text"),
                text_style(14.0, FontWeight::BOLD, palette.text_primary),
                palette,
                vm,
            );
            let subtitle = if hide_results {
                format!("{kind_label} · Results hidden until close")
            } else {
                format!("{kind_label} · {} votes", format_compact_u32(total as u32))
            };
            Text(
                subtitle,
                Modifier::empty().test_tag("poll-subtitle"),
                text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            for (opt_idx, opt) in data.options.iter().enumerate() {
                let opt_bytes = opt.option.clone();
                let opt_text = opt.text.clone();
                let opt_entities = opt.entities.clone();
                let opt_media = opt.media.clone();
                let chosen = opt.chosen;
                let correct = opt.correct;
                let picked_multi = multi_pick_mode && pending_list.iter().any(|o| o == &opt_bytes);
                let pct = if show_results && total > 0 {
                    let v = opt.voters.unwrap_or(0).max(0);
                    ((f64::from(v) / f64::from(total)) * 100.0).round() as u32
                } else {
                    0
                };
                let frac = (pct as f32 / 100.0).clamp(0.0, 1.0);
                let opt_accent = if show_results && quiz && correct {
                    palette.secret_text
                } else {
                    bar_fill
                };
                let filled = animateFloatAsState(frac, LiquidMotion::smooth(), "poll bar");
                let row_tint = animateColorAsState(
                    if picked_multi {
                        palette.accent_soft
                    } else {
                        row_bg
                    },
                    colour_shift(),
                    "poll row",
                )
                .get();
                let mut item_mod = Modifier::empty()
                    .fill_max_width()
                    .background(row_tint)
                    .rounded_corners(12.0)
                    .test_tag(format!("poll-opt-{opt_idx}"));
                let can_tap = !closed && !(revoting_blocked && has_voted);
                let option_tap = if can_tap {
                    let bytes_click = opt_bytes;
                    let cb = Callback::new(move || {
                        if multi_pick_mode {
                            let mut next = pending_multi.get_non_reactive();
                            if let Some(pos) = next.iter().position(|o| o == &bytes_click) {
                                next.remove(pos);
                            } else {
                                next.push(bytes_click.clone());
                            }
                            pending_multi.set(next);
                        } else {
                            let next_opts = if chosen {
                                Vec::new()
                            } else {
                                vec![bytes_click.clone()]
                            };
                            vm.get().on_vote_poll(chat, message_id, next_opts);
                        }
                    });
                    let row_cb = cb.clone();
                    item_mod = item_mod.clickable(move |_: Point| row_cb.call());
                    Some(cb)
                } else {
                    None
                };
                Column(
                    item_mod.padding_symmetric(10.0, 7.0),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                    move || {
                        let lbl = opt_text.clone();
                        let lbl_entities = opt_entities.clone();
                        let row_media = opt_media.clone();
                        let text_tap = option_tap.clone();
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                let checked =
                                    chosen || picked_multi || (show_results && quiz && correct);
                                AnimatedVisibility(
                                    checked,
                                    (fade_in() + scale_in(0.2) + expand_horizontally())
                                        .with_animation(LiquidMotion::snappy()),
                                    (fade_out() + scale_out(0.2) + shrink_horizontally())
                                        .with_animation(colour_shift()),
                                    move || {
                                        Box(
                                            Modifier::empty().padding_each(0.0, 0.0, 6.0, 0.0),
                                            BoxSpec::new(),
                                            move || VectorIcon(IconKind::Check, opt_accent, 13.0),
                                        );
                                    },
                                );
                                if let Some(media) = row_media.clone() {
                                    Box(
                                        Modifier::empty().padding_each(0.0, 0.0, 8.0, 0.0),
                                        BoxSpec::new(),
                                        move || {
                                            PollOptionMediaThumb(
                                                chat, message_id, opt_idx, &media, palette,
                                            );
                                        },
                                    );
                                }
                                PollRichText(
                                    lbl.clone(),
                                    lbl_entities.clone(),
                                    PollTextInteraction::InteractiveOption {
                                        on_non_link_tap: text_tap.clone(),
                                    },
                                    Modifier::empty()
                                        .weight(1.0)
                                        .test_tag(format!("poll-opt-text-{opt_idx}")),
                                    text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
                                    palette,
                                    vm,
                                );
                                if show_results {
                                    Text(
                                        format!("{pct}%"),
                                        Modifier::empty().padding_each(6.0, 0.0, 0.0, 0.0),
                                        text_style(11.5, FontWeight::BOLD, opt_accent),
                                    );
                                }
                            },
                        );
                        if show_results {
                            Canvas(
                                Modifier::empty().fill_max_width().height(4.0),
                                move |scope| {
                                    let size = scope.size();
                                    let frac = filled.get();
                                    let track =
                                        Rect::from_origin_size(Point { x: 0.0, y: 0.0 }, size);
                                    scope.draw_round_rect_at(
                                        track,
                                        Brush::solid(palette.divider),
                                        CornerRadii::uniform(2.0),
                                    );
                                    if frac > 0.0 {
                                        let fill_w = (size.width * frac).max(4.0);
                                        let fill = Rect::from_origin_size(
                                            Point { x: 0.0, y: 0.0 },
                                            Size {
                                                width: fill_w,
                                                height: size.height,
                                            },
                                        );
                                        scope.draw_round_rect_at(
                                            fill,
                                            Brush::solid(opt_accent),
                                            CornerRadii::uniform(2.0),
                                        );
                                    }
                                },
                            );
                        }
                    },
                );
            }
            if multi_pick_mode && !pending_list.is_empty() {
                let count = pending_list.len();
                PillButton(
                    format!("Vote ({count})"),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("poll-submit-vote"),
                    move || {
                        let chosen = pending_multi.get_non_reactive();
                        if !chosen.is_empty() {
                            vm.get().on_vote_poll(chat, message_id, chosen);
                            pending_multi.set(Vec::new());
                        }
                    },
                );
            }
            if open_answers {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("poll-add-option-row"),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        StyledTextField(
                            new_option_field,
                            InputFieldSpec::single_line("Add an option..."),
                            Modifier::empty()
                                .weight(1.0)
                                .test_tag("poll-add-option-input"),
                            palette,
                        );
                        PillButton(
                            "Add".to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty().test_tag("poll-add-option-btn"),
                            move || {
                                let text = new_option_field.text();
                                if !text.trim().is_empty() {
                                    vm.get().on_add_poll_answer(chat, message_id, text);
                                    new_option_field.set_text("");
                                }
                            },
                        );
                    },
                );
            }
            let show_voters = public_voters && show_results && total > 0;
            let show_retract = has_voted && !closed && !revoting_blocked;
            let show_refresh = !closed;
            if show_retract || show_voters || show_refresh || can_close {
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        if show_retract {
                            PillButton(
                                "Retract vote".to_string(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag("poll-retract-vote"),
                                move || vm.get().on_vote_poll(chat, message_id, Vec::new()),
                            );
                        }
                        if show_voters {
                            PillButton(
                                "Voters".to_string(),
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty().test_tag("poll-voters-btn"),
                                move || vm.get().on_open_poll_voters(chat, message_id, None),
                            );
                        }
                        if show_refresh {
                            PillButton(
                                "Refresh".to_string(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag("poll-refresh-btn"),
                                move || vm.get().on_refresh_poll_results(chat, message_id),
                            );
                        }
                        if can_close {
                            if confirm_close.get() {
                                PillButton(
                                    "Confirm stop".to_string(),
                                    palette.danger_red,
                                    palette.text_on_accent,
                                    Modifier::empty().test_tag("poll-close-confirm-btn"),
                                    move || {
                                        confirm_close.set(false);
                                        vm.get().on_close_poll(chat, message_id);
                                    },
                                );
                                PillButton(
                                    "Cancel".to_string(),
                                    palette.surface,
                                    palette.text_secondary,
                                    Modifier::empty().test_tag("poll-close-cancel-btn"),
                                    move || confirm_close.set(false),
                                );
                            } else {
                                PillButton(
                                    "Stop poll".to_string(),
                                    palette.danger_soft,
                                    palette.danger_red,
                                    Modifier::empty().test_tag("poll-close-btn"),
                                    move || confirm_close.set(true),
                                );
                            }
                        }
                    },
                );
            }
            if show_results && quiz && (solution.is_some() || solution_media.is_some()) {
                let expl = solution.clone();
                let expl_entities = solution_entities.clone();
                let expl_media = solution_media.clone();
                Column(
                    Modifier::empty()
                        .fill_max_width()
                        .background(row_bg)
                        .rounded_corners(8.0)
                        .padding_symmetric(9.0, 6.0)
                        .test_tag("poll-quiz-solution"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                    move || {
                        Text(
                            "Explanation",
                            Modifier::empty(),
                            text_style(11.0, FontWeight::BOLD, palette.accent_text),
                        );
                        if let Some(ref text) = expl {
                            PollRichText(
                                text.clone(),
                                expl_entities.clone(),
                                PollTextInteraction::InteractiveLinks,
                                Modifier::empty(),
                                text_style(12.0, FontWeight::NORMAL, palette.text_primary),
                                palette,
                                vm,
                            );
                        }
                        if let Some(ref media) = expl_media {
                            PollEmbeddedMediaPreview(
                                chat,
                                message_id,
                                "sol",
                                media,
                                "poll-solution-media",
                                palette,
                            );
                        }
                    },
                );
            }
        },
    );
}

#[composable]
fn PollEmbeddedMediaPreview(
    chat: ChatId,
    message_id: i64,
    slot_key: &'static str,
    media: &crangram_client::model::PollEmbeddedMedia,
    test_tag: &'static str,
    palette: CrangramPalette,
) {
    let label = media.file_name.as_deref().map_or_else(
        || media.kind_label.clone(),
        |name| format!("{} · {name}", media.kind_label),
    );
    if let Some(ref bytes) = media.preview_bytes
        && !bytes.is_empty()
    {
        let prefix = format!("poll-{slot_key}-{}-{message_id}", chat.stable_key());
        let request = ImageRequest::bytes(content_image_key(&prefix, bytes), bytes.to_arc());
        let alt = label;
        Column(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface)
                .rounded_corners(10.0)
                .clip_to_bounds()
                .test_tag(test_tag),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
            move || {
                AsyncImage(
                    request.clone(),
                    Some(alt.clone()),
                    Modifier::empty().fill_max_width().height(124.0),
                    ContentScale::Crop,
                    || {},
                    |_| {},
                );
                Text(
                    alt.clone(),
                    Modifier::empty().padding_symmetric(8.0, 4.0),
                    text_style(11.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            },
        );
    } else {
        Row(
            Modifier::empty()
                .fill_max_width()
                .background(palette.surface)
                .rounded_corners(8.0)
                .padding_symmetric(8.0, 6.0)
                .test_tag(test_tag),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                VectorIcon(IconKind::Photo, palette.accent_text, 14.0);
                Text(
                    label.clone(),
                    Modifier::empty().weight(1.0),
                    text_style(11.5, FontWeight::MEDIUM, palette.text_primary),
                );
            },
        );
    }
}

#[composable]
fn PollOptionMediaThumb(
    chat: ChatId,
    message_id: i64,
    opt_idx: usize,
    media: &crangram_client::model::PollEmbeddedMedia,
    palette: CrangramPalette,
) {
    let tag = format!("poll-option-media-{opt_idx}");
    let label = media
        .file_name
        .clone()
        .unwrap_or_else(|| media.kind_label.clone());
    if let Some(ref bytes) = media.preview_bytes
        && !bytes.is_empty()
    {
        let prefix = format!("poll-opt-{opt_idx}-{}-{message_id}", chat.stable_key());
        let request = ImageRequest::bytes(content_image_key(&prefix, bytes), bytes.to_arc());
        Box(
            Modifier::empty()
                .size_points(34.0, 34.0)
                .rounded_corners(6.0)
                .clip_to_bounds()
                .test_tag(tag),
            BoxSpec::new(),
            move || {
                AsyncImage(
                    request.clone(),
                    Some(label.clone()),
                    Modifier::empty().fill_max_size(),
                    ContentScale::Crop,
                    || {},
                    |_| {},
                );
            },
        );
    } else {
        Text(
            label,
            Modifier::empty()
                .background(palette.accent_soft)
                .rounded_corners(6.0)
                .padding_symmetric(6.0, 2.0)
                .test_tag(tag),
            text_style(10.5, FontWeight::MEDIUM, palette.accent_text),
        );
    }
}

#[derive(Clone, PartialEq)]
enum PollTextInteraction {
    InteractiveLinks,
    InteractiveOption { on_non_link_tap: Option<Callback> },
}

#[composable]
fn PollRichText(
    text: String,
    entities: Vec<TextSpan>,
    interaction: PollTextInteraction,
    modifier: Modifier,
    style: cranpose::text::TextStyle,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if entities.is_empty() {
        Text(text, modifier, style);
        return;
    }
    let has_links = entities
        .iter()
        .any(|span| matches!(span.kind, TextStyleKind::Link(_)));
    let annotated = build_poll_annotated(&text, &entities, palette, vm);
    if !has_links {
        Text(annotated, modifier, style);
        return;
    }
    let uri = local_uri_handler().current();
    match interaction {
        PollTextInteraction::InteractiveLinks => {
            LinkedText(annotated, modifier, style, move |url| {
                if url.starts_with("https://") || url.starts_with("http://") {
                    let _ = uri.open_uri(url);
                }
            });
        }
        PollTextInteraction::InteractiveOption { on_non_link_tap } => {
            let text_for_links = annotated.clone();
            let text_for_semantics = annotated.clone();
            let uri_sem = Rc::clone(&uri);
            let modifier = modifier.stable_semantics(move |config| {
                for link in text_for_semantics.get_link_annotations(0, text_for_semantics.len()) {
                    let shown = text_for_semantics
                        .text()
                        .get(link.range.clone())
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    match &link.item {
                        LinkAnnotation::Url(url) => {
                            let label = format!("Open {}", shown.unwrap_or(url));
                            let target = url.clone();
                            let uri_click = Rc::clone(&uri_sem);
                            config
                                .custom_actions
                                .push(cranpose::SemanticsCustomAction::new(label, move || {
                                    if target.starts_with("https://")
                                        || target.starts_with("http://")
                                    {
                                        let _ = uri_click.open_uri(&target);
                                    }
                                }));
                        }
                        LinkAnnotation::Clickable { tag, handler } => {
                            let label = format!("Open {}", shown.unwrap_or(tag));
                            let handler = Rc::clone(handler);
                            config
                                .custom_actions
                                .push(cranpose::SemanticsCustomAction::new(label, move || {
                                    handler();
                                }));
                        }
                    }
                }
            });
            ClickableText(annotated, modifier, style, move |offset| {
                let mut opened_link = false;
                for ann in text_for_links
                    .get_link_annotations(offset, offset + 1)
                    .into_iter()
                    .filter(|ann| ann.range.contains(&offset))
                {
                    opened_link = true;
                    match &ann.item {
                        LinkAnnotation::Url(url) => {
                            if url.starts_with("https://") || url.starts_with("http://") {
                                let _ = uri.open_uri(url);
                            }
                        }
                        LinkAnnotation::Clickable { handler, .. } => handler(),
                    }
                }
                if !opened_link && let Some(tap) = &on_non_link_tap {
                    tap.call();
                }
            });
        }
    }
}

fn build_poll_annotated(
    text: &str,
    entities: &[TextSpan],
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) -> AnnotatedString {
    let links: Vec<(usize, usize, LinkAnnotation)> = entities
        .iter()
        .filter_map(|span| {
            let end = span.end.min(text.len());
            let start = span.start.min(end);
            if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                return None;
            }
            match &span.kind {
                TextStyleKind::Link(url) => {
                    if crangram_client::parse_telegram_link(url).is_some() {
                        let target = url.clone();
                        Some((
                            start,
                            end,
                            LinkAnnotation::Clickable {
                                tag: format!("poll-tglink-{start}"),
                                handler: Rc::new(move || {
                                    vm.get().on_open_telegram_link(target.clone());
                                }),
                            },
                        ))
                    } else {
                        Some((start, end, LinkAnnotation::Url(url.clone())))
                    }
                }
                _ => None,
            }
        })
        .collect();
    annotated_body(text, entities, palette, links)
}

pub(crate) fn annotated_body(
    text: &str,
    entities: &[TextSpan],
    palette: CrangramPalette,
    mut links: Vec<(usize, usize, LinkAnnotation)>,
) -> AnnotatedString {
    links.sort_by_key(|(start, _, _)| *start);

    let mut builder = AnnotatedString::builder();
    let mut cursor = 0usize;
    for (start, end, annotation) in links {
        if start < cursor {
            continue;
        }
        if start > cursor {
            builder = builder.append(&text[cursor..start]);
        }
        builder = builder.with_link(annotation, |b| b.append(&text[start..end]));
        cursor = end;
    }
    if cursor < text.len() {
        builder = builder.append(&text[cursor..]);
    }
    for span in entities {
        let end = span.end.min(text.len());
        let start = span.start.min(end);
        if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        let span_style = crate::message_content::document_entity_style(&span.kind, palette);
        builder = builder.add_style(span_style, start..end);
    }
    builder.to_annotated_string()
}

#[composable]
pub(crate) fn ContactAttachment(
    name: String,
    phone: String,
    outgoing: bool,
    palette: CrangramPalette,
) {
    let card_bg = if outgoing {
        palette.bubble_out_doc_bg
    } else {
        palette.code_bg
    };
    let color_idx = name.bytes().fold(0u8, u8::wrapping_add) % 8;
    Row(
        Modifier::empty()
            .width_in(190.0, 260.0)
            .background(card_bg)
            .rounded_corners(10.0)
            .padding(8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Avatar(
                name.clone(),
                AvatarSpec {
                    color_index: color_idx,
                    size: 38.0,
                    online: false,
                    is_secret: false,
                    ring_color: card_bg,
                    cache_key: None,
                    image_bytes: None,
                },
                palette,
            );
            let n = name.clone();
            let p = phone.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        n.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    if !p.is_empty() {
                        TextWithOptions(
                            p.clone(),
                            Modifier::empty(),
                            text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                            single_line_options(),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
pub(crate) fn GeoPointAttachment(lat: f64, lon: f64, palette: CrangramPalette) {
    let uri = local_uri_handler().current();
    let maps_url = format!("https://maps.google.com/?q={lat:.5},{lon:.5}");
    Column(
        Modifier::empty()
            .background(palette.code_bg)
            .rounded_corners(10.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Location, palette.accent_text, 15.0);
                    Text(
                        format!("{lat:.5}, {lon:.5}"),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                },
            );
            let url = maps_url.clone();
            let u = Rc::clone(&uri);
            Text(
                "Open in Maps",
                Modifier::empty()
                    .clickable(move |_: Point| {
                        if let Err(err) = u.open_uri(&url) {
                            log::warn!("failed to open geo URL: {err}");
                        }
                    })
                    .padding_vertical(2.0),
                link_style(12.0, palette.accent_text),
            );
        },
    );
}

#[composable]
pub(crate) fn VenueAttachment(data: VenueViewData, palette: CrangramPalette) {
    let uri = local_uri_handler().current();
    let maps_url = format!("https://maps.google.com/?q={:.5},{:.5}", data.lat, data.lon);
    Column(
        Modifier::empty()
            .width_in(190.0, 280.0)
            .background(palette.code_bg)
            .rounded_corners(10.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
        move || {
            let title = data.title.clone();
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Location, palette.accent_text, 15.0);
                    Text(
                        if title.is_empty() {
                            "Venue".to_string()
                        } else {
                            title.clone()
                        },
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                },
            );
            if !data.address.is_empty() {
                Text(
                    data.address.clone(),
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            let url = maps_url.clone();
            let u = Rc::clone(&uri);
            Text(
                "Open in Maps",
                Modifier::empty()
                    .clickable(move |_: Point| {
                        if let Err(err) = u.open_uri(&url) {
                            log::warn!("failed to open venue URL: {err}");
                        }
                    })
                    .padding_vertical(2.0),
                link_style(12.0, palette.accent_text),
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct GeoLiveViewData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) sent_date: i64,
    pub(crate) lat: f64,
    pub(crate) lon: f64,
    pub(crate) period_secs: i32,
    pub(crate) proximity_radius: Option<i32>,
    pub(crate) outgoing: bool,
}

#[composable]
pub(crate) fn GeoLiveAttachment(
    data: GeoLiveViewData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let uri = local_uri_handler().current();
    let maps_url = format!("https://maps.google.com/?q={:.5},{:.5}", data.lat, data.lon);
    let deadline = crangram_client::live_location_deadline(data.sent_date, data.period_secs);
    let indefinite = data.period_secs == crangram_client::LIVE_LOCATION_UNTIL_STOPPED;
    let active = crate::deadline::rememberBeforeDeadline(deadline) || indefinite;
    use crangram_client::client::DeviceLocationState;
    let owner = if active && data.outgoing && data.message_id > 0 {
        vm.get()
            .file_accounts()
            .collectAsStateWithLifecycle()
            .read(|a| a.active_account)
    } else {
        None
    };
    let stopping = if let Some(account) = owner {
        vm.get()
            .device_locations()
            .collectAsStateWithLifecycle()
            .read(|s| {
                s.state(account, data.chat, data.message_id)
                    .filter(|state| state.stopping())
            })
    } else {
        None
    };
    let editable = owner.filter(|_| stopping.is_none());
    let editing = key((data.chat, data.message_id, editable), || {
        rememberMutableStateOf(|| false)
    });
    let extending = key(
        (data.chat, data.message_id, data.period_secs, editable),
        || rememberMutableStateOf(|| false),
    );
    let mins = (data.period_secs.max(0) / 60).max(1);
    let header_label = if let Some(state) = stopping {
        format!(
            "Live Location · {}",
            crate::live_location_bar::share_status(state)
        )
    } else if indefinite {
        "Live Location · Until stopped".to_owned()
    } else if deadline.is_none() {
        "Live Location · Stopped".to_owned()
    } else if !active {
        "Live Location · Expired".to_owned()
    } else if mins >= 60 && mins % 60 == 0 {
        format!("Live Location ({}h)", mins / 60)
    } else {
        format!("Live Location ({mins}m)")
    };
    let icon_color = if active && stopping.is_none() {
        palette.secret_green
    } else {
        palette.text_muted
    };
    Column(
        crate::glass::row(
            Modifier::empty().width_in(190.0, 280.0),
            14.0,
            palette.surface,
        )
        .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let title = header_label.clone();
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Location, icon_color, 15.0);
                    Text(
                        title.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                },
            );
            Text(
                format!("{:.5}, {:.5}", data.lat, data.lon),
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            if active && let Some(radius) = data.proximity_radius.filter(|&r| r > 0) {
                Text(
                    format!(
                        "Arrival alert: within {}",
                        crangram_client::format_proximity_radius(radius)
                    ),
                    Modifier::empty()
                        .test_tag(format!("geo-live-proximity-badge-{}", data.message_id)),
                    text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                );
            }
            let url_row = maps_url.clone();
            let uri_row = Rc::clone(&uri);
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(12.0)
                    .cross_axis_spacing(6.0),
                move || {
                    let url = url_row.clone();
                    let u = Rc::clone(&uri_row);
                    PillButton(
                        "Open in Maps".into(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty(),
                        move || {
                            if let Err(err) = u.open_uri(&url) {
                                log::warn!("failed to open live geo URL: {err}");
                            }
                        },
                    );
                    if let Some(account) = editable {
                        PillButton(
                            "Update".into(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty()
                                .test_tag(format!("geo-live-edit-{}", data.message_id)),
                            move || editing.set(true),
                        );
                        if !indefinite {
                            PillButton(
                                if extending.get() {
                                    "Cancel".into()
                                } else {
                                    "Extend".into()
                                },
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty()
                                    .test_tag(format!("geo-live-extend-{}", data.message_id)),
                                move || extending.set(!extending.get_non_reactive()),
                            );
                        }
                        if data.proximity_radius.is_some_and(|r| r > 0) {
                            PillButton(
                                "Cancel Alert".into(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty().test_tag(format!(
                                    "geo-live-proximity-clear-{}",
                                    data.message_id
                                )),
                                move || {
                                    vm.get().on_update_live_location(
                                        account,
                                        data.chat,
                                        data.message_id,
                                        crangram_client::LiveLocationAction::Update {
                                            lat: data.lat,
                                            lon: data.lon,
                                            heading: None,
                                            proximity_radius: Some(0),
                                        },
                                    );
                                },
                            );
                        }
                    }
                    if let Some(account) = owner.filter(|_| {
                        stopping.is_none() || stopping == Some(DeviceLocationState::Retry)
                    }) {
                        PillButton(
                            if stopping.is_some() {
                                "Retry Stop".into()
                            } else {
                                "Stop Sharing".into()
                            },
                            palette.danger_soft,
                            palette.danger_red,
                            Modifier::empty()
                                .test_tag(format!("geo-live-stop-{}", data.message_id)),
                            move || {
                                vm.get().on_update_live_location(
                                    account,
                                    data.chat,
                                    data.message_id,
                                    crangram_client::LiveLocationAction::Stop,
                                );
                            },
                        );
                    }
                },
            );
            if let Some(account) = editable
                && !indefinite
                && extending.get()
            {
                LiveLocationExtensions(data, palette, vm, extending, account);
            }
        },
    );
    if let Some(account) = editable
        && editing.get()
    {
        ViewModelStoreOwner(move || {
            crate::location_contact_dialog::LocationPickerDialog(
                data.chat,
                crate::location_contact_dialog::LocationTarget::Update {
                    account,
                    message_id: data.message_id,
                    lat: data.lat,
                    lon: data.lon,
                    proximity_radius: data.proximity_radius,
                },
                vm,
                palette,
                Callback::new(move || editing.set(false)),
            );
        });
    }
}

#[composable]
fn LiveLocationExtensions(
    data: GeoLiveViewData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    extending: cranpose::prelude::MutableState<bool>,
    account: crangram_client::AccountKey,
) {
    let confirm = rememberMutableStateOf(|| false);
    let apply = move |period_secs| {
        vm.get().on_update_live_location(
            account,
            data.chat,
            data.message_id,
            crangram_client::LiveLocationAction::Extend { period_secs },
        );
        extending.set(false);
    };
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            let now = cranpose_services::unix_time_secs() as i64;
            for (label, delta, tag) in crate::location_contact_dialog::LIVE_DURATION_PRESETS {
                let forever = delta == crangram_client::LIVE_LOCATION_UNTIL_STOPPED;
                let total = if forever {
                    delta
                } else {
                    let Some(total) = data.period_secs.checked_add(delta) else {
                        continue;
                    };
                    if total == crangram_client::LIVE_LOCATION_UNTIL_STOPPED {
                        continue;
                    }
                    total
                };
                if !crangram_client::can_extend_live_location(
                    data.sent_date,
                    data.period_secs,
                    total,
                    now,
                ) {
                    continue;
                }
                PillButton(
                    if forever {
                        label.into()
                    } else {
                        format!("+{label}")
                    },
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty()
                        .test_tag(format!("geo-live-extend-{}-{tag}", data.message_id)),
                    move || {
                        if forever {
                            confirm.set(true);
                        } else {
                            apply(total);
                        }
                    },
                );
            }
        },
    );
    crate::widgets::ConfirmActionDialog(
        confirm,
        "geo-live-indefinite",
        "Keep sharing your live location in this chat until you stop it?",
        "Share Until Stopped",
        palette,
        move || apply(crangram_client::LIVE_LOCATION_UNTIL_STOPPED),
    );
}

const OFFICIAL_UPDATE_RELEASES_URL: &str =
    "https://github.com/samoylenkodmitry/crangram/releases/latest";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct UnsupportedViewData {
    pub(crate) message_id: i64,
    pub(crate) outgoing: bool,
}

#[composable]
pub(crate) fn UnsupportedAttachment(data: UnsupportedViewData, palette: CrangramPalette) {
    let message_id = data.message_id;
    let uri = local_uri_handler().current();
    let update_feedback = rememberMutableStateOf(|| Option::<String>::None);
    let card_bg = if data.outgoing {
        palette.bubble_out_doc_bg
    } else {
        palette.code_bg
    };
    let badge_color = if data.outgoing {
        palette.bubble_out_link
    } else {
        palette.accent_text
    };
    Column(
        Modifier::empty()
            .width_in(210.0, 310.0)
            .background(card_bg)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("unsupported-message-card-{message_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "UPDATE REQUIRED",
                Modifier::empty(),
                text_style(10.5, FontWeight::BOLD, badge_color),
            );
            Text(
                "Unsupported message",
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Text(
                "This message uses a newer Telegram feature. Update CranGram to view it.",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            let uri_primary = Rc::clone(&uri);
            let uri_releases = Rc::clone(&uri);
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(8.0)
                    .cross_axis_spacing(6.0),
                move || {
                    let uri_btn = Rc::clone(&uri_primary);
                    PillButton(
                        "Update CranGram".into(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().test_tag(format!("unsupported-update-btn-{message_id}")),
                        move || {
                            let release_source = cranpose_services::GitHubReleaseUpdate::new(
                                "samoylenkodmitry/crangram",
                                env!("CARGO_PKG_VERSION"),
                                "",
                            );
                            if cranpose_services::app_update_checks_supported()
                                && cranpose_services::check_for_app_update(&release_source).is_ok()
                            {
                                update_feedback
                                    .set(Some("Checking for CranGram updates…".to_owned()));
                            } else if let Err(err) = uri_btn.open_uri(OFFICIAL_UPDATE_RELEASES_URL)
                            {
                                update_feedback
                                    .set(Some(format!("Could not open update link: {err}")));
                            } else {
                                update_feedback.set(Some(
                                    "Opened official CranGram releases page.".to_owned(),
                                ));
                            }
                        },
                    );
                    let uri_link = Rc::clone(&uri_releases);
                    PillButton(
                        "Official Releases".into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty()
                            .test_tag(format!("unsupported-releases-link-{message_id}")),
                        move || {
                            if let Err(err) = uri_link.open_uri(OFFICIAL_UPDATE_RELEASES_URL) {
                                update_feedback
                                    .set(Some(format!("Could not open update link: {err}")));
                            }
                        },
                    );
                },
            );
            if let Some(msg) = update_feedback.get() {
                Text(
                    msg,
                    Modifier::empty().test_tag(format!("unsupported-update-feedback-{message_id}")),
                    text_style(11.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }
        },
    );
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SuggestedProfilePhotoViewData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) photo_id: i64,
    pub(crate) access_hash: i64,
    pub(crate) file_reference: Vec<u8>,
    pub(crate) accepted: bool,
    pub(crate) outgoing: bool,
}

#[composable]
pub(crate) fn SuggestedProfilePhotoAttachment(
    data: SuggestedProfilePhotoViewData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let card_bg = if data.outgoing {
        palette.bubble_out_doc_bg
    } else {
        palette.code_bg
    };
    let badge_color = if data.outgoing {
        palette.bubble_out_link
    } else {
        palette.accent_text
    };
    let message_id = data.message_id;
    let chat = data.chat;
    let photo_id = data.photo_id;
    let access_hash = data.access_hash;
    let file_reference = data.file_reference;
    let accepted = data.accepted;
    let outgoing = data.outgoing;
    Column(
        Modifier::empty()
            .width_in(210.0, 310.0)
            .background(card_bg)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("suggested-photo-card-{message_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "PROFILE PHOTO SUGGESTION",
                Modifier::empty(),
                text_style(10.5, FontWeight::BOLD, badge_color),
            );
            Text(
                if outgoing {
                    "You suggested a new profile photo."
                } else if accepted {
                    "You applied this suggested profile photo."
                } else {
                    "A contact suggested this photo for your profile."
                },
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
            );
            if !outgoing && !accepted {
                let file_ref = file_reference.clone();
                PillButton(
                    "Set as Profile Photo".into(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("suggested-photo-accept-{message_id}")),
                    move || {
                        vm.get().on_accept_suggested_profile_photo(
                            chat,
                            message_id,
                            photo_id,
                            access_hash,
                            file_ref.clone(),
                        );
                    },
                );
            } else if accepted {
                Text(
                    "Applied to your profile",
                    Modifier::empty().test_tag(format!("suggested-photo-accepted-{message_id}")),
                    text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                );
            }
        },
    );
}

#[composable]
pub(crate) fn InfoCardAttachment(data: InfoCardViewData, palette: CrangramPalette) {
    let card_bg = if data.outgoing {
        palette.bubble_out_doc_bg
    } else {
        palette.code_bg
    };
    let badge_color = if data.outgoing {
        palette.bubble_out_link
    } else {
        palette.accent_text
    };
    Column(
        Modifier::empty()
            .width_in(190.0, 300.0)
            .background(card_bg)
            .rounded_corners(10.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                data.badge.clone(),
                Modifier::empty(),
                text_style(10.5, FontWeight::BOLD, badge_color),
            );
            if !data.title.is_empty() {
                Text(
                    data.title.clone(),
                    Modifier::empty(),
                    text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                );
            }
            if !data.subtitle.is_empty() {
                Text(
                    data.subtitle.clone(),
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
        },
    );
}
