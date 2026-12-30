// Multi-photo/video Telegram media album bubble (`grouped_id`).

use std::{collections::BTreeSet, rc::Rc, sync::Arc};

use crangram_client::model::{ChatId, ChatMessage, DeliveryState, MessageAttachment};
use cranpose::{
    AsyncImage, MutableState,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Color, Column, ColumnSpec, ContentScale,
        HorizontalAlignment, ImageRequest, LinearArrangement, Modifier, Point, RoundedCornerShape,
        Row, RowSpec, Text, composable, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconKind, VectorIcon},
    message_content::{
        LightboxPhoto, MessageMetaRow, ReactionsStrip, RichMessageBody, VoiceMeta,
        rememberFirstReactions,
    },
    motion::ring_colour,
    presentation::{ChatViewModel, MediaPlayerViewModel, VideoPlayRequest},
    theme::{CrangramPalette, text_style},
    widgets::{GlassHairline, IdCallback, content_image_key, format_duration},
};

#[derive(Clone, PartialEq)]
pub(crate) struct AlbumBubbleData {
    pub(crate) chat_id: ChatId,
    pub(crate) items: Arc<[ChatMessage]>,
    pub(crate) is_group: bool,
    pub(crate) grouped_with_prev: bool,
    pub(crate) grouped_with_next: bool,
    pub(crate) highlighted: bool,
    pub(crate) bubble_max_w: f32,
    pub(crate) media_vm: Handle<MediaPlayerViewModel>,
    pub(crate) on_open_actions: IdCallback,
}

#[composable]
pub(crate) fn MediaAlbumBubble(
    data: AlbumBubbleData,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    lightbox_photo: MutableState<Option<LightboxPhoto>>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let Some(first) = data.items.first() else {
        return;
    };
    let last = data.items.last().unwrap_or(first);
    let outgoing = first.outgoing;
    let first_id = first.id;
    let bubble_bg = if outgoing {
        palette.bubble_out
    } else {
        palette.bubble_in
    };
    let meta_color = if outgoing {
        palette.bubble_out_meta
    } else {
        palette.text_muted
    };
    let alignment = if outgoing {
        LinearArrangement::End
    } else {
        LinearArrangement::Start
    };
    let delivery_icon = match last.delivery {
        DeliveryState::Pending => IconKind::Clock,
        DeliveryState::Sent => IconKind::Check,
        DeliveryState::Read => IconKind::DoubleCheck,
        DeliveryState::Failed | DeliveryState::Unconfirmed => IconKind::Alert,
    };
    let delivery_color = if matches!(
        last.delivery,
        DeliveryState::Failed | DeliveryState::Unconfirmed
    ) {
        palette.danger_red
    } else {
        meta_color
    };
    let bubble_shape = if outgoing {
        let tr = if data.grouped_with_prev { 4.0 } else { 16.0 };
        RoundedCornerShape::new(16.0, tr, 4.0, 16.0)
    } else {
        let tl = if data.grouped_with_prev { 4.0 } else { 16.0 };
        RoundedCornerShape::new(tl, 16.0, 16.0, 4.0)
    };

    let album_width = (data.bubble_max_w - 20.0).clamp(210.0, 340.0);
    let caption_msg = data.items.iter().find(|m| !m.text.is_empty()).cloned();
    let comments_info = data
        .items
        .iter()
        .find_map(|m| m.comments.map(|info| (m.id, info)));
    let reactions_info = data
        .items
        .iter()
        .find(|m| !m.reactions.is_empty())
        .map(|m| (m.id, m.reactions.clone()));
    let action_msg_id = caption_msg.as_ref().map_or(first_id, |m| m.id);
    let on_open_actions = data.on_open_actions.clone();
    let meta = VoiceMeta {
        time_label: last.time_label.clone(),
        edited: data.items.iter().any(|m| m.edited),
        ttl_remaining_secs: last.ttl_remaining_secs,
        views: last.views.or(first.views),
        post_author: last
            .post_author
            .clone()
            .or_else(|| first.post_author.clone()),
        outgoing,
        delivery_icon,
        delivery_color,
        meta_color,
    };
    let sender_name = first.sender_name.clone();
    let sender_id = first.sender_id;
    let forwarded_from = first.forwarded_from.clone();
    let forwarded_from_chat = first.forwarded_from_chat;
    let chat_id = data.chat_id;
    let is_group = data.is_group;
    let grouped_with_prev = data.grouped_with_prev;
    let ring = ring_colour(data.highlighted.then_some(palette.accent), palette.accent);
    let first_reactions = rememberFirstReactions(
        reactions_info
            .as_ref()
            .map_or(&[], |(_, reactions)| reactions.as_slice()),
    );
    let media_vm = data.media_vm;
    let items_arc = Arc::clone(&data.items);

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(alignment),
        move || {
            let items_col = Arc::clone(&items_arc);
            let caption_col = caption_msg.clone();
            let meta_col = meta.clone();
            let sender_col = sender_name.clone();
            let fwd_col = forwarded_from.clone();
            let reactions_col = reactions_info.clone();
            let first_strip = Rc::clone(&first_reactions);
            let actions_col = on_open_actions.clone();

            Column(
                Modifier::empty().width_in(180.0, data.bubble_max_w),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(3.0))
                    .horizontal_alignment(if outgoing {
                        HorizontalAlignment::End
                    } else {
                        HorizontalAlignment::Start
                    }),
                move || {
                    let items_body = Arc::clone(&items_col);
                    let caption_body = caption_col.clone();
                    let meta_body = meta_col.clone();
                    let sender_body = sender_col.clone();
                    let fwd_body = fwd_col.clone();
                    let actions_meta = actions_col.clone();

                    let mut bubble_mod =
                        crate::glass::bubble(Modifier::empty(), bubble_shape, bubble_bg)
                            .test_tag(format!("media-album-{first_id}"));
                    if ring.3 > 0.01 {
                        bubble_mod = bubble_mod.border(2.0, Brush::solid(ring), bubble_shape);
                    }
                    Column(
                        bubble_mod.padding_symmetric(8.0, 6.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(5.0)),
                        move || {
                            if !outgoing
                                && is_group
                                && !grouped_with_prev
                                && !sender_body.is_empty()
                            {
                                let mut sender_mod = Modifier::empty().padding_horizontal(4.0);
                                if let Some(target_sender) = sender_id {
                                    sender_mod = sender_mod
                                        .test_tag(format!("msg-sender-{first_id}"))
                                        .clickable(move |_: Point| {
                                            vm.get().on_open_chat_info(target_sender);
                                        });
                                }
                                Text(
                                    sender_body.clone(),
                                    sender_mod,
                                    text_style(12.0, FontWeight::BOLD, palette.accent_text),
                                );
                            }
                            if let Some(fwd) = &fwd_body {
                                let mut fwd_mod = Modifier::empty().padding_horizontal(4.0);
                                if let Some(target_fwd) = forwarded_from_chat {
                                    fwd_mod = fwd_mod
                                        .test_tag(format!("msg-forwarded-{first_id}"))
                                        .clickable(move |_: Point| {
                                            vm.get().on_open_chat_info(target_fwd);
                                        });
                                }
                                Text(
                                    format!("Forwarded from {fwd}"),
                                    fwd_mod,
                                    text_style(
                                        11.5,
                                        FontWeight::MEDIUM,
                                        if outgoing {
                                            palette.bubble_out_forwarded
                                        } else {
                                            palette.accent_text
                                        },
                                    ),
                                );
                            }
                            AlbumStack(
                                chat_id,
                                Arc::clone(&items_body),
                                album_width,
                                lightbox_photo,
                                media_vm,
                                palette,
                            );
                            if let Some(cap) = caption_body.clone() {
                                Box(
                                    Modifier::empty().padding_horizontal(4.0),
                                    BoxSpec::new(),
                                    move || {
                                        RichMessageBody(
                                            chat_id,
                                            &cap,
                                            revealed_spoilers,
                                            palette,
                                            vm,
                                            media_vm,
                                        );
                                    },
                                );
                            }
                            let meta_row = meta_body.clone();
                            let open_actions = actions_meta.clone();
                            if let (ChatId::Channel(channel_id), Some((post_msg_id, info))) =
                                (chat_id, comments_info)
                                && let Ok(post_id) = i32::try_from(post_msg_id)
                            {
                                let label = match info.count {
                                    0 => "Leave a comment".to_owned(),
                                    1 => "1 comment".to_owned(),
                                    n => format!("{n} comments"),
                                };
                                GlassHairline(palette, 4.0, 4.0);
                                Row(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .padding_symmetric(4.0, 2.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                        .vertical_alignment(
                                            cranpose::prelude::VerticalAlignment::CenterVertically,
                                        ),
                                    move || {
                                        let lbl = label.clone();
                                        Row(
                                            Modifier::empty()
                                                .clickable(move |_: Point| {
                                                    vm.get()
                                                        .on_open_discussion(channel_id, Some(post_id));
                                                })
                                                .padding_symmetric(2.0, 3.0),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(4.0),
                                                )
                                                .vertical_alignment(
                                                    cranpose::prelude::VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                Text(
                                                    lbl.clone(),
                                                    Modifier::empty(),
                                                    text_style(
                                                        13.0,
                                                        FontWeight::SEMI_BOLD,
                                                        palette.accent_text,
                                                    ),
                                                );
                                                VectorIcon(
                                                    IconKind::ChevronRight,
                                                    palette.accent_text,
                                                    13.0,
                                                );
                                            },
                                        );
                                        let open_a = open_actions.clone();
                                        let meta_r = meta_row.clone();
                                        Box(
                                            Modifier::empty().clickable(move |_: Point| {
                                                open_a.call(action_msg_id);
                                            }),
                                            BoxSpec::new(),
                                            move || {
                                                MessageMetaRow(meta_r.clone(), palette);
                                            },
                                        );
                                    },
                                );
                            } else {
                                Box(
                                    Modifier::empty().padding_horizontal(4.0).clickable(
                                        move |_: Point| open_actions.call(action_msg_id),
                                    ),
                                    BoxSpec::new(),
                                    move || {
                                        MessageMetaRow(meta_row.clone(), palette);
                                    },
                                );
                            }
                        },
                    );
                    if let Some((react_msg_id, reactions)) = reactions_col.clone() {
                        ReactionsStrip(
                            chat_id,
                            react_msg_id,
                            reactions,
                            Rc::clone(&first_strip),
                            palette,
                            vm,
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn AlbumStack(
    chat_id: ChatId,
    items: Arc<[ChatMessage]>,
    album_width: f32,
    lightbox_photo: MutableState<Option<LightboxPhoto>>,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    Column(
        Modifier::empty()
            .width(album_width)
            .rounded_corners(10.0)
            .clip_to_bounds(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
        move || {
            for message in items.iter() {
                let Some(
                    MessageAttachment::Photo { width, height, .. }
                    | MessageAttachment::Video { width, height, .. },
                ) = message.attachment.as_ref()
                else {
                    continue;
                };
                let tile_height = if *width > 0 && *height > 0 {
                    album_width * (*height as f32 / *width as f32).min(1.0)
                } else {
                    album_width
                };
                AlbumTile(
                    chat_id,
                    message.clone(),
                    album_width,
                    tile_height,
                    lightbox_photo,
                    media_vm,
                    palette,
                );
            }
        },
    );
}

#[composable]
fn AlbumTile(
    chat_id: ChatId,
    msg: ChatMessage,
    tile_w: f32,
    tile_h: f32,
    lightbox_photo: MutableState<Option<LightboxPhoto>>,
    media_vm: Handle<MediaPlayerViewModel>,
    palette: CrangramPalette,
) {
    let msg_id = msg.id;
    match msg.attachment {
        Some(MessageAttachment::Photo {
            bytes,
            downloading,
            spoiler,
            ..
        }) => {
            let available = bytes.as_ref().is_some_and(|b| !b.is_empty());
            let revealed = rememberMutableStateOf(|| false);
            let veiled = spoiler && !revealed.get();
            Box(
                Modifier::empty()
                    .size_points(tile_w, tile_h)
                    .test_tag(format!("album-tile-{msg_id}"))
                    .background(palette.code_bg)
                    .clip_to_bounds()
                    .clickable(move |_: Point| {
                        if veiled {
                            revealed.set(true);
                        } else if available {
                            lightbox_photo.set(Some(LightboxPhoto {
                                chat: chat_id,
                                message_id: msg_id,
                            }));
                        }
                    }),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    if veiled {
                        crate::media_cards::MediaSpoilerVeil(
                            msg_id,
                            tile_w,
                            tile_h,
                            4.0,
                            palette,
                            crate::widgets::Callback::new(move || revealed.set(true)),
                        );
                        return;
                    }
                    if let Some(raw) = bytes.clone().filter(|b| !b.is_empty()) {
                        AsyncImage(
                            crate::photo_request(chat_id, msg_id, &raw),
                            Some("Album photo".to_string()),
                            Modifier::empty().fill_max_size(),
                            ContentScale::Fit,
                            || {},
                            |_| {},
                        );
                    } else if downloading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(18.0, 18.0),
                            palette.accent,
                            2.0,
                        );
                    } else {
                        VectorIcon(IconKind::Photo, palette.text_muted, 22.0);
                    }
                },
            );
        }
        Some(MessageAttachment::Video {
            file_name,
            mime_type,
            size_bytes,
            duration_secs,
            is_gif,
            is_round,
            thumb_bytes,
            downloaded,
            downloading,
            spoiler,
            ..
        }) => {
            let revealed = rememberMutableStateOf(|| false);
            let veiled = spoiler && !revealed.get();
            let req = VideoPlayRequest {
                chat: chat_id,
                message_id: msg_id,
                file_name: file_name.clone(),
                mime_type,
                size_bytes,
                duration_secs,
                is_gif,
                is_round,
                thumb_bytes: thumb_bytes.clone(),
                downloaded,
            };
            let dur_badge = format_duration(duration_secs.max(0) as u32);
            Box(
                Modifier::empty()
                    .size_points(tile_w, tile_h)
                    .test_tag(format!("album-tile-{msg_id}"))
                    .background(palette.code_bg)
                    .clip_to_bounds()
                    .clickable(move |_: Point| {
                        if veiled {
                            revealed.set(true);
                        } else if !(downloading && is_gif) {
                            media_vm.get().on_play_video(req.clone());
                        }
                    }),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    if veiled {
                        crate::media_cards::MediaSpoilerVeil(
                            msg_id,
                            tile_w,
                            tile_h,
                            4.0,
                            palette,
                            crate::widgets::Callback::new(move || revealed.set(true)),
                        );
                        return;
                    }
                    if let Some(raw) = thumb_bytes.clone().filter(|b| !b.is_empty()) {
                        let prefix = format!("album-vid-{}-{msg_id}", chat_id.stable_key());
                        let key = content_image_key(&prefix, &raw);
                        AsyncImage(
                            ImageRequest::bytes(key, raw.to_arc()),
                            Some(file_name.clone()),
                            Modifier::empty().fill_max_size(),
                            ContentScale::Fit,
                            || {},
                            |_| {},
                        );
                    }
                    Box(
                        Modifier::empty()
                            .size_points(34.0, 34.0)
                            .background(Color::from_rgba_u8(0, 0, 0, 150))
                            .rounded_corners(17.0),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            if downloading && is_gif {
                                CircularProgressIndicator(
                                    Modifier::empty().size_points(16.0, 16.0),
                                    Color::from_rgb_u8(255, 255, 255),
                                    2.0,
                                );
                            } else {
                                VectorIcon(IconKind::Play, Color::from_rgb_u8(255, 255, 255), 16.0);
                            }
                        },
                    );
                    let badge = dur_badge.clone();
                    Box(
                        Modifier::empty()
                            .align(Alignment::TOP_START)
                            .padding(4.0)
                            .background(Color::from_rgba_u8(0, 0, 0, 150))
                            .rounded_corners(5.0)
                            .padding_symmetric(5.0, 1.5),
                        BoxSpec::new(),
                        move || {
                            Text(
                                badge.clone(),
                                Modifier::empty(),
                                text_style(
                                    9.5,
                                    FontWeight::SEMI_BOLD,
                                    Color::from_rgb_u8(255, 255, 255),
                                ),
                            );
                        },
                    );
                },
            );
        }
        _ => {}
    }
}
