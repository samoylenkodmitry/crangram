// The time of a message beside the last line of its text.

use std::rc::Rc;

use cranpose::{
    Measurables, MeasurePolicy, MeasureResult, MeasureScope, Placement,
    prelude::*,
    text::{AnnotatedString, TextLayoutOptions, TextStyle, prepare_text_layout},
};

const GAP: f32 = 14.0;

/// Words as they are laid out.
type Words = (Rc<AnnotatedString>, TextStyle);

/// Text with its time. The time ends the last line of `words` when that line has room for it, else
/// it takes a line of its own.
#[composable]
pub(crate) fn TextWithTime(
    words: Option<Words>,
    body: impl Fn() + 'static,
    time: impl Fn() + 'static,
) {
    let body = Rc::new(body);
    let time = Rc::new(time);
    Layout(Modifier::empty(), TimeBeside { words }, move || {
        let body = Rc::clone(&body);
        let time = Rc::clone(&time);
        Box(Modifier::empty(), BoxSpec::new(), move || body());
        Box(Modifier::empty(), BoxSpec::new(), move || time());
    });
}

#[derive(Clone, PartialEq)]
struct TimeBeside {
    words: Option<Words>,
}

impl TimeBeside {
    // The text was laid out for its own node a moment ago, so the shared layout answers.
    fn last_line_end(&self, max_width: f32) -> Option<f32> {
        let (text, style) = self.words.as_ref()?;
        let lines =
            &prepare_text_layout(text, style, TextLayoutOptions::default(), Some(max_width)).layout;
        let last = lines.line_count().checked_sub(1)?;
        Some(lines.line_right(last))
    }

    // The size of both parts, and where the time goes.
    fn arrange(&self, text: Size, time: Size, max_width: f32) -> (Size, Point) {
        let beside = self
            .last_line_end(max_width)
            .map(|end| end + GAP + time.width)
            .filter(|beside| *beside <= max_width);
        let (width, height) = match beside {
            Some(beside) => (beside, text.height.max(time.height)),
            None => (time.width, text.height + time.height),
        };
        let size = Size::new(width.max(text.width), height);
        let corner = Point::new(size.width - time.width, size.height - time.height);
        (size, corner)
    }
}

impl MeasurePolicy for TimeBeside {
    fn measure(
        &self,
        _scope: &dyn MeasureScope,
        measurables: Measurables<'_>,
        constraints: Constraints,
    ) -> MeasureResult {
        let loose = constraints.loosen();
        let text = measurables.at(0).measure(loose);
        let time = measurables.at(1).measure(loose);
        let (size, corner) = self.arrange(
            Size::new(text.width(), text.height()),
            Size::new(time.width(), time.height()),
            constraints.max_width,
        );
        let size = Size::new(
            size.width.max(constraints.min_width),
            size.height.max(constraints.min_height),
        );
        MeasureResult::new(
            size,
            vec![
                Placement::new(text.node_id(), 0.0, 0.0, 0.0),
                Placement::new(time.node_id(), corner.x, corner.y, 0.0),
            ],
        )
    }

    fn min_intrinsic_width(&self, measurables: Measurables<'_>, height: f32) -> f32 {
        measurables
            .iter()
            .map(|part| part.min_intrinsic_width(height))
            .fold(0.0, f32::max)
    }

    fn max_intrinsic_width(&self, measurables: Measurables<'_>, height: f32) -> f32 {
        measurables
            .iter()
            .map(|part| part.max_intrinsic_width(height))
            .sum::<f32>()
            + GAP
    }

    fn min_intrinsic_height(&self, measurables: Measurables<'_>, width: f32) -> f32 {
        let text = measurables.at(0);
        let time = measurables.at(1);
        self.arrange(
            Size::new(
                text.max_intrinsic_width(f32::INFINITY).min(width),
                text.min_intrinsic_height(width),
            ),
            Size::new(
                time.max_intrinsic_width(f32::INFINITY).min(width),
                time.min_intrinsic_height(width),
            ),
            width,
        )
        .0
        .height
    }

    fn max_intrinsic_height(&self, measurables: Measurables<'_>, width: f32) -> f32 {
        self.min_intrinsic_height(measurables, width)
    }
}
