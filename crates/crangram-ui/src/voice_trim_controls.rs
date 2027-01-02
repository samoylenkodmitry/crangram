use std::time::Duration;

use crangram_client::{MIN_VOICE_TRIM_SPAN, clamp_voice_trim_range};
use cranpose::{
    prelude::{
        Brush, Canvas, Column, ColumnSpec, CornerRadii, LinearArrangement, Modifier, Point, Rect,
        Row, RowSpec, Size, SliderSpec, Text, VerticalAlignment, composable,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    voice_slider::VoiceSlider,
    widgets::{PillButton, PillButtonEnabled},
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum TrimEdge {
    Start,
    End,
}

#[composable]
fn TrimRow(
    edge: TrimEdge,
    start: f32,
    end: f32,
    duration: Duration,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let tick = Duration::from_millis(100);
    let spec = NoteTrimSpec {
        start,
        end,
        min_span: MIN_VOICE_TRIM_SPAN,
        step: tick.as_secs_f32() / duration.max(tick).as_secs_f32(),
        step_label: "by 0.1 seconds",
        kind: "voice note",
        tags: ("voice-trim-start", "voice-trim-end"),
    };
    NoteTrimRow(
        edge,
        spec,
        palette,
        move |position| duration.mul_f32(position),
        move |next| match edge {
            TrimEdge::Start => vm.get().on_set_voice_recording_trim(next, end),
            TrimEdge::End => vm.get().on_set_voice_recording_trim(start, next),
        },
    );
}

#[derive(Clone, Copy)]
pub(crate) struct NoteTrimSpec {
    pub(crate) start: f32,
    pub(crate) end: f32,
    pub(crate) min_span: f32,
    pub(crate) step: f32,
    pub(crate) step_label: &'static str,
    pub(crate) kind: &'static str,
    pub(crate) tags: (&'static str, &'static str),
}

#[composable]
pub(crate) fn NoteTrimRow(
    edge: TrimEdge,
    spec: NoteTrimSpec,
    palette: CrangramPalette,
    time: impl Fn(f32) -> Duration + Copy + 'static,
    commit: impl Fn(f32) + Copy + 'static,
) {
    let NoteTrimSpec {
        start,
        end,
        min_span,
        step,
        step_label,
        kind,
        tags,
    } = spec;
    let (name, tag, value, min, max) = match edge {
        TrimEdge::Start => ("Start", tags.0, start, 0.0, (end - min_span).max(0.0)),
        TrimEdge::End => ("End", tags.1, end, (start + min_span).min(1.0), 1.0),
    };
    let adjust = move |next: f32| commit(next.clamp(min, max));
    const THUMB: f32 = 14.0;
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            PillButtonEnabled(
                "−".to_owned(),
                palette.surface_elevated,
                palette.accent_text,
                value > min,
                Modifier::empty()
                    .test_tag(format!("{tag}-minus"))
                    .content_description(format!("Move {name} earlier {step_label}")),
                move || adjust(value - step),
            );
            VoiceSlider(
                Modifier::empty()
                    .weight(1.0)
                    .height(44.0)
                    .test_tag(tag)
                    .content_description(format!("{name} of {kind}")),
                value,
                (min, max),
                SliderSpec::new().thumb_extent(THUMB).rotary_step(step),
                adjust,
                move |position| {
                    Text(
                        format!("{name} {:.1}s", time(position).as_secs_f32()),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
                    );
                    Canvas(Modifier::empty().fill_max_size(), move |scope| {
                        let size = scope.size();
                        let diameter = THUMB.min(size.width);
                        let y = size.height * 0.72;
                        let width = size.width - diameter;
                        let x = |fraction| diameter * 0.5 + fraction * width;
                        let (left, right) = match edge {
                            TrimEdge::Start => (position, end),
                            TrimEdge::End => (start, position),
                        };
                        for (a, b, color) in [
                            (0.0, 1.0, palette.surface_elevated),
                            (left, right, palette.accent),
                        ] {
                            scope.draw_round_rect_at(
                                Rect::from_origin_size(
                                    Point::new(x(a), y - 2.0),
                                    Size::new((b - a) * width, 4.0),
                                ),
                                Brush::solid(color),
                                CornerRadii::uniform(2.0),
                            );
                        }
                        scope.draw_round_rect_at(
                            Rect::from_origin_size(
                                Point::new(position * width, y - diameter * 0.5),
                                Size::new(diameter, diameter),
                            ),
                            Brush::solid(palette.accent_text),
                            CornerRadii::uniform(diameter * 0.5),
                        );
                    });
                },
            );
            PillButtonEnabled(
                "+".to_owned(),
                palette.surface_elevated,
                palette.accent_text,
                value < max,
                Modifier::empty()
                    .test_tag(format!("{tag}-plus"))
                    .content_description(format!("Move {name} later {step_label}")),
                move || adjust(value + step),
            );
        },
    );
}

#[composable]
pub(crate) fn VoiceTrimControls(
    trim_start: f32,
    trim_end: f32,
    has_cuts: bool,
    duration: Duration,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let (start, end) = clamp_voice_trim_range(trim_start, trim_end);
    let is_trimmed = start > 0.0 || end < 1.0;
    let summary = if is_trimmed {
        format!(
            "Trimmed {:.1}s of {:.1}s",
            duration.as_secs_f32() * (end - start),
            duration.as_secs_f32()
        )
    } else {
        format!("Trim voice note · {:.1}s", duration.as_secs_f32())
    };

    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 16.0, palette)
            .padding_symmetric(8.0, 6.0)
            .test_tag("voice-trim-controls"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let summary = summary.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        summary.clone(),
                        Modifier::empty().weight(1.0).test_tag("voice-trim-summary"),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                    );
                    if is_trimmed || has_cuts {
                        PillButton(
                            if has_cuts { "Reset all" } else { "Reset" }.to_owned(),
                            palette.surface_elevated,
                            palette.text_secondary,
                            Modifier::empty().test_tag("voice-trim-reset"),
                            move || {
                                if has_cuts {
                                    vm.get().on_reset_voice_recording_trim();
                                } else {
                                    vm.get().on_set_voice_recording_trim(0.0, 1.0);
                                }
                            },
                        );
                    }
                },
            );
            TrimRow(TrimEdge::Start, start, end, duration, palette, vm);
            TrimRow(TrimEdge::End, start, end, duration, palette, vm);
        },
    );
}
