//! Interactive Liquid Glass Web Mercator map pin picker with geographic raster tiles
//! (via Cranpose's shared image loader + HTTP client, with offline coordinate-grid fallback)
//! and nearby venue search section (`M11`, `README.md:726-727`).

use std::{f64::consts::PI, sync::Arc};

use crangram_client::{ChatId, VenueSearchResult, VenueSearchState, VenueShareDraft};
use cranpose::{
    prelude::{
        Alignment, BitmapPainter, Box, BoxSpec, Brush, Color, Column, ColumnSpec, ContentScale,
        Image, ImageRequest, LinearArrangement, Modifier, Point, PointerEventKind, Rect, Row,
        RowSpec, Size, Stroke, Text, TextFieldState, TextWithOptions, VerticalAlignment,
        composable, key, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;
use cranpose_services::{ImageLoadState, rememberAsyncImage};

use crate::{
    icons::{IconKind, VectorIcon},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, InputFieldSpec, PillButtonEnabled, StyledTextField, single_line_options},
};

const MIN_MAP_ZOOM: u8 = 2;
const MAX_MAP_ZOOM: u8 = 18;
const TILE_SIZE_DP: f64 = 256.0;
const MAX_MERCATOR_LAT: f64 = 85.051_128_78;
const MAX_VISIBLE_TILES: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
struct MapTile {
    z: u8,
    x: u32,
    y: u32,
    left_px: i32,
    top_px: i32,
}

impl MapTile {
    fn url(self) -> String {
        format!(
            "https://tile.openstreetmap.org/{}/{}/{}.png",
            self.z, self.x, self.y
        )
    }
}

fn world_size_dp(zoom: u8) -> f64 {
    TILE_SIZE_DP * f64::from(1u32 << u32::from(zoom.min(MAX_MAP_ZOOM)))
}

fn lon_to_world_x(lon: f64, zoom: u8) -> f64 {
    let clamped = lon.clamp(-180.0, 180.0);
    ((clamped + 180.0) / 360.0) * world_size_dp(zoom)
}

fn lat_to_world_y(lat: f64, zoom: u8) -> f64 {
    let clamped = lat.clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT);
    let rad = clamped.to_radians();
    let merc = (rad.tan() + 1.0 / rad.cos()).ln();
    (1.0 - merc / PI) * 0.5 * world_size_dp(zoom)
}

fn world_x_to_lon(wx: f64, zoom: u8) -> f64 {
    let world = world_size_dp(zoom);
    let wrapped = wx.rem_euclid(world);
    let lon = (wrapped / world) * 360.0 - 180.0;
    lon.clamp(-179.99999, 179.99999)
}

fn world_y_to_lat(wy: f64, zoom: u8) -> f64 {
    let world = world_size_dp(zoom);
    let clamped = wy.clamp(0.0, world);
    let n = PI * (1.0 - 2.0 * clamped / world);
    n.sinh()
        .atan()
        .to_degrees()
        .clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT)
}

fn point_to_coords(pos: Point, size: Size, center: (f64, f64), zoom: u8) -> Option<(f64, f64)> {
    if size.width <= 1.0 || size.height <= 1.0 {
        return None;
    }
    let center_wx = lon_to_world_x(center.1, zoom);
    let center_wy = lat_to_world_y(center.0, zoom);
    let dx = f64::from(pos.x.clamp(0.0, size.width) - size.width * 0.5);
    let dy = f64::from(pos.y.clamp(0.0, size.height) - size.height * 0.5);
    Some((
        world_y_to_lat(center_wy + dy, zoom),
        world_x_to_lon(center_wx + dx, zoom),
    ))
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
    let world = world_size_dp(zoom);
    let center_wx = lon_to_world_x(center.1, zoom);
    let center_wy = lat_to_world_y(center.0, zoom);
    let mut dx = lon_to_world_x(coords.1, zoom) - center_wx;
    if dx > world * 0.5 {
        dx -= world;
    } else if dx < -world * 0.5 {
        dx += world;
    }
    let dy = lat_to_world_y(coords.0, zoom) - center_wy;
    let px = f64::from(size.width) * 0.5 + dx;
    let py = f64::from(size.height) * 0.5 + dy;
    if !(0.0..=f64::from(size.width)).contains(&px) || !(0.0..=f64::from(size.height)).contains(&py)
    {
        return None;
    }
    Some(Point::new(px as f32, py as f32))
}

fn visible_map_tiles(size: Size, center: (f64, f64), zoom: u8) -> Vec<MapTile> {
    if size.width <= 1.0 || size.height <= 1.0 {
        return Vec::new();
    }
    let num_tiles = 1i64 << u32::from(zoom.min(MAX_MAP_ZOOM));
    let center_wx = lon_to_world_x(center.1, zoom);
    let center_wy = lat_to_world_y(center.0, zoom);
    let left_wx = center_wx - f64::from(size.width) * 0.5;
    let top_wy = center_wy - f64::from(size.height) * 0.5;
    let right_wx = center_wx + f64::from(size.width) * 0.5;
    let bottom_wy = center_wy + f64::from(size.height) * 0.5;

    let min_tx = (left_wx / TILE_SIZE_DP).floor() as i64;
    let max_tx = (right_wx / TILE_SIZE_DP).floor() as i64;
    let min_ty = ((top_wy / TILE_SIZE_DP).floor() as i64).clamp(0, num_tiles - 1);
    let max_ty = ((bottom_wy / TILE_SIZE_DP).floor() as i64).clamp(0, num_tiles - 1);

    let mut tiles = Vec::new();
    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            if tiles.len() >= MAX_VISIBLE_TILES {
                return tiles;
            }
            let wrapped_x = tx.rem_euclid(num_tiles) as u32;
            let left_px = ((tx as f64) * TILE_SIZE_DP - left_wx).round() as i32;
            let top_px = ((ty as f64) * TILE_SIZE_DP - top_wy).round() as i32;
            tiles.push(MapTile {
                z: zoom,
                x: wrapped_x,
                y: ty as u32,
                left_px,
                top_px,
            });
        }
    }
    tiles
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
    let last_pin = rememberMutableStateOf(|| pin);
    let canvas_size = rememberMutableStateOf(|| Size::ZERO);

    let current_zoom = zoom.get();
    let measured = canvas_size.get();
    // Follow external coordinate jumps (e.g. "Use My Location" or manual lat/lon edits)
    // without disturbing the map while dragging a pin already inside the viewport.
    if pin != last_pin.get_non_reactive() {
        last_pin.set(pin);
        if let Some(target) = pin
            && coords_to_point_in_bounds(target, measured, center.get_non_reactive(), current_zoom)
                .is_none()
        {
            center.set(target);
        }
    }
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
    let tiles = visible_map_tiles(measured, current_center, current_zoom);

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
                // Fallback terrain patches and graticule visible while raster tiles load or offline.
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
            let mut any_tile_ready = false;
            for tile in &tiles {
                let tile = *tile;
                let ready = key((tile.z, tile.x, tile.y), move || MapTileSlot(tile));
                if ready {
                    any_tile_ready = true;
                }
            }
            if any_tile_ready && palette.is_dark {
                Box(
                    Modifier::empty()
                        .fill_max_size()
                        .background(Color::from_rgba_u8(8, 22, 42, 60)),
                    BoxSpec::new(),
                    || {},
                );
            }
            // Draw active movable pin (or crosshair) above loaded geographic tiles.
            Box(
                Modifier::empty().fill_max_size().draw_behind(move |scope| {
                    let sz = scope.size();
                    if sz.width <= 1.0 || sz.height <= 1.0 {
                        return;
                    }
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
                        let cross = Brush::solid(grid_color);
                        let mid = Point::new(sz.width * 0.5, sz.height * 0.5);
                        scope.draw_rect_at(
                            Rect::from_origin_size(
                                Point::new(mid.x - 9.0, mid.y - 0.75),
                                Size::new(18.0, 1.5),
                            ),
                            cross.clone(),
                        );
                        scope.draw_rect_at(
                            Rect::from_origin_size(
                                Point::new(mid.x - 0.75, mid.y - 9.0),
                                Size::new(1.5, 18.0),
                            ),
                            cross,
                        );
                    }
                }),
                BoxSpec::new(),
                || {},
            );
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
            if any_tile_ready {
                Box(
                    crate::glass::pill(
                        Modifier::empty()
                            .align(Alignment::BOTTOM_END)
                            .padding(8.0)
                            .padding_symmetric(7.0, 3.0)
                            .test_tag("location-map-attribution"),
                        palette.surface,
                    ),
                    BoxSpec::new(),
                    move || {
                        TextWithOptions(
                            "© OSM".to_owned(),
                            Modifier::empty(),
                            text_style(9.5, FontWeight::MEDIUM, palette.text_muted),
                            single_line_options(),
                        );
                    },
                );
            }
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
fn MapTileSlot(tile: MapTile) -> bool {
    let tile_state = rememberAsyncImage(ImageRequest::new(tile.url()).max_size(256, 256)).value();
    if let ImageLoadState::Ready(bitmap) = tile_state {
        Image(
            BitmapPainter(bitmap),
            None,
            Modifier::empty()
                .align(Alignment::TOP_START)
                .offset(tile.left_px as f32, tile.top_px as f32)
                .size_points(TILE_SIZE_DP as f32, TILE_SIZE_DP as f32)
                .test_tag(format!(
                    "location-map-tile-{}-{}-{}",
                    tile.z, tile.x, tile.y
                )),
            Alignment::CENTER,
            ContentScale::FillBounds,
            1.0,
            None,
        );
        true
    } else {
        false
    }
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
