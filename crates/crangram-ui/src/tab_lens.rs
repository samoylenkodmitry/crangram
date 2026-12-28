// The accent lens under the selected tab of a row.

use std::{cell::Cell, rc::Rc};

use cranpose::{
    liquid::LiquidMotion,
    prelude::{
        Alignment, Box, BoxSpec, Color, Constraints, LayoutModifierMeasureResult, LazyListState,
        Modifier, Point, Row, RowSpec, Size, Text, composable, key, remember,
    },
    text::FontWeight,
};
use cranpose_animation::{
    animate_float_as_state_with_initial, animateColorAsState, animateFloatAsState,
};

use crate::{
    motion::{colour_shift, rememberTouch},
    theme::{CrangramPalette, text_style},
};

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
        Box(place, BoxSpec::new(), move || {
            let lens = Modifier::empty().fill_max_size().test_tag("tab-lens");
            Box(
                crate::glass::accent_capsule(lens, palette),
                BoxSpec::new(),
                || {},
            );
        });
    });
}

// Lies under one of `count` equal segments and slides to the next choice.
#[composable]
fn SegmentLens(count: usize, selected: usize, palette: CrangramPalette) {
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

const SEGMENT_HEIGHT: f32 = 42.0;

/// A row of equal segments with one choice. The lens lies under `selected`.
#[composable]
pub(crate) fn SegmentedChoice(
    labels: Vec<&'static str>,
    selected: Option<usize>,
    palette: CrangramPalette,
    on_select: impl Fn(usize) + Copy + 'static,
) {
    Box(
        crate::glass::pebble(
            Modifier::empty().fill_max_width().height(SEGMENT_HEIGHT),
            SEGMENT_HEIGHT * 0.5,
            palette.surface,
            palette.divider,
        ),
        BoxSpec::new(),
        move || {
            if let Some(selected) = selected {
                SegmentLens(labels.len(), selected, palette);
            }
            let labels = labels.clone();
            Row(
                Modifier::empty().fill_max_size(),
                RowSpec::new(),
                move || {
                    let size = if labels.len() > 4 { 12.0 } else { 13.0 };
                    for (at, label) in labels.iter().enumerate() {
                        let ink = if selected == Some(at) {
                            palette.text_on_accent
                        } else {
                            palette.text_primary
                        };
                        Segment(label, size, ink, move || on_select(at));
                    }
                },
            );
        },
    );
}

#[composable]
fn Segment(label: &'static str, size: f32, ink: Color, on_click: impl Fn() + 'static) {
    let touch = rememberTouch();
    let ink = animateColorAsState(ink, colour_shift(), "segment ink").get();
    Box(
        touch.clickable(
            touch
                .lift(Modifier::empty(), 0.08)
                .weight(1.0)
                .fill_max_height(),
            move |_: Point| on_click(),
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                label,
                Modifier::empty(),
                text_style(size, FontWeight::SEMI_BOLD, ink),
            );
        },
    );
}
