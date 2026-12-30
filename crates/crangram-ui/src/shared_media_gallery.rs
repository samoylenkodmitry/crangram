// Multi-column pinch-zoomable shared media gallery grid (`L720`) and interactive
// month/year timeline scrubber (`L721`) for Chat Info.

use std::sync::Arc;

use crangram_client::{ChatId, ClientCommand, SharedMediaItem, SharedMediaTab};
use cranpose::{
    AsyncImage, MutableState,
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, ContentScale, ImageRequest,
        LazyListState, LinearArrangement, Modifier, Point, PointerEventKind, PointerId, Row,
        RowSpec, Size, Text, TextWithOptions, VerticalAlignment, composable, key,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::AppServices,
    icons::{IconKind, VectorIcon},
    presentation::{MediaAction, SharedMediaViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{content_image_key, single_line_options},
};

pub(crate) const MIN_GALLERY_COLUMNS: usize = 2;
pub(crate) const DEFAULT_GALLERY_COLUMNS: usize = 3;
pub(crate) const MAX_GALLERY_COLUMNS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MonthAnchor {
    pub(crate) key: (i32, u8),
    pub(crate) label: String,
    pub(crate) list_index: usize,
    pub(crate) item_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GalleryEntry {
    MonthHeader {
        key: (i32, u8),
        label: String,
        count: usize,
        month_idx: usize,
    },
    TileRow {
        key: u64,
        items: Arc<[SharedMediaItem]>,
        columns: usize,
        month_idx: usize,
    },
}

#[derive(Clone)]
pub(crate) struct GalleryLayout {
    pub(crate) entries: Arc<[GalleryEntry]>,
    pub(crate) months: Arc<[MonthAnchor]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GalleryZoomStep {
    /// Fewer, larger columns (pinch out / zoom in).
    LargerTiles,
    /// More, denser columns (pinch in / zoom out).
    DenserGrid,
}

pub(crate) fn is_gallery_tab(tab: SharedMediaTab) -> bool {
    matches!(
        tab,
        SharedMediaTab::Media
            | SharedMediaTab::Photos
            | SharedMediaTab::Videos
            | SharedMediaTab::VideoNotes
            | SharedMediaTab::Gifs
    )
}

pub(crate) fn month_bucket(unix_secs: i32) -> ((i32, u8), String) {
    if unix_secs <= 0 {
        return ((0, 0), "Recent".to_owned());
    }
    let days = i64::from(unix_secs).div_euclid(86_400);
    let (year, month) = civil_year_month_from_days(days);
    let name = match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    ((year, month), format!("{name} {year}"))
}

// Howard Hinnant's civil-from-days algorithm: maps days since 1970-01-01 to (year, month 1..=12).
fn civil_year_month_from_days(days: i64) -> (i32, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year as i32, m as u8)
}

pub(crate) fn build_gallery_layout(
    items: &[SharedMediaItem],
    columns: usize,
    header_offset: usize,
) -> GalleryLayout {
    let cols = columns.clamp(MIN_GALLERY_COLUMNS, MAX_GALLERY_COLUMNS);
    let mut grouped: Vec<((i32, u8), String, Vec<SharedMediaItem>)> = Vec::new();
    for item in items {
        let (bucket_key, label) = month_bucket(item.date);
        if let Some(last) = grouped.last_mut()
            && last.0 == bucket_key
        {
            last.2.push(item.clone());
        } else {
            grouped.push((bucket_key, label, vec![item.clone()]));
        }
    }

    let show_headers = grouped.len() > 1 || grouped.first().is_some_and(|g| g.0 != (0, 0));
    let mut entries = Vec::new();
    let mut months = Vec::new();

    for (month_idx, (bucket_key, label, bucket_items)) in grouped.into_iter().enumerate() {
        let anchor_index = header_offset + entries.len();
        let count = bucket_items.len();
        months.push(MonthAnchor {
            key: bucket_key,
            label: label.clone(),
            list_index: anchor_index,
            item_count: count,
        });
        if show_headers {
            entries.push(GalleryEntry::MonthHeader {
                key: bucket_key,
                label,
                count,
                month_idx,
            });
        }
        for chunk in bucket_items.chunks(cols) {
            let first_id = chunk.first().map_or(0, |it| it.message_id.cast_unsigned());
            let row_key = (first_id << 4) ^ (cols as u64) ^ ((month_idx as u64) << 48);
            entries.push(GalleryEntry::TileRow {
                key: row_key,
                items: Arc::from(chunk),
                columns: cols,
                month_idx,
            });
        }
    }

    GalleryLayout {
        entries: Arc::from(entries),
        months: Arc::from(months),
    }
}

pub(crate) fn build_list_month_anchors(
    items: &[SharedMediaItem],
    header_offset: usize,
) -> Arc<[MonthAnchor]> {
    let mut months: Vec<MonthAnchor> = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let (bucket_key, label) = month_bucket(item.date);
        if let Some(last) = months.last_mut()
            && last.key == bucket_key
        {
            last.item_count += 1;
        } else {
            months.push(MonthAnchor {
                key: bucket_key,
                label,
                list_index: header_offset + idx,
                item_count: 1,
            });
        }
    }
    Arc::from(months)
}

pub(crate) fn active_month_index(months: &[MonthAnchor], first_visible_item: usize) -> usize {
    if months.is_empty() {
        return 0;
    }
    months
        .iter()
        .rposition(|anchor| anchor.list_index <= first_visible_item)
        .unwrap_or(0)
}

pub(crate) fn apply_gallery_zoom_step(
    columns_state: MutableState<usize>,
    step: GalleryZoomStep,
    items: &[SharedMediaItem],
    header_offset: usize,
    list: LazyListState,
) {
    let current = columns_state.get_non_reactive();
    let next = match step {
        GalleryZoomStep::LargerTiles => current.saturating_sub(1).max(MIN_GALLERY_COLUMNS),
        GalleryZoomStep::DenserGrid => current.saturating_add(1).min(MAX_GALLERY_COLUMNS),
    };
    if next == current {
        return;
    }
    let old_layout = build_gallery_layout(items, current, header_offset);
    let visible = list.first_visible_item_index();
    let current_month_key = old_layout
        .months
        .get(active_month_index(&old_layout.months, visible))
        .map(|m| m.key);
    columns_state.set(next);
    if let Some(target_key) = current_month_key {
        let new_layout = build_gallery_layout(items, next, header_offset);
        if let Some(anchor) = new_layout.months.iter().find(|m| m.key == target_key)
            && visible >= header_offset
        {
            list.scroll_to_item(anchor.list_index, 0.0);
        }
    }
}

pub(crate) fn gallery_pinch_modifier(
    modifier: Modifier,
    columns_state: MutableState<usize>,
    items: Arc<[SharedMediaItem]>,
    header_offset: usize,
    list: LazyListState,
) -> Modifier {
    modifier.pointer_input("shared-gallery-pinch", move |scope| {
        let items = Arc::clone(&items);
        async move {
            scope
                .await_pointer_event_scope(|await_scope| async move {
                    let mut fingers: Vec<(PointerId, Point)> = Vec::new();
                    let mut initial_span: Option<f32> = None;
                    let mut pinch_stepped = false;
                    loop {
                        let ev = await_scope.await_pointer_event().await;
                        match ev.kind {
                            PointerEventKind::Zoom if !ev.is_consumed() => {
                                if ev.zoom_delta >= 1.12 {
                                    apply_gallery_zoom_step(
                                        columns_state,
                                        GalleryZoomStep::LargerTiles,
                                        &items,
                                        header_offset,
                                        list,
                                    );
                                    ev.consume();
                                } else if ev.zoom_delta > 0.0 && ev.zoom_delta <= 0.88 {
                                    apply_gallery_zoom_step(
                                        columns_state,
                                        GalleryZoomStep::DenserGrid,
                                        &items,
                                        header_offset,
                                        list,
                                    );
                                    ev.consume();
                                }
                            }
                            PointerEventKind::Down => {
                                if let Some(slot) = fingers.iter_mut().find(|(id, _)| *id == ev.id)
                                {
                                    slot.1 = ev.position;
                                } else {
                                    fingers.push((ev.id, ev.position));
                                }
                                if fingers.len() == 2 {
                                    initial_span =
                                        Some(finger_distance(fingers[0].1, fingers[1].1));
                                    pinch_stepped = false;
                                }
                            }
                            PointerEventKind::Move => {
                                if let Some(slot) = fingers.iter_mut().find(|(id, _)| *id == ev.id)
                                {
                                    slot.1 = ev.position;
                                }
                                if fingers.len() >= 2
                                    && !pinch_stepped
                                    && let Some(base) = initial_span
                                    && base > 12.0
                                {
                                    let span = finger_distance(fingers[0].1, fingers[1].1);
                                    let ratio = span / base;
                                    if ratio >= 1.25 {
                                        pinch_stepped = true;
                                        apply_gallery_zoom_step(
                                            columns_state,
                                            GalleryZoomStep::LargerTiles,
                                            &items,
                                            header_offset,
                                            list,
                                        );
                                        ev.consume();
                                    } else if ratio <= 0.80 {
                                        pinch_stepped = true;
                                        apply_gallery_zoom_step(
                                            columns_state,
                                            GalleryZoomStep::DenserGrid,
                                            &items,
                                            header_offset,
                                            list,
                                        );
                                        ev.consume();
                                    }
                                }
                            }
                            PointerEventKind::Up | PointerEventKind::Cancel => {
                                fingers.retain(|(id, _)| *id != ev.id);
                                if fingers.len() < 2 {
                                    initial_span = None;
                                    pinch_stepped = false;
                                }
                            }
                            _ => {}
                        }
                    }
                })
                .await;
        }
    })
}

fn finger_distance(a: Point, b: Point) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    (dx * dx + dy * dy).sqrt()
}

#[composable]
pub(crate) fn GalleryDensityBar(
    columns_state: MutableState<usize>,
    active_month: Option<String>,
    items: Arc<[SharedMediaItem]>,
    header_offset: usize,
    list: LazyListState,
    palette: CrangramPalette,
) {
    let cols = columns_state.get();
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_each(2.0, 4.0, 32.0, 4.0)
            .test_tag("shared-grid-controls"),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let month_label = active_month.clone().unwrap_or_else(|| "Gallery".to_owned());
            Text(
                month_label,
                Modifier::empty().test_tag("shared-media-month-label"),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            let items_less = Arc::clone(&items);
            let items_more = Arc::clone(&items);
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let items_in = Arc::clone(&items_less);
                    let items_out = Arc::clone(&items_more);
                    DensityChip(
                        "−",
                        "shared-grid-zoom-in",
                        "Fewer columns (larger tiles)",
                        palette,
                        move || {
                            apply_gallery_zoom_step(
                                columns_state,
                                GalleryZoomStep::LargerTiles,
                                &items_in,
                                header_offset,
                                list,
                            );
                        },
                    );
                    Text(
                        format!("{cols} cols"),
                        Modifier::empty().test_tag("shared-grid-columns-label"),
                        text_style(11.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    DensityChip(
                        "+",
                        "shared-grid-zoom-out",
                        "More columns (denser grid)",
                        palette,
                        move || {
                            apply_gallery_zoom_step(
                                columns_state,
                                GalleryZoomStep::DenserGrid,
                                &items_out,
                                header_offset,
                                list,
                            );
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn DensityChip(
    label: &'static str,
    tag: &'static str,
    description: &'static str,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    Box(
        crate::glass::pill(
            Modifier::empty()
                .size_points(26.0, 26.0)
                .content_description(description)
                .test_tag(tag)
                .clickable(move |_: Point| on_click()),
            palette.surface,
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                label,
                Modifier::empty(),
                text_style(13.0, FontWeight::BOLD, palette.text_primary),
            );
        },
    );
}

#[composable]
pub(crate) fn GalleryMonthHeader(
    label: String,
    count: usize,
    month_idx: usize,
    palette: CrangramPalette,
) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_each(4.0, 8.0, 4.0, 4.0)
            .test_tag(format!("shared-month-header-{month_idx}")),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                label.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                format!("{count}"),
                Modifier::empty(),
                text_style(11.5, FontWeight::MEDIUM, palette.text_muted),
            );
        },
    );
}

#[composable]
pub(crate) fn SharedMediaTileRow(
    chat: ChatId,
    row_items: Arc<[SharedMediaItem]>,
    columns: usize,
    profile: Handle<SharedMediaViewModel>,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let tile_height = match columns {
        2 => 152.0,
        3 => 112.0,
        4 => 86.0,
        _ => 70.0,
    };
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(0.0, 3.0),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            for item in row_items.iter() {
                let item = item.clone();
                key(item.message_id, move || {
                    SharedMediaTile(chat, item.clone(), tile_height, profile, services, palette);
                });
            }
            for pad in row_items.len()..columns {
                key(1_000_000 + pad, || {
                    Box(
                        Modifier::empty().weight(1.0).height(tile_height),
                        BoxSpec::new(),
                        || {},
                    );
                });
            }
        },
    );
}

#[composable]
fn SharedMediaTile(
    chat: ChatId,
    item: SharedMediaItem,
    height: f32,
    profile: Handle<SharedMediaViewModel>,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let action = profile.get().action().collectAsStateWithLifecycle().get();
    let selecting = matches!(action, MediaAction::Select(_));
    let selected = match &action {
        MediaAction::Select(ids) => item.forward_id.is_some_and(|id| ids.contains(&id)),
        _ => false,
    };
    let msg_id = item.message_id;
    let forward_id = item.forward_id;
    let title = item.title;
    let time_label = item.time_label;
    let thumb = item.thumb_bytes;

    Box(
        Modifier::empty()
            .weight(1.0)
            .height(height)
            .rounded_corners(12.0)
            .background(palette.surface)
            .clip_to_bounds()
            .test_tag(format!("shared-item-{msg_id}"))
            .clickable(move |_: Point| {
                if selecting {
                    if let Some(fid) = forward_id {
                        profile.get().on_toggle(fid);
                    }
                } else {
                    services
                        .get()
                        .telegram
                        .dispatch(ClientCommand::CloseChatInfo);
                    services
                        .get()
                        .telegram
                        .dispatch(ClientCommand::JumpToMessage {
                            chat,
                            message_id: msg_id,
                        });
                }
            }),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if let Some(raw) = thumb.clone().filter(|b| !b.is_empty()) {
                let key = content_image_key(&format!("shared-tile-{msg_id}"), &raw);
                AsyncImage(
                    ImageRequest::bytes(key, raw.to_arc()),
                    Some(title.clone()),
                    Modifier::empty().fill_max_size(),
                    ContentScale::Crop,
                    || {},
                    |_| {},
                );
            } else {
                let title_inner = title.clone();
                Column(
                    Modifier::empty().padding(8.0),
                    ColumnSpec::new()
                        .horizontal_alignment(
                            cranpose::prelude::HorizontalAlignment::CenterHorizontally,
                        )
                        .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                    move || {
                        VectorIcon(IconKind::Photo, palette.accent_text, 20.0);
                        TextWithOptions(
                            title_inner.clone(),
                            Modifier::empty(),
                            text_style(11.0, FontWeight::MEDIUM, palette.text_primary),
                            single_line_options(),
                        );
                    },
                );
            }
            if !time_label.is_empty() {
                let time_inner = time_label.clone();
                Box(
                    Modifier::empty()
                        .align(Alignment::BOTTOM_END)
                        .padding(4.0)
                        .background(Color::from_rgba_u8(6, 12, 24, 152))
                        .rounded_corners(6.0)
                        .padding_symmetric(5.0, 2.0),
                    BoxSpec::new(),
                    move || {
                        TextWithOptions(
                            time_inner.clone(),
                            Modifier::empty(),
                            text_style(9.5, FontWeight::MEDIUM, Color::WHITE),
                            single_line_options(),
                        );
                    },
                );
            }
            if selecting && let Some(fid) = forward_id {
                Box(
                    Modifier::empty().align(Alignment::TOP_END).padding(5.0),
                    BoxSpec::new(),
                    move || {
                        cranpose::liquid::LiquidTheme(palette.liquid_theme(), move || {
                            cranpose::liquid::LiquidCheckbox(
                                Modifier::empty()
                                    .test_tag(format!("shared-check-{fid}"))
                                    .content_description("Select item"),
                                selected,
                                move |_| profile.get().on_toggle(fid),
                            );
                        });
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn SharedMediaMonthScrubber(
    months: Arc<[MonthAnchor]>,
    list: LazyListState,
    palette: CrangramPalette,
    modifier: Modifier,
) {
    if months.len() < 2 {
        return;
    }
    let track_size = rememberMutableStateOf(|| Size::ZERO);
    let scrubbed_idx = rememberMutableStateOf(|| Option::<usize>::None);
    let active_idx = scrubbed_idx
        .get()
        .unwrap_or_else(|| active_month_index(&months, list.first_visible_item_index()))
        .min(months.len().saturating_sub(1));
    let active_label = months[active_idx].label.clone();
    let total = months.len();
    let thumb_fraction = if total > 1 {
        active_idx as f32 / (total - 1) as f32
    } else {
        0.0
    };
    let track_height = track_size.get().height;
    let thumb_offset_y = ((track_height - 28.0).max(0.0) * thumb_fraction).round();
    let months_drag = Arc::clone(&months);

    Row(
        modifier,
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let overlay_text = active_label.clone();
            Box(
                crate::glass::pill(
                    Modifier::empty()
                        .padding_symmetric(9.0, 4.0)
                        .test_tag("shared-media-month-overlay"),
                    palette.surface_elevated,
                ),
                BoxSpec::new(),
                move || {
                    TextWithOptions(
                        overlay_text.clone(),
                        Modifier::empty(),
                        text_style(11.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                },
            );
            let drag_months = Arc::clone(&months_drag);
            Box(
                crate::glass::pill(
                    Modifier::empty()
                        .width(22.0)
                        .height(180.0)
                        .report_size_state(track_size)
                        .test_tag("shared-media-month-scrubber")
                        .pointer_input("shared-month-scrub", move |scope| {
                            let drag_months = Arc::clone(&drag_months);
                            async move {
                                scope
                                    .await_pointer_event_scope(|await_scope| async move {
                                        let mut scrubbing = false;
                                        loop {
                                            let ev = await_scope.await_pointer_event().await;
                                            match ev.kind {
                                                PointerEventKind::Down => {
                                                    scrubbing = true;
                                                    jump_to_scrub_y(
                                                        ev.position.y,
                                                        track_size.get_non_reactive().height,
                                                        &drag_months,
                                                        scrubbed_idx,
                                                        list,
                                                    );
                                                    ev.consume();
                                                }
                                                PointerEventKind::Move if scrubbing => {
                                                    jump_to_scrub_y(
                                                        ev.position.y,
                                                        track_size.get_non_reactive().height,
                                                        &drag_months,
                                                        scrubbed_idx,
                                                        list,
                                                    );
                                                    ev.consume();
                                                }
                                                PointerEventKind::Up | PointerEventKind::Cancel => {
                                                    scrubbing = false;
                                                }
                                                _ => {}
                                            }
                                        }
                                    })
                                    .await;
                            }
                        }),
                    palette.surface,
                ),
                BoxSpec::new().content_alignment(Alignment::TOP_CENTER),
                move || {
                    Box(
                        Modifier::empty()
                            .offset(0.0, thumb_offset_y)
                            .size_points(12.0, 28.0)
                            .rounded_corners(6.0)
                            .background(palette.accent),
                        BoxSpec::new(),
                        || {},
                    );
                },
            );
        },
    );
}

fn jump_to_scrub_y(
    y: f32,
    height: f32,
    months: &[MonthAnchor],
    scrubbed_idx: MutableState<Option<usize>>,
    list: LazyListState,
) {
    if months.is_empty() {
        return;
    }
    let h = height.max(1.0);
    let frac = (y / h).clamp(0.0, 1.0);
    let idx = ((frac * (months.len().saturating_sub(1)) as f32).round() as usize)
        .min(months.len().saturating_sub(1));
    scrubbed_idx.set(Some(idx));
    list.scroll_to_item(months[idx].list_index, 0.0);
}
