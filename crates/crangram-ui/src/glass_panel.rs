// The panel that tunes the glass. It floats over the app, so every slider shows its effect at once.

use cranpose::{
    clipboard_session::clipboard_write_text,
    liquid::{LiquidMotion, LiquidSlider},
    prelude::{
        Alignment, BackHandler, Box, BoxSpec, Brush, Column, ColumnSpec, GraphicsLayer,
        LinearArrangement, Modifier, Point, RoundedCornerShape, Row, RowSpec, ScrollState, Size,
        Text, VerticalAlignment, composable, key, remember, rememberMutableStateOf, window_insets,
    },
    text::FontWeight,
    widgets::{AnimatedVisibility, fade_in, fade_out, slide_in_vertically, slide_out_vertically},
};
use cranpose_animation::animateFloatAsState;
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    data::{GlassKnob, GlassTarget, GlassTuning, KnobGroup},
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    live_glass::provide_shipped_glass,
    motion::{Unfolding, colour_shift, rememberLatest},
    presentation::{GlassPanel, GlassPanelState, GlassShown, GlassViewModel},
    tab_lens::SegmentedChoice,
    theme::{CrangramPalette, text_style},
    widgets::{CrangramVerticalScrollbar, PillButtonEnabled},
};

const RADIUS: f32 = 26.0;
const WIDTH: f32 = 400.0;
// The share of the window height that the panel may take. On a wide window it lies beside the
// chat list, so it may be taller.
const PHONE_SHARE: f32 = 0.52;
const WIDE_SHARE: f32 = 0.8;
const HEADER_AND_FOOTER: f32 = 172.0;

/// Shows the glass panel while it is open.
#[composable]
pub(crate) fn GlassPanelSlot(
    vm: Handle<GlassViewModel>,
    window: Size,
    palette: CrangramPalette,
    modifier: Modifier,
) {
    let state = vm.get().state().collectAsState().get();
    let bottom = window_insets().safe_area.bottom;
    let is_open = state.panel != GlassPanel::Closed;
    BackHandler(is_open, move || vm.get().on_show(GlassPanel::Closed));
    // The panel keeps its shape while it slides away.
    let panel = rememberLatest(is_open.then_some(state.panel)).unwrap_or(GlassPanel::Open);
    let share = if window.width > WIDTH * 1.5 {
        WIDE_SHARE
    } else {
        PHONE_SHARE
    };
    let room = (window.height * share - HEADER_AND_FOOTER).clamp(96.0, 520.0);
    // On a phone the panel covers the bar at the bottom from edge to edge.
    let width = if window.width > WIDTH * 1.5 {
        WIDTH + 8.0
    } else {
        window.width
    };
    Box(
        modifier
            .width(width)
            .padding_each(4.0, 0.0, 4.0, bottom + 4.0),
        BoxSpec::new(),
        move || {
            provide_shipped_glass(|| {
                AnimatedVisibility(
                    is_open,
                    (fade_in() + slide_in_vertically(1.0)).with_animation(LiquidMotion::snappy()),
                    (fade_out() + slide_out_vertically(1.0)).with_animation(colour_shift()),
                    move || PanelBody(vm, GlassPanelState { panel, ..state }, room, palette),
                );
            });
        },
    );
}

// The panel is not made of glass and its buttons keep the shipped one, so it stays readable
// whatever the sliders do.
#[composable]
fn PanelBody(
    vm: Handle<GlassViewModel>,
    state: GlassPanelState,
    room: f32,
    palette: CrangramPalette,
) {
    let shape = RoundedCornerShape::uniform(RADIUS);
    Column(
        Modifier::empty()
            .fill_max_width()
            .rounded_corner_shape(shape)
            .background(palette.sidebar_bg.with_alpha(1.0))
            .border(1.0, Brush::solid(palette.divider), shape)
            // A touch on the panel stops here and does not reach the chat below.
            .clickable_with_indication(cranpose::prelude::Indication::NONE, |_: Point| {})
            .padding_symmetric(14.0, 10.0)
            .test_tag("glass-panel"),
        ColumnSpec::new(),
        move || {
            PanelHeader(vm, state.panel, palette);
            Unfolding(state.panel == GlassPanel::Open, move || {
                Column(
                    Modifier::empty().fill_max_width(),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        SegmentedChoice(
                            GlassTarget::ALL.map(GlassTarget::label).to_vec(),
                            GlassTarget::ALL
                                .iter()
                                .position(|target| *target == state.target),
                            palette,
                            move |at| vm.get().on_target(GlassTarget::ALL[at]),
                        );
                        KnobList(vm, state.choice.tuning(), state.target, room, palette);
                        PanelActions(vm, state, palette);
                    },
                );
            });
        },
    );
}

#[composable]
fn PanelHeader(vm: Handle<GlassViewModel>, panel: GlassPanel, palette: CrangramPalette) {
    let open = panel == GlassPanel::Open;
    let turn = animateFloatAsState(
        if open { 0.0 } else { 180.0 },
        LiquidMotion::snappy(),
        "glass panel fold",
    );
    let spec = IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0);
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                "Glass",
                Modifier::empty().weight(1.0),
                text_style(16.0, FontWeight::BOLD, palette.text_primary),
            );
            VectorIconButtonWithModifier(
                IconKind::ArrowDown,
                spec,
                Modifier::empty()
                    .graphics_layer(move || GraphicsLayer {
                        rotation_z: turn.get(),
                        ..Default::default()
                    })
                    .test_tag("glass-panel-fold"),
                move || {
                    vm.get().on_show(if open {
                        GlassPanel::Folded
                    } else {
                        GlassPanel::Open
                    });
                },
            );
            VectorIconButtonWithModifier(
                IconKind::Close,
                spec,
                Modifier::empty().test_tag("glass-panel-close"),
                move || vm.get().on_show(GlassPanel::Closed),
            );
        },
    );
}

#[composable]
fn KnobList(
    vm: Handle<GlassViewModel>,
    tuning: GlassTuning,
    target: GlassTarget,
    height: f32,
    palette: CrangramPalette,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|scroll| *scroll);
    Box(
        Modifier::empty()
            .fill_max_width()
            .height(height)
            .clip_to_bounds(),
        BoxSpec::new(),
        move || {
            Column(
                Modifier::empty()
                    .fill_max_width()
                    .vertical_scroll(scroll, false)
                    .padding_each(2.0, 0.0, 14.0, 0.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                move || {
                    for group in KnobGroup::ALL {
                        Text(
                            group.label(),
                            Modifier::empty().padding_each(0.0, 6.0, 0.0, 0.0),
                            text_style(12.0, FontWeight::BOLD, palette.accent_text),
                        );
                        for knob in GlassKnob::ALL {
                            if knob.spec().group == group {
                                key(knob as usize, move || {
                                    KnobSlider(
                                        vm,
                                        knob,
                                        KnobReading::of(&tuning, target, knob),
                                        palette,
                                    );
                                });
                            }
                        }
                    }
                },
            );
            CrangramVerticalScrollbar(
                scroll,
                palette,
                Modifier::empty().align(Alignment::CENTER_END),
            );
        },
    );
}

/// What one slider shows.
#[derive(Clone, Copy, PartialEq)]
struct KnobReading {
    value: f32,
    is_shipped: bool,
    is_uniform: bool,
}

impl KnobReading {
    fn of(tuning: &GlassTuning, target: GlassTarget, knob: GlassKnob) -> Self {
        Self {
            value: tuning.value(target, knob),
            is_shipped: tuning.is_shipped(target, knob),
            is_uniform: tuning.is_uniform(target, knob),
        }
    }

    fn text(self) -> String {
        if self.is_uniform {
            format!("{:.2}", self.value)
        } else {
            "varies".to_string()
        }
    }
}

#[composable]
fn KnobSlider(
    vm: Handle<GlassViewModel>,
    knob: GlassKnob,
    reading: KnobReading,
    palette: CrangramPalette,
) {
    let spec = knob.spec();
    let range = spec.max - spec.min;
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new(),
        move || {
            Row(
                Modifier::empty().fill_max_width().height(22.0),
                RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        spec.label,
                        Modifier::empty().weight(1.0),
                        text_style(13.0, FontWeight::MEDIUM, palette.text_primary),
                    );
                    KnobValue(vm, knob, reading, palette);
                },
            );
            LiquidSlider(
                Modifier::empty()
                    .fill_max_width()
                    .test_tag(format!("glass-{}", spec.key)),
                (reading.value - spec.min) / range,
                move |at| vm.get().on_change(knob, spec.min + at * range),
            );
        },
    );
}

// The number of a slider. A changed number is a button that brings the shipped one back.
#[composable]
fn KnobValue(
    vm: Handle<GlassViewModel>,
    knob: GlassKnob,
    reading: KnobReading,
    palette: CrangramPalette,
) {
    let ink = if reading.is_shipped {
        palette.text_secondary
    } else {
        palette.accent_text
    };
    let mut modifier = Modifier::empty().fill_max_height();
    if !reading.is_shipped {
        modifier = modifier
            .test_tag(format!("glass-restore-{}", knob.spec().key))
            .content_description(format!("Restore {}", knob.spec().label))
            .clickable(move |_: Point| vm.get().on_restore(knob));
    }
    Row(
        modifier.padding_symmetric(6.0, 0.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if !reading.is_shipped {
                VectorIcon(IconKind::Refresh, ink, 12.0);
            }
            Text(
                reading.text(),
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, ink),
            );
        },
    );
}

#[composable]
fn PanelActions(vm: Handle<GlassViewModel>, state: GlassPanelState, palette: CrangramPalette) {
    let copied = rememberMutableStateOf(|| None::<GlassTuning>);
    let tuning = state.choice.tuning();
    let is_changed = tuning.is_changed(GlassTarget::All);
    let (compare, other) = match state.shown {
        GlassShown::Tuned => ("Show original", GlassShown::Shipped),
        GlassShown::Shipped => ("Show mine", GlassShown::Tuned),
    };
    let copy = if copied.get() == Some(tuning) {
        "Copied"
    } else {
        "Copy values"
    };
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            PillButtonEnabled(
                compare.to_string(),
                palette.surface,
                palette.accent_text,
                is_changed,
                Modifier::empty().weight(1.2).test_tag("glass-compare"),
                move || vm.get().on_compare(other),
            );
            PillButtonEnabled(
                copy.to_string(),
                palette.surface,
                palette.accent_text,
                is_changed,
                Modifier::empty().weight(1.1).test_tag("glass-copy"),
                move || {
                    clipboard_write_text(&tuning.to_text());
                    copied.set(Some(tuning));
                },
            );
            PillButtonEnabled(
                "Reset".to_string(),
                palette.surface,
                palette.accent_text,
                tuning.is_changed(state.target),
                Modifier::empty().weight(0.8).test_tag("glass-reset"),
                move || vm.get().on_restore_all(),
            );
        },
    );
}
