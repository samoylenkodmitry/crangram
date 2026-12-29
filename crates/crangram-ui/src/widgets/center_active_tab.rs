//! Center a tab once per selection. Manual scrolling then stays under the user's control.

use std::{cell::Cell, rc::Rc};

use cranpose::prelude::{AnimateScroll, LazyListState, composable, remember};
use cranpose_coroflow::{CollectFlow, snapshotFlow};

// How far the row scrolls to bring a tab to its middle. A tab beside the screen has no place yet.
fn distance_to_middle(tabs: LazyListState, index: usize, start: f32) -> Option<(f32, Option<f32>)> {
    tabs.with_layout_info(|info| {
        let distance = info
            .visible_items_info
            .iter()
            .find(|tab| tab.index == index)
            .map(|tab| start + tab.offset + (tab.size - info.viewport_size) * 0.5);
        (info.viewport_size, distance)
    })
}

#[composable]
pub(crate) fn CenterActiveTab(tabs: LazyListState, shown: usize, start: f32) {
    let is_placed = remember(|| Rc::new(Cell::new(false))).with(Rc::clone);
    let mut placed_width = None;
    CollectFlow(
        shown,
        snapshotFlow(move || distance_to_middle(tabs, shown, start)),
        move |layout| {
            let Some((width, distance)) = layout else {
                return;
            };
            if width <= 0.0 || placed_width == Some(width) {
                return;
            }
            let Some(distance) = distance else {
                tabs.scroll_to_item(shown.saturating_sub(1), 0.0);
                return;
            };
            placed_width = Some(width);
            if is_placed.replace(true) {
                tabs.animate_scroll_by(distance);
            } else {
                tabs.dispatch_scroll_delta(-distance);
            }
        },
    );
}
