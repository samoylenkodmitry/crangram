//! Center the selected tab after a selection or size change. Leave manual scrolling alone.

use std::{cell::Cell, rc::Rc};

use cranpose::prelude::{AnimateScroll, LazyListState, composable, remember};
use cranpose_coroflow::{CollectFlow, snapshotFlow};

#[derive(Clone, Copy, PartialEq)]
struct MeasuredTab {
    width: f32,
    distance: f32,
}

fn tab_layout(tabs: LazyListState, index: usize, start: f32) -> Option<(f32, Option<MeasuredTab>)> {
    tabs.with_layout_info(|info| {
        let selected = info
            .visible_items_info
            .iter()
            .find(|tab| tab.index == index)
            .map(|tab| MeasuredTab {
                width: tab.size,
                distance: start + tab.offset + (tab.size - info.viewport_size) * 0.5,
            });
        (info.viewport_size, selected)
    })
}

#[composable]
pub(crate) fn CenterActiveTab(tabs: LazyListState, shown: usize, start: f32) {
    let is_placed = remember(|| Rc::new(Cell::new(false))).with(Rc::clone);
    let mut placed = None;
    CollectFlow(
        shown,
        snapshotFlow(move || tab_layout(tabs, shown, start)),
        move |layout| {
            let Some((viewport, selected)) = layout else {
                return;
            };
            if viewport <= 0.0 {
                return;
            }
            let Some(MeasuredTab { width, distance }) = selected else {
                if placed.is_none_or(|(previous, _)| previous != viewport) {
                    tabs.scroll_to_item(shown.saturating_sub(1), 0.0);
                }
                return;
            };
            // The title or badge can grow without a change to the viewport.
            if placed == Some((viewport, width)) {
                return;
            }
            placed = Some((viewport, width));
            if is_placed.replace(true) {
                tabs.animate_scroll_by(distance);
            } else {
                tabs.dispatch_scroll_delta(-distance);
            }
        },
    );
}
