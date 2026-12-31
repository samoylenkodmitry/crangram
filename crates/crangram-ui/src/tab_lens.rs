// The accent lens under the selected tab of a row.

use cranpose::{
    liquid::LiquidMotion,
    prelude::{
        Alignment, AnimatedVisibility, Box, BoxSpec, Color, Constraints,
        LayoutModifierMeasureResult, LazyListState, Modifier, PagerState, Point, Row, RowSpec,
        Size, Text, composable, fade_in, fade_out, key, scale_in, scale_out,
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

/// How the tabs of a row are laid out.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct TabRow {
    pub(crate) tabs: LazyListState,
    /// The room before the first tab.
    pub(crate) start: f32,
    pub(crate) height: f32,
}

impl TabRow {
    fn edges(&self, index: usize) -> Option<Edges> {
        self.tabs
            .with_layout_info(|info| {
                info.visible_items_info
                    .iter()
                    .find(|tab| tab.index == index)
                    .map(|tab| Edges {
                        left: self.start + tab.offset,
                        right: self.start + tab.offset + tab.size,
                    })
            })
            .flatten()
    }

    // The edges of a lens that stands `at` tabs from the start of the row. Its left edge and its
    // right edge may stand in different places.
    pub(crate) fn between(&self, left: f32, right: f32) -> Option<(f32, f32)> {
        let at = |at: f32, edge: fn(Edges) -> f32| {
            let at = at.max(0.0);
            let near = self.edges(at.floor() as usize).map(edge);
            let far = self.edges(at.ceil() as usize).map(edge);
            match (near, far) {
                (Some(near), Some(far)) => Some(near + (far - near) * at.fract()),
                (near, far) => near.or(far),
            }
        };
        Some((
            at(left, |edges| edges.left)?,
            at(right, |edges| edges.right)?,
        ))
    }
}

/// A jump of the pager over several pages at once. The lens glides over the tabs between them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TabHop {
    turn: u32,
    tabs: f32,
}

impl TabHop {
    pub(crate) fn next(self, from: usize, to: usize) -> Self {
        Self {
            turn: self.turn.wrapping_add(1),
            tabs: to as f32 - from as f32,
        }
    }
}

/// Lies under the tab of the page that `pager` shows and follows the finger that turns the page.
/// The front edge of the lens runs ahead and the back edge follows it, so the lens stretches as a
/// drop does.
///
/// Call it after the row: the lens then reads where this frame placed the tabs. It rises when
/// `is_shown` and sinks after that.
#[composable]
pub(crate) fn TabLens(
    row: TabRow,
    pager: PagerState,
    hop: TabHop,
    is_shown: bool,
    palette: CrangramPalette,
) {
    key(hop.turn, move || {
        let (left_spring, right_spring) = if hop.tabs > 0.0 {
            (LiquidMotion::blob_trailing(), LiquidMotion::blob_leading())
        } else {
            (LiquidMotion::blob_leading(), LiquidMotion::blob_trailing())
        };
        let left = animate_float_as_state_with_initial(hop.tabs, 0.0, left_spring, "lens left");
        let right = animate_float_as_state_with_initial(hop.tabs, 0.0, right_spring, "lens right");
        let place = Modifier::empty().z_index(-1.0).layout(move |_, lens, _| {
            let page = pager.current_page() as f32 + pager.current_page_offset_fraction();
            let (whole, part) = (page.floor(), page - page.floor());
            let edges = row.between(
                whole + part * part - left.get(),
                whole + part * (2.0 - part) - right.get(),
            );
            let Some((left, right)) = edges else {
                lens.measure(Constraints::tight(0.0, 0.0));
                return LayoutModifierMeasureResult::new(Size::ZERO, 0.0, 0.0);
            };
            let width = (right - left).max(0.0);
            lens.measure(Constraints::tight(width, row.height));
            LayoutModifierMeasureResult::new(Size::new(width, row.height), left, 0.0)
        });
        Box(place, BoxSpec::new(), move || {
            Box(
                Modifier::empty().fill_max_size().test_tag("tab-lens"),
                BoxSpec::new(),
                move || {
                    AnimatedVisibility(
                        is_shown,
                        (fade_in() + scale_in(0.6)).with_animation(LiquidMotion::snappy()),
                        (fade_out() + scale_out(0.8)).with_animation(LiquidMotion::smooth()),
                        move || {
                            let lens = Modifier::empty().fill_max_size().test_tag("tab-bubble");
                            Box(
                                crate::glass::accent_capsule(lens, palette),
                                BoxSpec::new(),
                                || {},
                            );
                        },
                    );
                },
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
        crate::glass::track(
            Modifier::empty().fill_max_width().height(SEGMENT_HEIGHT),
            SEGMENT_HEIGHT * 0.5,
            palette,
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
