// Fullscreen swipeable Liquid Glass media gallery with zoom, keyboard navigation, and filmstrip.

use std::rc::Rc;

use crangram_client::model::{ChatId, ChatMessage, MessageAttachment, SharedBytes};
use cranpose::{
    AsyncImage, LaunchedEffect,
    prelude::*,
    text::FontWeight,
    widgets::{
        CircularProgressIndicator, DialogSpec, HorizontalPager, PagerSpec, PagerState,
        rememberPagerState,
    },
};
use cranpose_services::{ImageLoadState, rememberAsyncImage};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, content_image_key, single_line_options},
};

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
    protected: bool,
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
                protected: msg.protected,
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
        protected: false,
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
    let Some(initial) = items
        .iter()
        .position(|it| (it.chat, it.message_id) == initial_target)
    else {
        return;
    };
    let focus = local_focus_manager().current();
    LaunchedEffect((), async move |_| {
        let _ = focus.clear_focus();
    });
    let pager = rememberPagerState(initial);
    let total = items.len();
    let items = Rc::new(items);
    let index = pager.current_page().min(total - 1);
    let current = items[index].clone();
    let zoom = remember(ZoomState::new).with(|s| *s);
    let show_more = rememberMutableStateOf(|| false);
    LaunchedEffect((current.chat, current.message_id), async move |_| {
        zoom.reset();
        show_more.set(false);
    });
    let insets = window_insets().safe_area;
    let dismiss = on_close.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_window_insets(false),
        move |_| dismiss.call(),
        move || {
            let close = on_close.clone();
            UnhandledKeyEvents(move |e| {
                if e.type_() != KeyEventType::KeyDown {
                    return false;
                }
                match e.key() {
                    Key::Escape => close.call(),
                    Key::DirectionLeft if index > 0 => pager.scroll_to_page(index - 1),
                    Key::DirectionRight if index + 1 < total => pager.scroll_to_page(index + 1),
                    Key::Equals => zoom.set_scale(zoom.scale_non_reactive() * 2.0),
                    Key::Minus => zoom.set_scale(zoom.scale_non_reactive() * 0.5),
                    _ => return false,
                }
                true
            });
            let pages = Rc::clone(&items);
            let item = current.clone();
            let close = on_close.clone();
            let save = on_save.clone();
            Box(
                Modifier::empty()
                    .fill_max_size()
                    .test_tag("media-gallery-modal"),
                BoxSpec::new(),
                move || {
                    Box(
                        Modifier::empty().fill_max_size().blur(24.0.into()),
                        BoxSpec::new(),
                        move || crate::glass::Wallpaper(palette),
                    );
                    let pages_inner = Rc::clone(&pages);
                    HorizontalPager(
                        Modifier::empty().fill_max_size().test_tag("gallery-stage"),
                        pager,
                        PagerSpec::default(),
                        total,
                        move |i| {
                            let photo = pages_inner[i].clone();
                            let state = if i == index { Some(zoom) } else { None };
                            GalleryPage(photo, state, palette);
                        },
                    );
                    let safe = Modifier::empty().fill_max_width().padding_each(
                        insets.left + 12.0,
                        0.0,
                        insets.right + 12.0,
                        0.0,
                    );
                    let top = safe.clone().align(Alignment::TOP_CENTER).padding_each(
                        0.0,
                        insets.top + 8.0,
                        0.0,
                        0.0,
                    );
                    let title = item.sender_name.clone();
                    let mut subtitle = format!("{} of {total}", index + 1);
                    if !item.time_label.is_empty() {
                        subtitle.push_str(" · ");
                        subtitle.push_str(&item.time_label);
                    }
                    let close = close.clone();
                    Row(
                        top,
                        RowSpec::new()
                            .vertical_alignment(VerticalAlignment::CenterVertically)
                            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let close = close.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(palette.surface, palette.text_primary, 44.0),
                                Modifier::empty().test_tag("gallery-close"),
                                move || close.call(),
                            );
                            let title = title.clone();
                            let subtitle = subtitle.clone();
                            Column(
                                crate::glass::panel(
                                    Modifier::empty().weight(1.0),
                                    28.0,
                                    palette.bubble_in,
                                )
                                .padding_each(12.0, 6.0, 12.0, 6.0),
                                ColumnSpec::new()
                                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                                move || {
                                    if !title.is_empty() {
                                        TextWithOptions(
                                            title.clone(),
                                            Modifier::empty(),
                                            text_style(
                                                15.0,
                                                FontWeight::BOLD,
                                                palette.text_primary,
                                            ),
                                            single_line_options(),
                                        );
                                    }
                                    Text(
                                        subtitle.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            12.0,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                    );
                                },
                            );
                            VectorIconButtonWithModifier(
                                IconKind::More,
                                IconButtonSpec::round(palette.surface, palette.text_primary, 44.0),
                                Modifier::empty().test_tag("gallery-more"),
                                move || show_more.set(!show_more.get_non_reactive()),
                            );
                        },
                    );
                    if show_more.get() {
                        let save_menu = save.clone();
                        let item_menu = item.clone();
                        Column(
                            crate::glass::panel(
                                Modifier::empty()
                                    .align(Alignment::TOP_END)
                                    .padding_each(0.0, insets.top + 60.0, insets.right + 12.0, 0.0)
                                    .width_in(148.0, 200.0),
                                18.0,
                                palette.bubble_in,
                            )
                            .padding_symmetric(12.0, 8.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                            move || {
                                Text(
                                    "Reset zoom",
                                    Modifier::empty()
                                        .fill_max_width()
                                        .clickable(move |_: Point| {
                                            zoom.reset();
                                            show_more.set(false);
                                        })
                                        .padding_vertical(4.0),
                                    text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                                );
                                if !item_menu.protected
                                    && let Some(save_cb) = save_menu.clone()
                                {
                                    let chat = item_menu.chat;
                                    let id = item_menu.message_id;
                                    Text(
                                        "Save photo",
                                        Modifier::empty()
                                            .fill_max_width()
                                            .clickable(move |_: Point| {
                                                save_cb.call(chat, id);
                                                show_more.set(false);
                                            })
                                            .padding_vertical(4.0),
                                        text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                                    );
                                }
                            },
                        );
                    }
                    let bottom = safe.align(Alignment::BOTTOM_CENTER).padding_each(
                        0.0,
                        0.0,
                        0.0,
                        insets.bottom + 10.0,
                    );
                    let list = Rc::clone(&pages);
                    let item = item.clone();
                    let save = save.clone();
                    Column(
                        bottom,
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            if !item.caption.is_empty() {
                                TextWithOptions(
                                    item.caption.clone(),
                                    crate::glass::panel(Modifier::empty(), 16.0, palette.bubble_in)
                                        .padding(10.0),
                                    text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                                    TextOptions {
                                        max_lines: Some(3),
                                        ..Default::default()
                                    },
                                );
                            }
                            GalleryStrip(
                                Rc::clone(&list),
                                index,
                                pager,
                                zoom,
                                palette,
                                save.clone(),
                            );
                        },
                    );
                },
            );
        },
    );
}

#[composable(no_skip)]
fn GalleryPage(photo: GalleryItem, zoom: Option<ZoomState>, palette: CrangramPalette) {
    BoxWithConstraints(Modifier::empty().fill_max_size(), move |scope| {
        let bounds = scope.constraints();
        let viewport = Size::new(bounds.max_width, bounds.max_height);
        let mut pixels = Size::new(photo.width as f32, photo.height as f32);
        let image = photo.bytes.as_ref().filter(|b| !b.is_empty()).map(|bytes| {
            let name = format!("gallery-{}-{}", photo.chat.stable_key(), photo.message_id);
            let key = content_image_key(&name, bytes);
            // Keep the original pixels available across every transform.
            rememberAsyncImage(ImageRequest::bytes(key, bytes.to_arc())).value()
        });
        if let Some(ImageLoadState::Ready(bitmap)) = &image {
            pixels = Size::new(bitmap.width() as f32, bitmap.height() as f32);
        }
        let mut modifier = Modifier::empty().fill_max_size();
        if let Some(zoom) = zoom {
            if pixels.width > 0.0 && pixels.height > 0.0 {
                let fit = (viewport.width / pixels.width).min(viewport.height / pixels.height);
                if fit > 0.0 {
                    zoom.set_content_bounds(
                        viewport,
                        Size::new(pixels.width * fit, pixels.height * fit),
                    );
                    zoom.set_double_tap_scale((1.0 / fit).max(2.0));
                }
            }
            modifier = modifier.zoomable(zoom).graphics_layer(move || zoom.layer());
        }
        Box(
            modifier,
            BoxSpec::new().content_alignment(Alignment::CENTER),
            move || {
                match &image {
                    Some(ImageLoadState::Ready(bitmap)) => {
                        Image(
                            BitmapPainter(bitmap.clone()),
                            Some("Gallery photo".to_owned()),
                            Modifier::empty().fill_max_size(),
                            Alignment::CENTER,
                            ContentScale::Fit,
                            1.0,
                            None,
                        );
                    }
                    Some(ImageLoadState::Loading) => {}
                    _ if !photo.downloading => {
                        Text(
                            "Photo unavailable",
                            Modifier::empty(),
                            text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                        );
                    }
                    _ => {}
                }
                if photo.downloading || matches!(image, Some(ImageLoadState::Loading)) {
                    CircularProgressIndicator(
                        Modifier::empty().size_points(28.0, 28.0),
                        palette.accent,
                        2.5,
                    );
                }
            },
        );
    });
}

#[composable(no_skip)]
fn GalleryStrip(
    items: Rc<Vec<GalleryItem>>,
    index: usize,
    pager: PagerState,
    zoom: ZoomState,
    palette: CrangramPalette,
    on_save: Option<PhotoSaveCallback>,
) {
    let strip = rememberLazyListState();
    let total = items.len();
    LaunchedEffect((index, total), async move |_| {
        if total > 1 {
            strip.animate_scroll_to_item(index.saturating_sub(1), 0.0);
        }
    });
    let sheet = local_share_sheet().current();
    Row(
        crate::glass::panel(Modifier::empty().fill_max_width(), 32.0, palette.bubble_in)
            .padding_each(8.0, 6.0, 8.0, 6.0),
        RowSpec::new()
            .vertical_alignment(VerticalAlignment::CenterVertically)
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let label = format!("{:.0}%", zoom.scale() * 100.0);
            Box(
                crate::glass::panel(
                    Modifier::empty()
                        .height_in(42.0, f32::INFINITY)
                        .width_in(46.0, f32::INFINITY),
                    21.0,
                    palette.surface,
                )
                .padding_symmetric(8.0, 4.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        label.clone(),
                        Modifier::empty().test_tag("gallery-scale"),
                        text_style(13.0, FontWeight::BOLD, palette.text_primary),
                    );
                },
            );
            let list = Rc::clone(&items);
            LazyRow(
                Modifier::empty().weight(1.0).height(52.0),
                strip,
                LazyRowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .content_padding(PaddingValues::symmetric(2.0, 2.0)),
                move |scope| {
                    let list = Rc::clone(&list);
                    scope.items(LazyItems::new(total), move |i| {
                        let active = if i == index {
                            ThumbSelection::Active
                        } else {
                            ThumbSelection::Inactive
                        };
                        GalleryThumbTile(list[i].clone(), active, palette, move || {
                            pager.scroll_to_page(i);
                        });
                    });
                },
            );
            let item = &items[index];
            if !item.protected
                && !item.downloading
                && let Some(raw) = item.bytes.as_ref().filter(|b| !b.is_empty())
            {
                let id = item.message_id;
                let chat = item.chat;
                let can_share = sheet.is_supported();
                let save_opt = on_save.clone();
                if can_share || save_opt.is_some() {
                    let raw = raw.clone();
                    let sheet = Rc::clone(&sheet);
                    Row(
                        crate::glass::panel(Modifier::empty(), 21.0, palette.surface)
                            .padding_symmetric(4.0, 2.0),
                        RowSpec::new()
                            .vertical_alignment(VerticalAlignment::CenterVertically)
                            .horizontal_arrangement(LinearArrangement::SpacedBy(2.0)),
                        move || {
                            let spec = IconButtonSpec::compact(
                                Color::TRANSPARENT,
                                palette.text_primary,
                                38.0,
                            );
                            if can_share {
                                let raw = raw.clone();
                                let sheet = Rc::clone(&sheet);
                                VectorIconButtonWithModifier(
                                    IconKind::Share,
                                    spec,
                                    Modifier::empty().test_tag("gallery-share"),
                                    move || {
                                        let (extension, mime) = if raw.starts_with(b"\x89PNG") {
                                            ("png", "image/png")
                                        } else if raw.starts_with(b"RIFF") {
                                            ("webp", "image/webp")
                                        } else {
                                            ("jpg", "image/jpeg")
                                        };
                                        if let Err(err) = sheet.share(ShareContent::file(
                                            format!("photo-{id}.{extension}"),
                                            mime,
                                            raw.to_vec(),
                                        )) {
                                            log::warn!("Cannot share photo: {err}");
                                        }
                                    },
                                );
                            }
                            if let Some(save) = save_opt.clone() {
                                VectorIconButtonWithModifier(
                                    IconKind::Download,
                                    spec,
                                    Modifier::empty().test_tag("gallery-save-btn"),
                                    move || save.call(chat, id),
                                );
                            }
                        },
                    );
                }
            }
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
            .test_tag(format!("gallery-thumb-{}", item.message_id))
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
