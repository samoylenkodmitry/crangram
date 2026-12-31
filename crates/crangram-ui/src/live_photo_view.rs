//! Live / Motion Photo message bubble renderer (`L565`) supporting Still, Motion, and Loop modes.

use crangram_client::{ChatId, LivePhotoMode, SharedBytes};
use cranpose::{
    AsyncImage,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, ContentScale, ImageRequest, LinearArrangement,
        Modifier, Point, Text, composable, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    message_content::LightboxPhoto,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, content_image_key},
};

#[derive(Clone, PartialEq)]
pub(crate) struct LivePhotoViewData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) bytes: Option<SharedBytes>,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) duration_secs: i32,
    pub(crate) initial_mode: LivePhotoMode,
    pub(crate) video_bytes: Option<SharedBytes>,
    pub(crate) caption: String,
    pub(crate) downloading: bool,
    pub(crate) spoiler: bool,
    pub(crate) max_width: f32,
}

#[composable]
pub(crate) fn LivePhotoAttachment(
    data: LivePhotoViewData,
    lightbox: cranpose::prelude::MutableState<Option<LightboxPhoto>>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let mode_state = rememberMutableStateOf(|| data.initial_mode);
    let playing_once = rememberMutableStateOf(|| false);
    let revealed = crate::media_cards::rememberMediaReveal(
        data.chat,
        data.message_id,
        data.spoiler,
        data.bytes.as_ref(),
    );
    let error = rememberMutableStateOf(|| false);
    let active_mode = mode_state.get();
    let is_revealed = revealed.get();
    let msg_id = data.message_id;
    let width = data.max_width.clamp(160.0, 280.0);
    let aspect = if data.width > 0 && data.height > 0 {
        (data.height as f32 / data.width as f32).clamp(0.55, 1.35)
    } else {
        0.72
    };
    let height = (width * aspect).clamp(110.0, 240.0);
    let duration = if data.duration_secs > 0 {
        format!("{}s", data.duration_secs)
    } else {
        String::new()
    };
    let motion = data.video_bytes;
    let has_motion = motion.is_some();
    let downloading = data.downloading;
    let chat = data.chat;
    let request = move || {
        error.set(false);
        if !has_motion && !downloading {
            vm.get().on_download_document(chat, msg_id);
        }
    };
    let play = is_revealed && (active_mode == LivePhotoMode::Loop || playing_once.get());
    let available = data.bytes.as_ref().is_some_and(|bytes| !bytes.is_empty());
    let status_text = match active_mode {
        LivePhotoMode::Still if available && is_revealed => "Still photo · tap to open".to_owned(),
        LivePhotoMode::Still => "Still photo".to_owned(),
        _ if !is_revealed => "Live Photo".to_owned(),
        _ if error.get() => "Playback failed · tap to retry".to_owned(),
        _ if downloading => "Downloading motion…".to_owned(),
        _ if play && !has_motion => "Tap to retry motion".to_owned(),
        LivePhotoMode::Loop if !duration.is_empty() => format!("LOOP · {duration} motion"),
        LivePhotoMode::Loop => "LOOP".to_owned(),
        LivePhotoMode::Motion if play => "LIVE · tap to stop".to_owned(),
        LivePhotoMode::Motion if !duration.is_empty() => format!("LIVE · tap to play ({duration})"),
        LivePhotoMode::Motion => "LIVE · tap to play".to_owned(),
    };
    let img_bytes = data.bytes;
    let caption = data.caption;

    Column(
        Modifier::empty()
            .width(width)
            .test_tag(format!("live-photo-card-{msg_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let img_bytes = img_bytes.clone();
            let motion = motion.clone();
            let status_text = status_text.clone();
            Box(
                Modifier::empty()
                    .width(width)
                    .height(height)
                    .rounded_corners(12.0)
                    .background(palette.surface_elevated)
                    .clip_to_bounds()
                    .clickable(move |_: Point| {
                        if !is_revealed {
                            revealed.set(true);
                            if active_mode == LivePhotoMode::Loop {
                                request();
                            }
                        } else if active_mode == LivePhotoMode::Still {
                            if available {
                                lightbox.set(Some(LightboxPhoto {
                                    chat,
                                    message_id: msg_id,
                                }));
                            }
                        } else {
                            if active_mode == LivePhotoMode::Motion {
                                playing_once.set(!play || !has_motion || error.get_non_reactive());
                            }
                            request();
                        }
                    })
                    .test_tag(format!("live-photo-surface-{msg_id}")),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    if !is_revealed {
                        Text(
                            "Tap to reveal Live Photo",
                            Modifier::empty(),
                            text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        );
                    } else if let Some(bytes) = img_bytes.as_ref() {
                        let req = ImageRequest::bytes(
                            content_image_key("live-photo", bytes),
                            bytes.to_arc(),
                        );
                        AsyncImage(
                            req,
                            Some("Live Photo".to_owned()),
                            Modifier::empty().fill_max_size(),
                            ContentScale::Crop,
                            || {},
                            |_| {},
                        );
                    } else {
                        Text(
                            if downloading {
                                "Downloading Live Photo…"
                            } else {
                                "Live Photo"
                            },
                            Modifier::empty(),
                            text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    }
                    if play
                        && !error.get()
                        && let Some(bytes) = &motion
                    {
                        crate::media_player::LivePhotoSurface(
                            bytes.clone(),
                            msg_id,
                            active_mode,
                            playing_once,
                            error,
                        );
                    }
                    let badge_text = status_text.clone();
                    Box(
                        Modifier::empty()
                            .align(Alignment::TOP_START)
                            .padding(6.0)
                            .rounded_corners(8.0)
                            .background(palette.sidebar_bg)
                            .padding_symmetric(6.0, 2.0)
                            .test_tag(format!("live-photo-badge-{msg_id}")),
                        BoxSpec::new(),
                        move || {
                            Text(
                                badge_text.clone(),
                                Modifier::empty(),
                                text_style(10.5, FontWeight::BOLD, palette.accent_text),
                            );
                        },
                    );
                },
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(4.0)
                    .cross_axis_spacing(4.0),
                move || {
                    for mode in LivePhotoMode::ALL {
                        let selected = mode == active_mode;
                        let tag =
                            format!("live-photo-mode-{}-{msg_id}", mode.label().to_lowercase());
                        PillButton(
                            mode.label().to_owned(),
                            if selected {
                                palette.accent
                            } else {
                                palette.surface
                            },
                            if selected {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().test_tag(&tag),
                            move || {
                                mode_state.set(mode);
                                playing_once.set(false);
                                error.set(false);
                                if is_revealed && mode == LivePhotoMode::Loop {
                                    request();
                                }
                            },
                        );
                    }
                },
            );
            if !caption.is_empty() {
                Text(
                    caption.clone(),
                    Modifier::empty(),
                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
        },
    );
}
