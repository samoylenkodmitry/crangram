use std::time::Duration;

use crangram_client::{MIN_VOICE_TRIM_SPAN, clamp_voice_trim_range};
use cranpose::{
    prelude::{
        Brush, Canvas, Column, ColumnSpec, CornerRadii, LinearArrangement, Modifier, Point, Rect,
        Row, RowSpec, Size, Slider, SliderSpec, Text, VerticalAlignment, composable,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};

// Only a completed gesture should restart the decoder or rescan the recorded samples.
#[composable]
pub(crate) fn VoiceSlider(
    modifier: Modifier,
    value: f32,
    limits: (f32, f32),
    spec: SliderSpec,
    commit: impl Fn(f32) + 'static,
    draw: impl Fn(f32) + 'static,
) {
    let pending = rememberMutableStateOf(|| None::<f32>);
    let current = pending.get().unwrap_or(value).clamp(limits.0, limits.1);
    Slider(
        modifier,
        current,
        move |next| pending.set(Some(next)),
        move || {
            if let Some(next) = pending.get_non_reactive() {
                pending.set(None);
                commit(next.clamp(limits.0, limits.1));
            }
        },
        spec,
        move |scope| draw(scope.value()),
    );
}

#[derive(Clone, Copy)]
enum TrimEdge {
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
    let (name, tag, value, min, max) = match edge {
        TrimEdge::Start => (
            "Start",
            "voice-trim-start",
            start,
            0.0,
            (end - MIN_VOICE_TRIM_SPAN).max(0.0),
        ),
        TrimEdge::End => (
            "End",
            "voice-trim-end",
            end,
            (start + MIN_VOICE_TRIM_SPAN).min(1.0),
            1.0,
        ),
    };
    let adjust = move |next: f32| {
        let next = next.clamp(min, max);
        match edge {
            TrimEdge::Start => vm.get().on_set_voice_recording_trim(next, end),
            TrimEdge::End => vm.get().on_set_voice_recording_trim(start, next),
        }
    };
    const THUMB: f32 = 14.0;
    let seconds = duration.as_secs_f32();
    // One nudge equals the least significant digit in the time label.
    let tick = Duration::from_millis(100);
    let step = tick.as_secs_f32() / duration.max(tick).as_secs_f32();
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
                    .content_description(format!("Move {name} earlier by 0.1 seconds")),
                move || adjust(value - step),
            );
            VoiceSlider(
                Modifier::empty()
                    .weight(1.0)
                    .height(44.0)
                    .test_tag(tag)
                    .content_description(format!("{name} of voice note")),
                value,
                (min, max),
                SliderSpec::new().thumb_extent(THUMB).rotary_step(step),
                adjust,
                move |position| {
                    Text(
                        format!("{name} {:.1}s", seconds * position),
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
                    .content_description(format!("Move {name} later by 0.1 seconds")),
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
