// Fullscreen swipeable Liquid Glass media gallery with zoom, keyboard navigation, and filmstrip.

use std::rc::Rc;

use crangram_client::model::{ChatId, ChatMessage, MessageAttachment, SharedBytes};
use cranpose::{
    AsyncImage, LaunchedEffect,
    liquid::{Glass, GlassSurface, LiquidShape},
    prelude::{
        Alignment, AnimateScroll, Box, BoxSpec, Brush, Color, Column, ColumnSpec, ContentScale,
        GraphicsLayer, ImageRequest, Key, KeyEventType, LazyItems, LazyListScope, LazyRow,
        LazyRowSpec, LinearArrangement, Modifier, PaddingValues, Point, PointerEventKind,
        PointerId, RoundedCornerShape, Row, RowSpec, Text, TextWithOptions, UnhandledKeyEvents,
        VerticalAlignment, composable, local_focus_manager, rememberLazyListState,
        rememberMutableStateOf, window_insets,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, Dialog, DialogSpec},
};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, content_image_key, single_line_options},
};

const SWIPE_THRESHOLD_DP: f32 = 52.0;

#[derive(Clone, PartialEq)]
pub(crate) struct GalleryItem {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) bytes: Option<SharedBytes>,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) sender_name: String,
    pub(crate) time_label: String,
    pub(crate) caption: String,
    pub(crate) downloading: bool,
}

#[derive(Clone)]
pub(crate) struct PhotoSaveCallback(Rc<dyn Fn(ChatId, i64)>);

impl PhotoSaveCallback {
    pub(crate) fn new(handler: impl Fn(ChatId, i64) + 'static) -> Self {
        Self(Rc::new(handler))
    }

    pub(crate) fn call(&self, chat: ChatId, message_id: i64) {
        (self.0)(chat, message_id);
    }
}

impl PartialEq for PhotoSaveCallback {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

pub(crate) fn collect_gallery_items(chat: ChatId, messages: &[ChatMessage]) -> Vec<GalleryItem> {
    let mut out = Vec::new();
    append_gallery_items(&mut out, chat, messages);
    out
}

pub(crate) fn collect_discussion_gallery_items(
    root_chat: ChatId,
    root_messages: &[ChatMessage],
    group_chat: ChatId,
    messages: &[ChatMessage],
) -> Vec<GalleryItem> {
    let mut out = Vec::new();
    append_gallery_items(&mut out, root_chat, root_messages);
    append_gallery_items(&mut out, group_chat, messages);
    out
}

fn append_gallery_items(out: &mut Vec<GalleryItem>, chat: ChatId, messages: &[ChatMessage]) {
    for msg in messages {
        if let Some(MessageAttachment::Photo {
            bytes,
            width,
            height,
            caption,
            downloading,
        }) = &msg.attachment
        {
            let resolved_caption = if caption.is_empty() {
                msg.text.clone()
            } else {
                caption.clone()
            };
            out.push(GalleryItem {
                chat,
                message_id: msg.id,
                bytes: bytes.clone(),
                width: *width,
                height: *height,
                sender_name: msg.sender_name.clone(),
                time_label: msg.time_label.clone(),
                caption: resolved_caption,
                downloading: *downloading,
            });
        }
    }
}

pub(crate) fn single_photo_gallery_item(
    chat: ChatId,
    message_id: i64,
    bytes: SharedBytes,
    sender_name: String,
    caption: String,
) -> GalleryItem {
    GalleryItem {
        chat,
        message_id,
        bytes: Some(bytes),
        width: 0,
        height: 0,
        sender_name,
        time_label: String::new(),
        caption,
        downloading: false,
    }
}

#[composable]
pub(crate) fn MediaGalleryDialog(
    items: Vec<GalleryItem>,
    initial_target: (ChatId, i64),
    palette: CrangramPalette,
    on_close: Callback,
    on_save: Option<PhotoSaveCallback>,
) {
    if items.is_empty() {
        return;
    }
    let items_rc = Rc::new(items);
    let initial_idx = items_rc
        .iter()
        .position(|it| (it.chat, it.message_id) == initial_target)
        .unwrap_or(0);
    let active_target = rememberMutableStateOf(move || initial_target);
    let current_idx = items_rc
        .iter()
        .position(|it| (it.chat, it.message_id) == active_target.get())
        .unwrap_or_else(|| initial_idx.min(items_rc.len() - 1));
    let zoom = rememberMutableStateOf(|| 1.0_f32);
    let pan_x = rememberMutableStateOf(|| 0.0_f32);
    let pan_y = rememberMutableStateOf(|| 0.0_f32);
    let drag_x = rememberMutableStateOf(|| 0.0_f32);
    let strip_state = rememberLazyListState();

    let total = items_rc.len();
    LaunchedEffect((current_idx, total), async move |_| {
        if total > 1 {
            strip_state.animate_scroll_to_item(current_idx.saturating_sub(2), 0.0);
        }
    });
    let has_prev = current_idx > 0;
    let has_next = current_idx + 1 < total;

    let items_prev = Rc::clone(&items_rc);
    let go_prev = Callback::new(move || {
        let cur = items_prev
            .iter()
            .position(|it| (it.chat, it.message_id) == active_target.get_non_reactive())
            .unwrap_or(0);
        if cur > 0 {
            let next = &items_prev[cur - 1];
            active_target.set((next.chat, next.message_id));
            zoom.set(1.0);
            pan_x.set(0.0);
            pan_y.set(0.0);
            drag_x.set(0.0);
        }
    });
    let items_next = Rc::clone(&items_rc);
    let go_next = Callback::new(move || {
        let cur = items_next
            .iter()
            .position(|it| (it.chat, it.message_id) == active_target.get_non_reactive())
            .unwrap_or(0);
        if cur + 1 < items_next.len() {
            let next = &items_next[cur + 1];
            active_target.set((next.chat, next.message_id));
            zoom.set(1.0);
            pan_x.set(0.0);
            pan_y.set(0.0);
            drag_x.set(0.0);
        }
    });
    let toggle_zoom = Callback::new(move || {
        let z = zoom.get_non_reactive();
        let next = if z < 1.5 {
            2.0
        } else if z < 2.5 {
            3.0
        } else {
            1.0
        };
        zoom.set(next);
        if next <= 1.01 {
            pan_x.set(0.0);
            pan_y.set(0.0);
        }
    });

    let focus_manager = local_focus_manager().current();
    LaunchedEffect((), async move |_| {
        let _ = focus_manager.clear_focus();
    });

    let current = items_rc[current_idx].clone();
    let insets = window_insets();
    let close_dismiss = on_close.clone();

    Dialog(
        DialogSpec::default()
            .with_alignment(Alignment::CENTER)
            .with_window_insets(true),
        move |_| close_dismiss.call(),
        move || {
            let close_key = on_close.clone();
            let prev_key = go_prev.clone();
            let next_key = go_next.clone();
            let handle_gallery_key = Rc::new(move |event: &cranpose::prelude::KeyEvent| {
                if event.type_() != KeyEventType::KeyDown {
                    return false;
                }
                match event.key() {
                    Key::Escape => {
                        close_key.call();
                        true
                    }
                    Key::DirectionLeft => {
                        prev_key.call();
                        true
                    }
                    Key::DirectionRight => {
                        next_key.call();
                        true
                    }
                    Key::Equals => {
                        let next = (zoom.get_non_reactive() + 0.5).min(3.5);
                        zoom.set(next);
                        true
                    }
                    Key::Minus => {
                        let next = (zoom.get_non_reactive() - 0.5).max(1.0);
                        zoom.set(next);
                        if next <= 1.01 {
                            pan_x.set(0.0);
                            pan_y.set(0.0);
                        }
                        true
                    }
                    _ => false,
                }
            });
            let unhandled_key = Rc::clone(&handle_gallery_key);
            UnhandledKeyEvents(move |event| unhandled_key(event));

            let item = current.clone();
            let items_strip = Rc::clone(&items_rc);
            let close_btn = on_close.clone();
            let save_cb = on_save.clone();
            let prev_btn = go_prev.clone();
            let next_btn = go_next.clone();
            let prev_swipe = go_prev.clone();
            let next_swipe = go_next.clone();
            let zoom_btn = toggle_zoom.clone();

            let preview_key = Rc::clone(&handle_gallery_key);
            Box(
                Modifier::empty()
                    .fill_max_size()
                    .background(Color::from_rgba_u8(6, 9, 14, 242))
                    .on_preview_key_event(move |event| preview_key(event))
                    .test_tag("media-gallery-modal"),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    let cur_zoom = zoom.get();
                    let cur_pan_x = pan_x.get();
                    let cur_pan_y = pan_y.get();
                    let cur_drag_x = drag_x.get();

                    let p_swipe = prev_swipe.clone();
                    let n_swipe = next_swipe.clone();
                    let stage_item = item.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_size()
                            .padding_each(
                                12.0,
                                insets.safe_area.top + 64.0,
                                12.0,
                                insets.safe_area.bottom + if total > 1 { 128.0 } else { 72.0 },
                            )
                            .pointer_input((item.chat, item.message_id), move |pointer_scope| {
                                let p_s = p_swipe.clone();
                                let n_s = n_swipe.clone();
                                async move {
                                    pointer_scope
                                        .await_pointer_event_scope(|await_scope| async move {
                                            let mut active_ptr: Option<PointerId> = None;
                                            let mut start = Point::new(0.0, 0.0);
                                            let mut last = Point::new(0.0, 0.0);
                                            loop {
                                                let ev = await_scope.await_pointer_event().await;
                                                match ev.kind {
                                                    PointerEventKind::Down
                                                        if active_ptr.is_none() =>
                                                    {
                                                        active_ptr = Some(ev.id);
                                                        start = ev.position;
                                                        last = ev.position;
                                                        drag_x.set(0.0);
                                                        ev.consume();
                                                    }
                                                    PointerEventKind::Move
                                                        if active_ptr == Some(ev.id) =>
                                                    {
                                                        let dx = ev.position.x - last.x;
                                                        let dy = ev.position.y - last.y;
                                                        last = ev.position;
                                                        if zoom.get_non_reactive() > 1.05 {
                                                            pan_x.set(
                                                                (pan_x.get_non_reactive() + dx)
                                                                    .clamp(-420.0, 420.0),
                                                            );
                                                            pan_y.set(
                                                                (pan_y.get_non_reactive() + dy)
                                                                    .clamp(-420.0, 420.0),
                                                            );
                                                        } else {
                                                            drag_x.set(
                                                                (ev.position.x - start.x)
                                                                    .clamp(-240.0, 240.0),
                                                            );
                                                        }
                                                        ev.consume();
                                                    }
                                                    PointerEventKind::Up
                                                    | PointerEventKind::Cancel
                                                        if active_ptr == Some(ev.id) =>
                                                    {
                                                        active_ptr = None;
                                                        if zoom.get_non_reactive() <= 1.05 {
                                                            let total_dx =
                                                                drag_x.get_non_reactive();
                                                            drag_x.set(0.0);
                                                            if total_dx <= -SWIPE_THRESHOLD_DP {
                                                                n_s.call();
                                                            } else if total_dx >= SWIPE_THRESHOLD_DP
                                                            {
                                                                p_s.call();
                                                            }
                                                        }
                                                        ev.consume();
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        })
                                        .await;
                                }
                            }),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            let tx = if cur_zoom > 1.05 {
                                cur_pan_x
                            } else {
                                cur_drag_x
                            };
                            let ty = if cur_zoom > 1.05 { cur_pan_y } else { 0.0 };
                            let layer_mod =
                                Modifier::empty().fill_max_size().graphics_layer(move || {
                                    GraphicsLayer {
                                        scale_x: cur_zoom,
                                        scale_y: cur_zoom,
                                        translation_x: tx,
                                        translation_y: ty,
                                        ..Default::default()
                                    }
                                });
                            match stage_item.bytes.clone() {
                                Some(raw) if !raw.is_empty() => {
                                    let prefix = format!(
                                        "gallery-{}-{}",
                                        stage_item.chat.stable_key(),
                                        stage_item.message_id
                                    );
                                    let key = content_image_key(&prefix, &raw);
                                    let request = ImageRequest::bytes(key, raw.to_arc());
                                    AsyncImage(
                                        request,
                                        Some("Gallery photo".to_string()),
                                        layer_mod,
                                        ContentScale::Fit,
                                        move || {
                                            CircularProgressIndicator(
                                                Modifier::empty().size_points(28.0, 28.0),
                                                palette.accent,
                                                2.5,
                                            );
                                        },
                                        move |_| {
                                            Text(
                                                "Photo unavailable",
                                                Modifier::empty(),
                                                text_style(
                                                    14.0,
                                                    FontWeight::MEDIUM,
                                                    Color::from_rgb_u8(220, 226, 232),
                                                ),
                                            );
                                        },
                                    );
                                }
                                _ => {
                                    Column(
                                        Modifier::empty(),
                                        ColumnSpec::new().vertical_arrangement(
                                            LinearArrangement::SpacedBy(10.0),
                                        ),
                                        move || {
                                            CircularProgressIndicator(
                                                Modifier::empty().size_points(28.0, 28.0),
                                                palette.accent,
                                                2.5,
                                            );
                                            Text(
                                                if stage_item.downloading {
                                                    "Downloading photo…"
                                                } else {
                                                    "Loading photo…"
                                                },
                                                Modifier::empty(),
                                                text_style(
                                                    13.5,
                                                    FontWeight::MEDIUM,
                                                    Color::from_rgb_u8(210, 218, 228),
                                                ),
                                            );
                                        },
                                    );
                                }
                            }
                        },
                    );

                    // Top Liquid Glass chrome bar.
                    let hdr_sender = item.sender_name.clone();
                    let hdr_time = item.time_label.clone();
                    let hdr_chat = item.chat;
                    let hdr_msg_id = item.message_id;
                    let hdr_save = save_cb.clone();
                    let hdr_close = close_btn.clone();
                    let hdr_zoom = zoom_btn.clone();
                    Box(
                        Modifier::empty()
                            .align(Alignment::TOP_CENTER)
                            .fill_max_width()
                            .padding_each(14.0, insets.safe_area.top + 10.0, 14.0, 0.0),
                        BoxSpec::new(),
                        move || {
                            let s_name = hdr_sender.clone();
                            let s_time = hdr_time.clone();
                            let s_save = hdr_save.clone();
                            let s_close = hdr_close.clone();
                            let s_zoom = hdr_zoom.clone();
                            GlassSurface(
                                Modifier::empty().fill_max_width(),
                                Glass::regular()
                                    .shape(LiquidShape::RoundedRect(20.0))
                                    .tint(Color::from_rgba_u8(16, 22, 30, 130)),
                                move || {
                                    let name_row = s_name.clone();
                                    let time_row = s_time.clone();
                                    let save_row = s_save.clone();
                                    let close_row = s_close.clone();
                                    let zoom_row = s_zoom.clone();
                                    Row(
                                        Modifier::empty()
                                            .fill_max_width()
                                            .padding_symmetric(12.0, 8.0),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                8.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            let nr = name_row.clone();
                                            let tr = time_row.clone();
                                            Column(
                                                Modifier::empty().weight(1.0),
                                                ColumnSpec::new().vertical_arrangement(
                                                    LinearArrangement::SpacedBy(1.0),
                                                ),
                                                move || {
                                                    let title = if nr.is_empty() {
                                                        "Photo".to_string()
                                                    } else {
                                                        nr.clone()
                                                    };
                                                    TextWithOptions(
                                                        title,
                                                        Modifier::empty(),
                                                        text_style(
                                                            14.5,
                                                            FontWeight::BOLD,
                                                            Color::WHITE,
                                                        ),
                                                        single_line_options(),
                                                    );
                                                    let sub = if total > 1 && !tr.is_empty() {
                                                        format!(
                                                            "{} of {total} · {tr}",
                                                            current_idx + 1
                                                        )
                                                    } else if total > 1 {
                                                        format!("{} of {total}", current_idx + 1)
                                                    } else {
                                                        tr.clone()
                                                    };
                                                    if !sub.is_empty() {
                                                        TextWithOptions(
                                                            sub,
                                                            Modifier::empty(),
                                                            text_style(
                                                                12.0,
                                                                FontWeight::MEDIUM,
                                                                Color::from_rgba_u8(
                                                                    235, 240, 248, 210,
                                                                ),
                                                            ),
                                                            single_line_options(),
                                                        );
                                                    }
                                                },
                                            );
                                            let zoom_label =
                                                format!("{}x", cur_zoom.round() as u32);
                                            let zc = zoom_row.clone();
                                            PillButton(
                                                zoom_label,
                                                Color::from_rgba_u8(255, 255, 255, 34),
                                                Color::WHITE,
                                                Modifier::empty().test_tag("gallery-zoom-btn"),
                                                move || zc.call(),
                                            );
                                            if let Some(save) = save_row.clone() {
                                                PillButton(
                                                    "Save".to_string(),
                                                    palette.accent,
                                                    palette.text_on_accent,
                                                    Modifier::empty().test_tag("gallery-save-btn"),
                                                    move || save.call(hdr_chat, hdr_msg_id),
                                                );
                                            }
                                            let cc = close_row.clone();
                                            VectorIconButton(
                                                IconKind::Close,
                                                IconButtonSpec::round(
                                                    Color::from_rgba_u8(255, 255, 255, 34),
                                                    Color::WHITE,
                                                    34.0,
                                                ),
                                                move || cc.call(),
                                            );
                                        },
                                    );
                                },
                            );
                        },
                    );

                    // Floating Liquid Glass Prev / Next buttons for desktop & quick tap navigation.
                    if has_prev {
                        let pb = prev_btn.clone();
                        Box(
                            Modifier::empty()
                                .align(Alignment::CENTER_START)
                                .padding_each(12.0, 0.0, 0.0, 0.0)
                                .test_tag("gallery-prev-btn"),
                            BoxSpec::new(),
                            move || {
                                let p = pb.clone();
                                GlassSurface(
                                    Modifier::empty()
                                        .size_points(44.0, 44.0)
                                        .clickable(move |_: Point| p.call()),
                                    Glass::regular()
                                        .shape(LiquidShape::Capsule)
                                        .tint(Color::from_rgba_u8(16, 22, 30, 140)),
                                    move || {
                                        Text(
                                            "‹",
                                            Modifier::empty(),
                                            text_style(24.0, FontWeight::BOLD, Color::WHITE),
                                        );
                                    },
                                );
                            },
                        );
                    }
                    if has_next {
                        let nb = next_btn.clone();
                        Box(
                            Modifier::empty()
                                .align(Alignment::CENTER_END)
                                .padding_each(0.0, 0.0, 12.0, 0.0)
                                .test_tag("gallery-next-btn"),
                            BoxSpec::new(),
                            move || {
                                let n = nb.clone();
                                GlassSurface(
                                    Modifier::empty()
                                        .size_points(44.0, 44.0)
                                        .clickable(move |_: Point| n.call()),
                                    Glass::regular()
                                        .shape(LiquidShape::Capsule)
                                        .tint(Color::from_rgba_u8(16, 22, 30, 140)),
                                    move || {
                                        Text(
                                            "›",
                                            Modifier::empty(),
                                            text_style(24.0, FontWeight::BOLD, Color::WHITE),
                                        );
                                    },
                                );
                            },
                        );
                    }

                    // Bottom caption + thumbnail filmstrip.
                    let caption = item.caption.clone();
                    let items_bottom = Rc::clone(&items_strip);
                    if !caption.is_empty() || total > 1 {
                        Box(
                            Modifier::empty()
                                .align(Alignment::BOTTOM_CENTER)
                                .fill_max_width()
                                .padding_each(14.0, 0.0, 14.0, insets.safe_area.bottom + 10.0),
                            BoxSpec::new(),
                            move || {
                                let cap_inner = caption.clone();
                                let strip_items = Rc::clone(&items_bottom);
                                GlassSurface(
                                    Modifier::empty().fill_max_width(),
                                    Glass::regular()
                                        .shape(LiquidShape::RoundedRect(20.0))
                                        .tint(Color::from_rgba_u8(16, 22, 30, 140)),
                                    move || {
                                        let cap_col = cap_inner.clone();
                                        let strip_col = Rc::clone(&strip_items);
                                        Column(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .padding_symmetric(12.0, 8.0),
                                            ColumnSpec::new().vertical_arrangement(
                                                LinearArrangement::SpacedBy(8.0),
                                            ),
                                            move || {
                                                if !cap_col.is_empty() {
                                                    Text(
                                                        cap_col.clone(),
                                                        Modifier::empty(),
                                                        text_style(
                                                            13.5,
                                                            FontWeight::NORMAL,
                                                            Color::WHITE,
                                                        ),
                                                    );
                                                }
                                                if total > 1 {
                                                    let strip_list = Rc::clone(&strip_col);
                                                    LazyRow(
                                                        Modifier::empty()
                                                            .fill_max_width()
                                                            .height(54.0),
                                                        strip_state,
                                                        LazyRowSpec::new()
                                                            .horizontal_arrangement(
                                                                LinearArrangement::SpacedBy(6.0),
                                                            )
                                                            .content_padding(
                                                                PaddingValues::symmetric(2.0, 2.0),
                                                            ),
                                                        move |scope| {
                                                            let s_key = Rc::clone(&strip_list);
                                                            let s_body = Rc::clone(&strip_list);
                                                            scope.items(
                                                                LazyItems::new(total).key(
                                                                    move |idx| {
                                                                        s_key[idx]
                                                                            .message_id
                                                                            .cast_unsigned()
                                                                    },
                                                                ),
                                                                move |idx| {
                                                                    let thumb = s_body[idx].clone();
                                                                    let is_active =
                                                                        idx == current_idx;
                                                                    let target = (
                                                                        thumb.chat,
                                                                        thumb.message_id,
                                                                    );
                                                                    GalleryThumbTile(
                                                                        thumb,
                                                                        if is_active {
                                                                            ThumbSelection::Active
                                                                        } else {
                                                                            ThumbSelection::Inactive
                                                                        },
                                                                        palette,
                                                                        move || {
                                                                            active_target
                                                                                .set(target);
                                                                            zoom.set(1.0);
                                                                            pan_x.set(0.0);
                                                                            pan_y.set(0.0);
                                                                            drag_x.set(0.0);
                                                                        },
                                                                    );
                                                                },
                                                            );
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                    },
                                );
                            },
                        );
                    }
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThumbSelection {
    Active,
    Inactive,
}

#[composable]
fn GalleryThumbTile(
    item: GalleryItem,
    selection: ThumbSelection,
    palette: CrangramPalette,
    on_select: impl Fn() + 'static,
) {
    let active = selection == ThumbSelection::Active;
    let border_color = if active {
        palette.accent
    } else {
        Color::from_rgba_u8(255, 255, 255, 48)
    };
    let border_w = if active { 2.0 } else { 1.0 };
    Box(
        Modifier::empty()
            .size_points(48.0, 48.0)
            .background(Color::from_rgba_u8(30, 38, 48, 200))
            .rounded_corners(10.0)
            .clip_to_bounds()
            .border(
                border_w,
                Brush::solid(border_color),
                RoundedCornerShape::uniform(10.0),
            )
            .clickable(move |_: Point| on_select()),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if let Some(raw) = item.bytes.clone()
                && !raw.is_empty()
            {
                let prefix = format!(
                    "gallery-thumb-{}-{}",
                    item.chat.stable_key(),
                    item.message_id
                );
                let key = content_image_key(&prefix, &raw);
                let request = ImageRequest::bytes(key, raw.to_arc());
                AsyncImage(
                    request,
                    None,
                    Modifier::empty().fill_max_size(),
                    ContentScale::Crop,
                    || {},
                    |_| {},
                );
            } else {
                VectorIcon(
                    IconKind::Photo,
                    Color::from_rgba_u8(200, 210, 224, 180),
                    18.0,
                );
            }
        },
    );
}
