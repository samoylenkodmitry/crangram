// The accent lens under the selected tab of a row.

use std::{cell::Cell, rc::Rc};

use cranpose::{
    liquid::LiquidMotion,
    prelude::{
        Box, BoxSpec, Constraints, LayoutModifierMeasureResult, LazyListState, Modifier, Size,
        composable, key, remember,
    },
};
use cranpose_animation::{animate_float_as_state_with_initial, animateFloatAsState};

use crate::theme::CrangramPalette;

#[derive(Clone, Copy)]
struct Edges {
    left: f32,
    right: f32,
}

#[derive(Clone, Copy)]
struct Stop {
    index: usize,
    edges: Edges,
}

/// How the tabs of a row are laid out.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct TabRow {
    pub(crate) tabs: LazyListState,
    /// The room before the first tab.
    pub(crate) start: f32,
    pub(crate) height: f32,
}

/// Lies under the tab `selected`. When the selection moves, the front edge of the lens runs ahead
/// and the back edge follows it, so the lens stretches as a drop does.
///
/// Call it after the row: the lens then reads where this frame placed the tabs.
#[composable]
pub(crate) fn TabLens(row: TabRow, selected: usize, palette: CrangramPalette) {
    let last = remember(|| Rc::new(Cell::new(None::<Stop>))).with(Rc::clone);
    key(selected, move || {
        let from = remember(|| last.get()).with(|from| *from);
        let moves_right = from.is_some_and(|from| from.index < selected);
        let (left_spring, right_spring) = if moves_right {
            (LiquidMotion::blob_trailing(), LiquidMotion::blob_leading())
        } else {
            (LiquidMotion::blob_leading(), LiquidMotion::blob_trailing())
        };
        let left = animate_float_as_state_with_initial(0.0, 1.0, left_spring, "lens left");
        let right = animate_float_as_state_with_initial(0.0, 1.0, right_spring, "lens right");
        let place = Modifier::empty().z_index(-1.0).layout(move |_, lens, _| {
            let target = row
                .tabs
                .with_layout_info(|info| {
                    info.visible_items_info
                        .iter()
                        .find(|tab| tab.index == selected)
                        .map(|tab| Edges {
                            left: row.start + tab.offset,
                            right: row.start + tab.offset + tab.size,
                        })
                })
                .flatten();
            let Some(target) = target else {
                lens.measure(Constraints::tight(0.0, 0.0));
                return LayoutModifierMeasureResult::new(Size::ZERO, 0.0, 0.0);
            };
            let edges = from.map_or(target, |from| Edges {
                left: from.edges.left + (target.left - from.edges.left) * left.get(),
                right: from.edges.right + (target.right - from.edges.right) * right.get(),
            });
            last.set(Some(Stop {
                index: selected,
                edges,
            }));
            let width = (edges.right - edges.left).max(0.0);
            lens.measure(Constraints::tight(width, row.height));
            LayoutModifierMeasureResult::new(Size::new(width, row.height), edges.left, 0.0)
        });
        Box(
            crate::glass::accent_capsule(place, palette),
            BoxSpec::new(),
            || {},
        );
    });
}

/// Lies under one of `count` equal segments and slides to the next choice.
#[composable]
pub(crate) fn SegmentLens(count: usize, selected: usize, palette: CrangramPalette) {
    let at = animateFloatAsState(selected as f32, LiquidMotion::snappy(), "segment lens");
    let place = Modifier::empty()
        .z_index(-1.0)
        .layout(move |_, lens, constraints| {
            let width = constraints.max_width / count as f32;
            let size = Size::new(width, constraints.max_height);
            lens.measure(Constraints::tight(size.width, size.height));
            LayoutModifierMeasureResult::new(size, width * at.get(), 0.0)
        });
    Box(
        crate::glass::accent_capsule(place, palette),
        BoxSpec::new(),
        || {},
    );
}
