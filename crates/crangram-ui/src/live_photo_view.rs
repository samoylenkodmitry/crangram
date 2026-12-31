//! Live / Motion Photo message bubble renderer (`L565`) supporting Still, Motion, and Loop modes.

use crangram_client::{ChatId, LivePhotoMode, SharedBytes};
use cranpose::{
    AsyncImage,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, ContentScale, ImageRequest, LinearArrangement,
        Modifier, Point, Row, RowSpec, Text, VerticalAlignment, composable, rememberMutableStateOf,
    },
    text::FontWeight,
};

use crate::{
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
    pub(crate) has_video: bool,
    pub(crate) caption: String,
    pub(crate) downloading: bool,
    pub(crate) spoiler: bool,
    pub(crate) max_width: f32,
}

#[composable]
pub(crate) fn LivePhotoAttachment(data: LivePhotoViewData, palette: CrangramPalette) {
    let mode_state = rememberMutableStateOf(|| data.initial_mode);
    let playing_once = rememberMutableStateOf(|| false);
    let revealed = rememberMutableStateOf(|| !data.spoiler);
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
    let status_text = match (active_mode, playing_once.get()) {
        (LivePhotoMode::Still, _) => "Still photo".to_owned(),
        (LivePhotoMode::Loop, _) => format!("LOOP · {}s motion", data.duration_secs),
        (LivePhotoMode::Motion, true) => format!("LIVE PLAYING · {}s", data.duration_secs),
        (LivePhotoMode::Motion, false) => format!("LIVE · tap to play ({}s)", data.duration_secs),
    };
    let img_bytes = data.bytes;
    let caption = data.caption;
    let downloading = data.downloading;
    let has_video = data.has_video;
    let _chat = data.chat;

    Column(
        Modifier::empty()
            .width(width)
            .test_tag(format!("live-photo-card-{msg_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let img_bytes = img_bytes.clone();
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
                        } else if active_mode == LivePhotoMode::Motion {
                            playing_once.set(!playing_once.get_non_reactive());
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
                            } else if has_video {
                                "Live Photo ready"
                            } else {
                                "Live Photo"
                            },
                            Modifier::empty(),
                            text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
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
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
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
                            Modifier::empty().weight(1.0).test_tag(&tag),
                            move || {
                                mode_state.set(mode);
                                playing_once.set(mode == LivePhotoMode::Loop);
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
