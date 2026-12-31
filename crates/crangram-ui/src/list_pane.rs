//! One pane of clear glass under the rows of a list.

use cranpose::prelude::*;

use crate::{glass, live_glass, theme::CrangramPalette};

/// The room between the edge of the screen and a row on the pane.
pub(crate) const PANE_INSET: f32 = 20.0;

const SIDE: f32 = 14.0;
const RADIUS: f32 = 38.0;
// The pane is this much taller than its rows at each end.
pub(crate) const PANE_OVER: f32 = 10.0;
// A header blurs what lies this far under it.
const HEADER_FADE: f32 = 14.0;
// How far past the screen a longer pane reaches, so its round corners stay out of sight.
const BEYOND: f32 = 48.0;

/// The room over the first row that shows the upper edge of the pane under a header.
pub(crate) fn pane_room() -> f32 {
    if live_glass::is_clear() {
        PANE_OVER + HEADER_FADE
    } else {
        0.0
    }
}

/// The room beside the rows of a list. Rows on a pane keep clear of its edge.
pub(crate) fn list_inset() -> f32 {
    if live_glass::is_clear() {
        PANE_INSET
    } else {
        0.0
    }
}

/// Under clear glass, a pane that holds the rows of `list` from `first` on and scrolls with them.
/// The other glass has a veil over the wallpaper there.
#[composable]
pub(crate) fn ListPane(list: LazyListState, first: usize, palette: CrangramPalette) {
    if !live_glass::is_clear() {
        return;
    }
    let height = derivedStateOf(move || {
        list.with_layout_info(|info| Span::of(info, first).height(info))
            .unwrap_or_default()
    });
    let pane = height.get();
    if pane <= 0.0 {
        return;
    }
    Box(
        Modifier::empty().fill_max_size().clip_to_bounds(),
        BoxSpec::new(),
        move || {
            let place = Modifier::empty()
                .absolute_offset_with(move || {
                    let top =
                        list.with_layout_info(|info| Span::of(info, first).top(info, height.get()));
                    Point::new(0.0, top.unwrap_or_default())
                })
                .fill_max_width()
                .padding_symmetric(SIDE, 0.0)
                .required_height(pane);
            Box(
                glass::card(place, RADIUS, palette).test_tag("list-pane"),
                BoxSpec::new(),
                || {},
            );
        },
    );
}

/// The ends of the pane, from the top of the list. An end off the screen is unknown.
struct Span {
    start: Option<f32>,
    end: Option<f32>,
    is_below: bool,
}

impl Span {
    fn of(info: &LazyListLayoutInfo, first: usize) -> Self {
        let rows = &info.visible_items_info;
        let start = rows.iter().find(|row| row.index == first);
        let end = rows
            .last()
            .filter(|row| row.index >= first && row.index + 1 == info.total_items_count);
        Self {
            start: start.map(|row| info.before_content_padding + row.offset - PANE_OVER),
            end: end.map(|row| info.before_content_padding + row.offset + row.size + PANE_OVER),
            is_below: rows.last().is_none_or(|row| row.index < first),
        }
    }

    // All the rows while they are on the screen, else more than the screen holds.
    fn height(&self, info: &LazyListLayoutInfo) -> f32 {
        match (self.start, self.end) {
            _ if info.total_items_count == 0 => 0.0,
            (Some(start), Some(end)) => end - start,
            _ => info.viewport_size + 2.0 * BEYOND,
        }
    }

    // The pane starts over its first row or ends under the last one. Between them it covers the
    // screen.
    fn top(&self, info: &LazyListLayoutInfo, height: f32) -> f32 {
        match (self.start, self.end) {
            (Some(start), _) => start.max(-BEYOND),
            (None, Some(end)) => (end - height).min(-BEYOND),
            (None, None) if self.is_below => info.viewport_size + BEYOND,
            (None, None) => -BEYOND,
        }
    }
}
