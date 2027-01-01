// The accent lens under the selected tab of a row.

use cranpose::{
    liquid::{
        LiquidMotion, LiquidSegmentedControl, LiquidSegmentedStyle, ProvideLiquidSegmentedStyle,
    },
    prelude::{
        AnimatedVisibility, Box, BoxSpec, Constraints, LayoutModifierMeasureResult, LazyListState,
        Modifier, PagerState, Size, composable, fade_in, fade_out, key, scale_in, scale_out,
    },
    text::FontWeight,
};
use cranpose_animation::animate_float_as_state_with_initial;

use crate::theme::{CrangramPalette, text_style};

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

    /// How much of the tab at `index` shows, from zero to one. A tab fades out as it goes under the
    /// button at either end of the row, which takes the room of `start`.
    pub(crate) fn clear_of_buttons(&self, index: usize) -> f32 {
        const FADES_OVER: f32 = 26.0;
        let Some(edges) = self.edges(index) else {
            return 1.0;
        };
        let width = self
            .tabs
            .with_layout_info(|info| info.viewport_size)
            .unwrap_or(f32::INFINITY);
        let under = (self.start - edges.left).max(edges.right - (width - self.start));
        1.0 - (under / FADES_OVER).clamp(0.0, 1.0)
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

const SEGMENT_HEIGHT: f32 = 40.0;

/// The label of one choice, and the tag that marks its cell.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Segment {
    label: String,
    tag: Option<String>,
}

impl Segment {
    pub(crate) fn tagged(label: impl Into<String>, tag: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            tag: Some(tag.into()),
        }
    }
}

impl From<&str> for Segment {
    fn from(label: &str) -> Self {
        Self {
            label: label.to_owned(),
            tag: None,
        }
    }
}

/// A row of equal segments with one choice. Its lens follows a finger and turns to clear glass
/// under it.
#[composable]
pub(crate) fn SegmentedChoice(
    segments: Vec<Segment>,
    selected: Option<usize>,
    palette: CrangramPalette,
    on_select: impl Fn(usize) + Clone + 'static,
) {
    let has_many = segments.len() > 4;
    let style = LiquidSegmentedStyle {
        track: palette.text_primary.with_alpha(0.08),
        // A choice that is none of the segments leaves the lens without a colour.
        indicator: palette
            .accent
            .with_alpha(if selected.is_some() { 1.0 } else { 0.0 }),
        label: palette.text_primary,
        selected_label: if selected.is_some() {
            palette.text_on_accent
        } else {
            palette.text_primary
        },
        text: text_style(
            if has_many { 12.0 } else { 13.5 },
            FontWeight::SEMI_BOLD,
            palette.text_primary,
        ),
        height: SEGMENT_HEIGHT,
    };
    ProvideLiquidSegmentedStyle(style, move || {
        LiquidSegmentedControl(
            Modifier::empty().fill_max_width(),
            selected.unwrap_or(0),
            on_select,
            |scope| {
                for Segment { label, tag } in segments {
                    let cell = match tag {
                        Some(tag) => Modifier::empty().test_tag(tag),
                        None => Modifier::empty(),
                    };
                    scope.segment_with(cell, label);
                }
            },
        );
    });
}
