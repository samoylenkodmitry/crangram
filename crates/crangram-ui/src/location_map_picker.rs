//! Interactive Liquid Glass map pin picker canvas and nearby venue search section (`M11`,
//! `README.md:726-727`).

use std::sync::Arc;

use crangram_client::{ChatId, VenueSearchResult, VenueSearchState, VenueShareDraft};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Color, Column, ColumnSpec, LinearArrangement, Modifier,
        Point, PointerEventKind, Rect, Row, RowSpec, Size, Stroke, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconKind, VectorIcon},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, InputFieldSpec, PillButtonEnabled, StyledTextField, single_line_options},
};

const MIN_MAP_ZOOM: u8 = 2;
const MAX_MAP_ZOOM: u8 = 16;

fn map_spans(zoom: u8) -> (f64, f64) {
    let shift = zoom.saturating_sub(MIN_MAP_ZOOM).min(14);
    let scale = f64::from(1u32 << shift);
    let lat_span = (160.0 / scale).clamp(0.01, 160.0);
    let lon_span = (340.0 / scale).clamp(0.02, 340.0);
    (lat_span, lon_span)
}

fn point_to_coords(pos: Point, size: Size, center: (f64, f64), zoom: u8) -> Option<(f64, f64)> {
    if size.width <= 1.0 || size.height <= 1.0 {
        return None;
    }
    let (lat_span, lon_span) = map_spans(zoom);
    let nx = f64::from((pos.x / size.width).clamp(0.0, 1.0)) - 0.5;
    let ny = 0.5 - f64::from((pos.y / size.height).clamp(0.0, 1.0));
    let lat = (center.0 + ny * lat_span).clamp(-89.99999, 89.99999);
    let lon = (center.1 + nx * lon_span).clamp(-179.99999, 179.99999);
    Some((lat, lon))
}

fn coords_to_point_in_bounds(
    coords: (f64, f64),
    size: Size,
    center: (f64, f64),
    zoom: u8,
) -> Option<Point> {
    if size.width <= 1.0 || size.height <= 1.0 {
        return None;
    }
    let (lat_span, lon_span) = map_spans(zoom);
    let nx = (coords.1 - center.1) / lon_span + 0.5;
    let ny = 0.5 - (coords.0 - center.0) / lat_span;
    if !(0.0..=1.0).contains(&nx) || !(0.0..=1.0).contains(&ny) {
        return None;
    }
    Some(Point::new(nx as f32 * size.width, ny as f32 * size.height))
}

fn write_coords(lat_field: TextFieldState, lon_field: TextFieldState, lat: f64, lon: f64) {
    lat_field.set_text(format!("{lat:.5}"));
    lon_field.set_text(format!("{lon:.5}"));
}

#[composable]
pub(crate) fn InteractiveMapPinCanvas(
    pin: Option<(f64, f64)>,
    live_mode: bool,
    venues: Arc<[VenueSearchResult]>,
    lat_field: TextFieldState,
    lon_field: TextFieldState,
    palette: CrangramPalette,
) {
    let zoom = rememberMutableStateOf(|| 10u8);
    let initial_center = pin
        .or_else(|| venues.first().map(|v| (v.lat, v.lon)))
        .unwrap_or((0.0f64, 0.0f64));
    let center = rememberMutableStateOf(|| initial_center);
    let canvas_size = rememberMutableStateOf(|| Size::ZERO);

    let current_zoom = zoom.get();
    let current_center = center.get();
    let bg_top = if palette.is_dark {
        Color::from_rgba_u8(16, 36, 58, 255)
    } else {
        Color::from_rgba_u8(204, 228, 246, 255)
    };
    let bg_bottom = if palette.is_dark {
        Color::from_rgba_u8(10, 24, 42, 255)
    } else {
        Color::from_rgba_u8(182, 214, 238, 255)
    };
    let grid_color = if palette.is_dark {
        Color::from_rgba_u8(130, 185, 235, 38)
    } else {
        Color::from_rgba_u8(40, 96, 148, 44)
    };
    let contour_color = if palette.is_dark {
        Color::from_rgba_u8(54, 152, 128, 56)
    } else {
        Color::from_rgba_u8(116, 186, 142, 72)
    };
    let pin_color = palette.danger_red;
    let accent = palette.accent;
    let venues_overlay = Arc::clone(&venues);

    Box(
        Modifier::empty()
            .fill_max_width()
            .height(132.0)
            .rounded_corners(14.0)
            .clip_to_bounds()
            .report_size_state(canvas_size)
            .test_tag("location-map-canvas")
            .draw_behind(move |scope| {
                let sz = scope.size();
                if sz.width <= 1.0 || sz.height <= 1.0 {
                    return;
                }
                scope.draw_rect(Brush::vertical_gradient(
                    vec![bg_top, bg_bottom],
                    0.0,
                    sz.height,
                ));
                // Subtle stylized terrain patches to anchor spatial orientation.
                scope.draw_circle(
                    Brush::solid(contour_color),
                    Point::new(sz.width * 0.24, sz.height * 0.36),
                    sz.height * 0.42,
                );
                scope.draw_circle(
                    Brush::solid(contour_color),
                    Point::new(sz.width * 0.78, sz.height * 0.68),
                    sz.height * 0.36,
                );
                // Graticule grid lines.
                let grid_brush = Brush::solid(grid_color);
                for col in 1..6 {
                    let x = sz.width * (col as f32 / 6.0);
                    scope.draw_line(
                        grid_brush.clone(),
                        Point::new(x, 0.0),
                        Point::new(x, sz.height),
                        Stroke::new(1.0),
                    );
                }
                for row in 1..4 {
                    let y = sz.height * (row as f32 / 4.0);
                    scope.draw_line(
                        grid_brush.clone(),
                        Point::new(0.0, y),
                        Point::new(sz.width, y),
                        Stroke::new(1.0),
                    );
                }
                // Draw active movable pin when within viewport, or subtle center crosshair.
                if let Some(coords) = pin {
                    if let Some(pt) =
                        coords_to_point_in_bounds(coords, sz, current_center, current_zoom)
                    {
                        if live_mode {
                            let halo = Color(accent.0, accent.1, accent.2, 0.28);
                            scope.draw_circle(Brush::solid(halo), pt, 20.0);
                            scope.draw_circle_stroked(
                                Brush::solid(accent),
                                pt,
                                20.0,
                                Stroke::new(1.5),
                            );
                        }
                        scope.draw_circle(
                            Brush::solid(Color::from_rgba_u8(0, 0, 0, 72)),
                            Point::new(pt.x, pt.y + 8.0),
                            6.0,
                        );
                        scope.draw_circle(
                            Brush::solid(pin_color),
                            Point::new(pt.x, pt.y - 4.0),
                            8.5,
                        );
                        scope.draw_circle(
                            Brush::solid(Color::WHITE),
                            Point::new(pt.x, pt.y - 4.0),
                            3.2,
                        );
                    }
                } else {
                    let mid = Point::new(sz.width * 0.5, sz.height * 0.5);
                    scope.draw_rect_at(
                        Rect::from_origin_size(
                            Point::new(mid.x - 9.0, mid.y - 0.75),
                            Size::new(18.0, 1.5),
                        ),
                        grid_brush.clone(),
                    );
                    scope.draw_rect_at(
                        Rect::from_origin_size(
                            Point::new(mid.x - 0.75, mid.y - 9.0),
                            Size::new(1.5, 18.0),
                        ),
                        grid_brush,
                    );
                }
            })
            .pointer_input("location-map-drag", move |scope| async move {
                scope
                    .await_pointer_event_scope(|await_scope| async move {
                        let mut dragging = false;
                        loop {
                            let ev = await_scope.await_pointer_event().await;
                            match ev.kind {
                                PointerEventKind::Down => {
                                    dragging = true;
                                    if let Some((lat, lon)) = point_to_coords(
                                        ev.position,
                                        canvas_size.get_non_reactive(),
                                        center.get_non_reactive(),
                                        zoom.get_non_reactive(),
                                    ) {
                                        write_coords(lat_field, lon_field, lat, lon);
                                    }
                                    ev.consume();
                                }
                                PointerEventKind::Move if dragging => {
                                    if let Some((lat, lon)) = point_to_coords(
                                        ev.position,
                                        canvas_size.get_non_reactive(),
                                        center.get_non_reactive(),
                                        zoom.get_non_reactive(),
                                    ) {
                                        write_coords(lat_field, lon_field, lat, lon);
                                    }
                                    ev.consume();
                                }
                                PointerEventKind::Up | PointerEventKind::Cancel => {
                                    dragging = false;
                                }
                                _ => {}
                            }
                        }
                    })
                    .await;
            }),
        BoxSpec::new(),
        move || {
            let measured = canvas_size.get();
            for (idx, venue) in venues_overlay.iter().take(12).enumerate() {
                let Some(pt) = coords_to_point_in_bounds(
                    (venue.lat, venue.lon),
                    measured,
                    current_center,
                    current_zoom,
                ) else {
                    continue;
                };
                let (vlat, vlon) = (venue.lat, venue.lon);
                Box(
                    Modifier::empty()
                        .align(Alignment::TOP_START)
                        .offset((pt.x - 5.0).round(), (pt.y - 5.0).round())
                        .size_points(10.0, 10.0)
                        .rounded_corners(5.0)
                        .background(palette.accent)
                        .test_tag(format!("location-map-venue-pin-{idx}"))
                        .clickable(move |_: Point| write_coords(lat_field, lon_field, vlat, vlon)),
                    BoxSpec::new(),
                    || {},
                );
            }
            let status_label = match pin {
                Some((lat, lon)) => format!("{lat:.4}, {lon:.4} · z{current_zoom}"),
                None => format!("Tap or drag map to place pin · z{current_zoom}"),
            };
            Box(
                crate::glass::pill(
                    Modifier::empty()
                        .align(Alignment::BOTTOM_START)
                        .padding(8.0)
                        .padding_symmetric(9.0, 4.0)
                        .test_tag("location-map-readout"),
                    palette.surface,
                ),
                BoxSpec::new(),
                move || {
                    TextWithOptions(
                        status_label.clone(),
                        Modifier::empty(),
                        text_style(11.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                },
            );
            Row(
                Modifier::empty().align(Alignment::TOP_END).padding(8.0),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    MapControlPill("-", "location-map-zoom-out", palette, move || {
                        if let Some(p) = pin {
                            center.set(p);
                        }
                        zoom.set(zoom.get_non_reactive().saturating_sub(1).max(MIN_MAP_ZOOM));
                    });
                    MapControlPill("+", "location-map-zoom-in", palette, move || {
                        if let Some(p) = pin {
                            center.set(p);
                        }
                        zoom.set(zoom.get_non_reactive().saturating_add(1).min(MAX_MAP_ZOOM));
                    });
                },
            );
        },
    );
}

#[composable]
fn MapControlPill(
    label: &'static str,
    tag: &'static str,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    Box(
        crate::glass::pill(
            Modifier::empty()
                .size_points(28.0, 28.0)
                .test_tag(tag)
                .clickable(move |_: Point| on_click()),
            palette.surface,
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                label,
                Modifier::empty(),
                text_style(14.0, FontWeight::BOLD, palette.text_primary),
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct VenueSearchTarget {
    pub(crate) chat: ChatId,
    pub(crate) coords: Option<(f64, f64)>,
    pub(crate) reply_to_id: Option<i64>,
    pub(crate) topic_id: Option<i32>,
}

#[composable]
pub(crate) fn NearbyVenuesSection(
    target: VenueSearchTarget,
    query_field: TextFieldState,
    venue_state: Arc<VenueSearchState>,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    on_sent: Callback,
) {
    let VenueSearchTarget {
        chat,
        coords,
        reply_to_id,
        topic_id,
    } = target;
    let can_search = coords.is_some();
    let results: Vec<VenueSearchResult> = venue_state.results.clone();
    let loading = venue_state.loading;
    let error = venue_state.error.clone();
    let searched_before = venue_state.lat.is_some();

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Nearby Places",
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledTextField(
                        query_field,
                        InputFieldSpec::single_line("Search cafés, parks, addresses…"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("location-venue-search-input"),
                        palette,
                    );
                    PillButtonEnabled(
                        "Find".to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        can_search && !loading,
                        Modifier::empty().test_tag("location-venue-search-btn"),
                        move || {
                            if let Some((lat, lon)) = coords {
                                vm.get().on_search_nearby_venues(
                                    chat,
                                    lat,
                                    lon,
                                    query_field.text(),
                                );
                            }
                        },
                    );
                },
            );
            if loading {
                Text(
                    "Searching nearby places…",
                    Modifier::empty().test_tag("location-venue-loading"),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else if let Some(err) = error.as_deref() {
                Text(
                    err.to_owned(),
                    Modifier::empty().test_tag("location-venue-error"),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            } else if results.is_empty() && searched_before {
                Text(
                    "No nearby places found here. Try another query or move the pin.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                for (idx, venue) in results.iter().take(8).enumerate() {
                    let item = venue.clone();
                    let title = venue.title.clone();
                    let addr = if venue.address.is_empty() {
                        format!("{:.4}, {:.4}", venue.lat, venue.lon)
                    } else {
                        venue.address.clone()
                    };
                    let sent = on_sent.clone();
                    Row(
                        Modifier::empty()
                            .fill_max_width()
                            .background(palette.surface_elevated)
                            .rounded_corners(10.0)
                            .test_tag(format!("location-venue-row-{idx}"))
                            .clickable(move |_: Point| {
                                vm.get().on_send_venue(VenueShareDraft {
                                    chat,
                                    lat: item.lat,
                                    lon: item.lon,
                                    title: item.title.clone(),
                                    address: item.address.clone(),
                                    provider: item.provider.clone(),
                                    venue_id: item.venue_id.clone(),
                                    venue_type: item.venue_type.clone(),
                                    reply_to_id,
                                    topic_id,
                                });
                                vm.get().on_clear_venue_search();
                                sent.call();
                            })
                            .padding_symmetric(10.0, 8.0),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            VectorIcon(IconKind::Location, palette.accent_text, 16.0);
                            let t = title.clone();
                            let a = addr.clone();
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                move || {
                                    TextWithOptions(
                                        t.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            13.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_primary,
                                        ),
                                        single_line_options(),
                                    );
                                    TextWithOptions(
                                        a.clone(),
                                        Modifier::empty(),
                                        text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                                        single_line_options(),
                                    );
                                },
                            );
                        },
                    );
                }
            }
        },
    );
}
