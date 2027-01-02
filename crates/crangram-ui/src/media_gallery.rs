// Fullscreen swipeable Liquid Glass media gallery with zoom, keyboard navigation, and filmstrip.

mod paid_album;
use std::{collections::BTreeSet, hash::Hash, rc::Rc};

use crangram_client::model::{
    ChatId, ChatMessage, MessageAttachment, PhotoDestination, PhotoStill, SharedBytes,
};
use cranpose::{
    AsyncImage, LaunchedEffect,
    prelude::*,
    text::FontWeight,
    widgets::{
        CircularProgressIndicator, DialogSpec, HorizontalPager, PagerSpec, PagerState,
        rememberPagerState,
    },
};
use cranpose_coroflow::Handle;
use cranpose_services::{ImageLoadState, rememberAsyncImage};
pub(crate) use paid_album::PaidAlbumCard;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, single_line_options},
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
    still: PhotoStill,
    protected: bool,
    covered: bool,
    paid: Option<crangram_client::PaidAlbumItem>,
}

type GalleryKey = (ChatId, i64, Option<crangram_client::PaidItem>);
type RevealKey = (GalleryKey, Option<u64>);

impl GalleryItem {
    fn video(&self) -> Option<&crangram_client::PaidVideo> {
        self.paid.as_ref()?.video.as_ref()
    }

    fn identity(&self) -> GalleryKey {
        (
            self.chat,
            self.message_id,
            self.paid.as_ref().map(|page| page.key),
        )
    }

    fn reveal_key(&self) -> RevealKey {
        (
            self.identity(),
            self.bytes.as_ref().map(SharedBytes::fingerprint),
        )
    }

    fn original(&self) -> Option<&SharedBytes> {
        self.bytes.as_ref().filter(|bytes| {
            !self.covered
                && !self.protected
                && self.still == PhotoStill::Original
                && !bytes.is_empty()
        })
    }
}

// PagerState tracks offsets. Preserve them across redraws, but anchor the
// next pager to the visible message when history inserts or removes pages.
struct PageOrder<'a>(&'a [GalleryItem]);

impl Hash for PageOrder<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.len().hash(state);
        for item in self.0 {
            item.identity().hash(state);
        }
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
        let Some(attachment) = &msg.attachment else {
            continue;
        };
        let (bytes, width, height, caption, still, spoiler) = match attachment {
            MessageAttachment::Photo {
                bytes,
                width,
                height,
                caption,
                still,
                spoiler,
            }
            | MessageAttachment::LivePhoto {
                bytes,
                width,
                height,
                caption,
                still,
                spoiler,
                ..
            } => (bytes, width, height, caption, *still, spoiler),
            _ => continue,
        };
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
            still,
            protected: !msg.can_save_attachment() || attachment.original_photo().is_none(),
            covered: *spoiler,
            paid: None,
        });
    }
}

pub(crate) fn avatar_gallery_item(
    chat: ChatId,
    bytes: SharedBytes,
    sender_name: String,
    caption: String,
) -> GalleryItem {
    GalleryItem {
        chat,
        message_id: 0,
        bytes: Some(bytes),
        width: 0,
        height: 0,
        sender_name,
        time_label: String::new(),
        caption,
        still: PhotoStill::Original,
        protected: false,
        covered: false,
        paid: None,
    }
}

#[composable]
pub(crate) fn MediaGalleryDialog(
    items: Vec<GalleryItem>,
    initial_target: (ChatId, i64),
    palette: CrangramPalette,
    on_close: Callback,
    message_vm: Option<Handle<ChatViewModel>>,
) {
    GalleryDialog(
        items,
        (initial_target.0, initial_target.1, None),
        palette,
        on_close,
        message_vm,
    );
}

#[composable]
fn GalleryDialog(
    items: Vec<GalleryItem>,
    initial_target: GalleryKey,
    palette: CrangramPalette,
    on_close: Callback,
    message_vm: Option<Handle<ChatViewModel>>,
) {
    let visible = key(initial_target, || rememberMutableStateOf(|| initial_target));
    let selected = visible.get();
    let Some(initial) = items.iter().position(|it| it.identity() == selected) else {
        LaunchedEffect(selected, async move |_| on_close.call());
        return;
    };
    let focus = local_focus_manager().current();
    LaunchedEffect((), async move |_| {
        let _ = focus.clear_focus();
    });
    let pager = key((initial_target, PageOrder(&items)), || {
        rememberPagerState(initial)
    });
    // The originating attachment requires a reveal before it opens this dialog.
    // A neighboring page or a replacement with the same message ID does not inherit it.
    let revealed = key(initial_target, || {
        rememberMutableStateOf(|| {
            let mut initial_reveals = BTreeSet::new();
            if items[initial].covered {
                initial_reveals.insert(items[initial].reveal_key());
            }
            initial_reveals
        })
    });
    let opened = revealed.get();
    let mut items = items;
    for item in &mut items {
        if item.covered {
            item.covered = !opened.contains(&item.reveal_key());
        }
    }
    let total = items.len();
    let items = Rc::new(items);
    let index = pager.current_page().min(total - 1);
    let current = items[index].clone();
    let zoom = remember(ZoomState::new).with(|s| *s);
    let show_more = rememberMutableStateOf(|| false);
    let header_size = rememberMutableStateOf(|| Size::ZERO);
    let footer_size = rememberMutableStateOf(|| Size::ZERO);
    let identity = current.identity();
    LaunchedEffect(
        (
            identity,
            current.bytes.as_ref().map(SharedBytes::fingerprint),
            current.covered,
        ),
        async move |_| {
            visible.set(identity);
            zoom.reset();
            show_more.set(false);
        },
    );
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
            Box(
                Modifier::empty()
                    .fill_max_size()
                    .test_tag("media-gallery-modal"),
                BoxSpec::new(),
                move || {
                    Box(
                        Modifier::empty().fill_max_size().blur(24.0.into()),
                        BoxSpec::new(),
                        move || crate::wallpaper::Wallpaper(palette),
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
                            if photo.covered {
                                let id = photo.reveal_key();
                                CoveredPage(
                                    photo.message_id,
                                    palette,
                                    Callback::new(move || {
                                        let mut entries = revealed.get_non_reactive();
                                        entries.insert(id);
                                        revealed.set(entries);
                                    }),
                                );
                            } else if i == index
                                && let Some(page) = photo.paid.clone()
                                && let Some(vm) = message_vm
                            {
                                key(page.key, || {
                                    if let Some(video) = page.video {
                                        let bounds =
                                            Modifier::empty().fill_max_size().padding_each(
                                                insets.left,
                                                header_size.get().height,
                                                insets.right,
                                                footer_size.get().height,
                                            );
                                        crate::media_player::PaidAlbumVideo(
                                            page.key, video, vm, palette, bounds,
                                        );
                                    } else {
                                        paid_album::PaidPage(photo, page.key, state, palette, vm);
                                    }
                                });
                            } else {
                                GalleryPage(photo, state, palette, message_vm);
                            }
                        },
                    );
                    let safe = Modifier::empty().fill_max_width().padding_each(
                        insets.left + 12.0,
                        0.0,
                        insets.right + 12.0,
                        0.0,
                    );
                    let top = safe
                        .clone()
                        .align(Alignment::TOP_CENTER)
                        .report_size_state(header_size)
                        .padding_each(0.0, insets.top + 8.0, 0.0, 0.0);
                    let title = item.sender_name.clone();
                    let mut subtitle = format!("{} of {total}", index + 1);
                    if !item.time_label.is_empty() {
                        subtitle.push_str(" · ");
                        subtitle.push_str(&item.time_label);
                    }
                    let video = item.video().is_some();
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
                            if !video {
                                VectorIconButtonWithModifier(
                                    IconKind::More,
                                    IconButtonSpec::round(
                                        palette.surface,
                                        palette.text_primary,
                                        44.0,
                                    ),
                                    Modifier::empty().test_tag("gallery-more"),
                                    move || show_more.set(!show_more.get_non_reactive()),
                                );
                            }
                        },
                    );
                    if !video && show_more.get() {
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
                                if let (Some(raw), Some(vm)) = (item_menu.original(), message_vm) {
                                    let raw = raw.clone();
                                    let chat = item_menu.chat;
                                    let id = item_menu.message_id;
                                    Text(
                                        "Save photo",
                                        Modifier::empty()
                                            .fill_max_width()
                                            .clickable(move |_: Point| {
                                                vm.get().on_gallery_photo(
                                                    chat,
                                                    id,
                                                    &raw,
                                                    PhotoDestination::Save,
                                                );
                                                show_more.set(false);
                                            })
                                            .padding_vertical(4.0),
                                        text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                                    );
                                }
                            },
                        );
                    }
                    let bottom = safe
                        .align(Alignment::BOTTOM_CENTER)
                        .report_size_state(footer_size)
                        .padding_each(0.0, 0.0, 0.0, insets.bottom + 10.0);
                    let list = Rc::clone(&pages);
                    let item = item.clone();
                    Column(
                        bottom,
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            if !item.covered && !item.caption.is_empty() {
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
                            GalleryStrip(Rc::clone(&list), index, pager, zoom, palette, message_vm);
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn CoveredPage(message_id: i64, palette: CrangramPalette, reveal: Callback) {
    BoxWithConstraints(
        Modifier::empty()
            .fill_max_size()
            .test_tag(format!("gallery-reveal-{message_id}")),
        move |scope| {
            let bounds = scope.constraints();
            crate::media_cards::MediaSpoilerVeil(
                message_id,
                bounds.max_width,
                bounds.max_height,
                0.0,
                palette,
                reveal.clone(),
            );
        },
    );
}

#[composable(no_skip)]
pub(crate) fn zoomed_image(zoom: Option<ZoomState>, viewport: Size, pixels: Size) -> Modifier {
    let mut modifier = Modifier::empty().fill_max_size();
    if let Some(zoom) = zoom {
        if pixels.width > 0.0 && pixels.height > 0.0 {
            let fit = (viewport.width / pixels.width).min(viewport.height / pixels.height);
            if fit > 0.0 {
                zoom.set_content_bounds(
                    viewport,
                    Size::new(pixels.width * fit, pixels.height * fit),
                );
                // Pan uses layout units. Native zoom maps a source pixel
                // to a physical display pixel. Smaller photos start at fit.
                let native = 1.0 / (fit * density().density());
                zoom.set_double_tap_scale(if native > 1.0 { native } else { 2.0 });
            }
        }
        modifier = modifier.zoomable(zoom).graphics_layer(move || zoom.layer());
    }
    modifier
}

#[composable(no_skip)]
pub(crate) fn PhotoDownloadButton(
    still: PhotoStill,
    message_id: i64,
    palette: CrangramPalette,
    on_request: impl Fn(i64) + 'static,
) {
    let PhotoStill::Deferred { photo_id, size } = still else {
        return;
    };
    let label = size.map_or_else(
        || "Download photo".to_owned(),
        |bytes| format!("Download · {}", crangram_client::format_byte_size(bytes)),
    );
    crate::widgets::PillButton(
        label,
        palette.surface_elevated,
        palette.accent_text,
        Modifier::empty().test_tag(format!("photo-download-{message_id}")),
        move || on_request(photo_id),
    );
}

#[composable(no_skip)]
fn GalleryPage(
    photo: GalleryItem,
    zoom: Option<ZoomState>,
    palette: CrangramPalette,
    vm: Option<Handle<ChatViewModel>>,
) {
    BoxWithConstraints(Modifier::empty().fill_max_size(), move |scope| {
        let bounds = scope.constraints();
        let viewport = Size::new(bounds.max_width, bounds.max_height);
        let mut pixels = Size::new(photo.width as f32, photo.height as f32);
        let image = photo.bytes.as_ref().filter(|b| !b.is_empty()).map(|bytes| {
            // Keep the original pixels available across every transform.
            rememberAsyncImage(crate::photo_request(photo.chat, photo.message_id, bytes)).value()
        });
        if let Some(ImageLoadState::Ready(bitmap)) = &image {
            pixels = Size::new(bitmap.width() as f32, bitmap.height() as f32);
        }
        let modifier = zoomed_image(zoom, viewport, pixels);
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
                    _ if matches!(photo.still, PhotoStill::Original | PhotoStill::Preview) => {
                        Text(
                            "Photo unavailable",
                            Modifier::empty(),
                            text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
                        );
                    }
                    _ => {}
                }
                if let Some(vm) = vm
                    && let PhotoStill::Deferred { .. } = photo.still
                {
                    PhotoDownloadButton(photo.still, photo.message_id, palette, move |photo_id| {
                        vm.get()
                            .on_download_photo(photo.chat, photo.message_id, photo_id);
                    });
                } else if photo.still == PhotoStill::Downloading
                    || matches!(image, Some(ImageLoadState::Loading))
                {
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
    message_vm: Option<Handle<ChatViewModel>>,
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
            let video = items[index].video().is_some();
            let label = items[index].video().map_or_else(
                || format!("{:.0}%", zoom.scale() * 100.0),
                |v| crate::widgets::format_duration(v.seconds.max(0) as u32),
            );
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
                        Modifier::empty().test_tag(if video {
                            "gallery-video-duration"
                        } else {
                            "gallery-scale"
                        }),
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
            if let Some(raw) = item.original() {
                let id = item.message_id;
                let chat = item.chat;
                let can_share = sheet.is_supported();
                if can_share || message_vm.is_some() {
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
                                        if let Some(vm) = message_vm {
                                            vm.get().on_gallery_photo(
                                                chat,
                                                id,
                                                &raw,
                                                PhotoDestination::Share,
                                            );
                                        } else {
                                            let name = raw.photo_file_name(id);
                                            crate::save_files::share_photo(
                                                sheet.as_ref(),
                                                name,
                                                &raw,
                                            );
                                        }
                                    },
                                );
                            }
                            if let Some(vm) = message_vm {
                                let raw = raw.clone();
                                VectorIconButtonWithModifier(
                                    IconKind::Download,
                                    spec,
                                    Modifier::empty().test_tag("gallery-save-btn"),
                                    move || {
                                        vm.get().on_gallery_photo(
                                            chat,
                                            id,
                                            &raw,
                                            PhotoDestination::Save,
                                        );
                                    },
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
            .test_tag(item.paid.as_ref().map_or_else(
                || format!("gallery-thumb-{}", item.message_id),
                |page| format!("paid-thumb-{}-{}", item.message_id, page.key.index),
            ))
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
            if item.covered {
                Box(
                    Modifier::empty()
                        .fill_max_size()
                        .test_tag(format!("gallery-covered-thumb-{}", item.message_id)),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || VectorIcon(IconKind::Eye, palette.text_secondary, 18.0),
                );
            } else if let Some(raw) = item.bytes.clone()
                && !raw.is_empty()
            {
                AsyncImage(
                    crate::photo_request(item.chat, item.message_id, &raw),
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
