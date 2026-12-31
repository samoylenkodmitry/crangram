// Tabs with a line of light under the chosen one.

use std::sync::Arc;

use cranpose::{liquid::LiquidMotion, prelude::*, text::FontWeight};
use cranpose_animation::{animateColorAsState, animateFloatAsState};

use crate::{
    motion::{colour_shift, rememberTouch},
    tab_lens::TabRow,
    theme::{CrangramPalette, text_style},
    tide::local_tide,
    widgets::{CenterActiveTab, single_line_options},
};

const LINE: f32 = 3.6;
const WAVE: f32 = 1.1;
const LINE_ROOM: f32 = LINE + 2.0 * WAVE;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UnderlineTab {
    pub(crate) label: String,
    /// A number after the label.
    pub(crate) count: Option<usize>,
    pub(crate) tag: String,
}

/// The measures of a row of tabs in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UnderlineTabsSpec {
    pub(crate) text: f32,
    pub(crate) height: f32,
    /// The room on both sides of a label, over the line.
    pub(crate) inset: f32,
    pub(crate) gap: f32,
    /// The room under the line.
    pub(crate) under: f32,
    /// The room before the first tab and after the last one.
    pub(crate) start: f32,
}

#[composable]
pub(crate) fn UnderlineTabs(
    tabs: Arc<[UnderlineTab]>,
    selected: Option<usize>,
    spec: UnderlineTabsSpec,
    palette: CrangramPalette,
    modifier: Modifier,
    on_select: impl Fn(usize) + Clone + 'static,
) {
    let list = rememberLazyListState();
    CenterActiveTab(list, selected.unwrap_or(0), spec.start);
    Box(
        modifier.height(spec.height).clip_to_bounds(),
        BoxSpec::new(),
        move || {
            let tabs = Arc::clone(&tabs);
            let on_select = on_select.clone();
            LazyRow(
                Modifier::empty().fill_max_size(),
                list,
                LazyRowSpec::new()
                    .content_padding(PaddingValues::symmetric(spec.start, 0.0))
                    .horizontal_arrangement(LinearArrangement::SpacedBy(spec.gap)),
                move |scope| {
                    let tabs = Arc::clone(&tabs);
                    let on_select = on_select.clone();
                    scope.items(LazyItems::new(tabs.len()), move |at| {
                        let on_select = on_select.clone();
                        TabLabel(
                            tabs[at].clone(),
                            selected == Some(at),
                            spec,
                            palette,
                            move || on_select(at),
                        );
                    });
                },
            );
            if let Some(selected) = selected {
                Underline(list, selected, spec, palette);
            }
        },
    );
}

#[composable]
fn TabLabel(
    tab: UnderlineTab,
    is_chosen: bool,
    spec: UnderlineTabsSpec,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let ink = animateColorAsState(
        if is_chosen {
            palette.accent_text
        } else {
            palette.text_primary
        },
        colour_shift(),
        "tab ink",
    )
    .get();
    let place = Modifier::empty()
        .height(spec.height)
        .test_tag(tab.tag.clone())
        .semantics(move |config| {
            config.role = Some(SemanticsWidgetRole::Tab);
            config.selected = Some(is_chosen);
        });
    Row(
        touch
            .clickable(
                touch.wash(place, spec.height * 0.5, ink.with_alpha(0.12)),
                move |_: Point| on_click(),
            )
            .padding_each(spec.inset, 0.0, spec.inset, LINE_ROOM + spec.under * 0.5),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            for part in [
                Some(tab.label.clone()),
                tab.count.map(|count| count.to_string()),
            ]
            .into_iter()
            .flatten()
            {
                TextWithOptions(
                    part,
                    touch.lift(Modifier::empty(), 0.07),
                    text_style(spec.text, FontWeight::SEMI_BOLD, ink),
                    single_line_options(),
                );
            }
        },
    );
}

// Runs to the chosen tab like a drop: the front end leads and the back end follows. It rides on the
// waves of the glass.
#[composable]
fn Underline(
    tabs: LazyListState,
    selected: usize,
    spec: UnderlineTabsSpec,
    palette: CrangramPalette,
) {
    let row = TabRow {
        tabs,
        start: spec.start,
        height: LINE_ROOM,
    };
    let front = animateFloatAsState(selected as f32, LiquidMotion::blob_leading(), "line front");
    let back = animateFloatAsState(selected as f32, LiquidMotion::blob_trailing(), "line back");
    let place = Modifier::empty().layout(move |_, line, _| {
        let (front, back) = (front.get(), back.get());
        let Some((left, right)) = row.between(front.min(back), front.max(back)) else {
            line.measure(Constraints::tight(0.0, 0.0));
            return LayoutModifierMeasureResult::new(Size::ZERO, 0.0, 0.0);
        };
        let size = Size::new((right - left).max(0.0), LINE_ROOM);
        line.measure(Constraints::tight(size.width, size.height));
        LayoutModifierMeasureResult::new(size, left, spec.height - spec.under - LINE_ROOM)
    });
    let tide = local_tide();
    let ink = palette.accent_text;
    Box(
        place.test_tag("tab-underline").draw_behind(move |scope| {
            let phase = tide.as_ref().map_or(0.0, |tide| tide.frame().wave_phase());
            draw_wave(scope, ink, phase);
        }),
        BoxSpec::new(),
        || {},
    );
}

fn draw_wave(scope: &mut dyn DrawScope, ink: Color, phase: f32) {
    const STEPS: usize = 14;
    let size = scope.size();
    let length = size.width - LINE;
    if length <= 0.0 {
        return;
    }
    let mut path = Path::new();
    for step in 0..=STEPS {
        let part = step as f32 / STEPS as f32;
        let rise = (part * std::f32::consts::TAU + phase).sin() * WAVE;
        let point = Point::new(LINE * 0.5 + part * length, size.height * 0.5 + rise);
        if step == 0 {
            path.move_to(point);
        } else {
            path.line_to(point);
        }
    }
    let stroke = Stroke::new(LINE)
        .with_cap(StrokeCap::Round)
        .with_join(StrokeJoin::Round);
    scope.draw_path(&path, Brush::solid(ink), DrawStyle::Stroke(stroke));
}
