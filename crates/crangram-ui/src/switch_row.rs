//! Settings that are on or off, and short choices.

use std::rc::Rc;

use cranpose::{liquid::LiquidToggle, prelude::*, text::FontWeight};

use crate::{
    tab_lens::{Segment, SegmentedChoice},
    theme::{CrangramPalette, text_style},
};

const NAME: f32 = 15.0;
const NOTE: f32 = 12.0;
// A switch that waits for the server or for a right of the user.
const DIMMED: f32 = 0.45;

/// What a switch turns on, and the tag of the switch.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SwitchLabel {
    name: String,
    note: Option<String>,
    tag: String,
    is_enabled: bool,
}

impl SwitchLabel {
    pub(crate) fn new(name: impl Into<String>, tag: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            note: None,
            tag: tag.into(),
            is_enabled: true,
        }
    }

    /// Explains the switch in a line under its name.
    pub(crate) fn note(self, note: impl Into<String>) -> Self {
        Self {
            note: Some(note.into()),
            ..self
        }
    }

    pub(crate) fn enabled(self, is_enabled: bool) -> Self {
        Self { is_enabled, ..self }
    }
}

/// A line with a name and a switch at its end.
#[composable]
pub(crate) fn SwitchRow(
    label: SwitchLabel,
    is_on: bool,
    palette: CrangramPalette,
    on_change: impl Fn(bool) + 'static,
) {
    let on_change: Rc<dyn Fn(bool)> = Rc::new(on_change);
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(0.0, 4.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(12.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let words = label.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    Text(
                        words.name.clone(),
                        Modifier::empty(),
                        text_style(NAME, FontWeight::MEDIUM, palette.text_primary),
                    );
                    if let Some(note) = words.note.clone() {
                        Text(
                            note,
                            Modifier::empty(),
                            text_style(NOTE, FontWeight::NORMAL, palette.text_secondary),
                        );
                    }
                },
            );
            Switch(label.clone(), is_on, Rc::clone(&on_change));
        },
    );
}

/// A name and its switch beside other controls of a bar. `ink` is the colour of the name.
#[composable]
pub(crate) fn InlineSwitch(
    label: SwitchLabel,
    is_on: bool,
    ink: Color,
    on_change: impl Fn(bool) + 'static,
) {
    let on_change: Rc<dyn Fn(bool)> = Rc::new(on_change);
    Row(
        Modifier::empty().padding_symmetric(6.0, 2.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                label.name.clone(),
                Modifier::empty(),
                text_style(13.5, FontWeight::MEDIUM, ink),
            );
            Switch(label.clone(), is_on, Rc::clone(&on_change));
        },
    );
}

#[composable(no_skip)]
fn Switch(label: SwitchLabel, is_on: bool, on_change: Rc<dyn Fn(bool)>) {
    let SwitchLabel {
        name,
        tag,
        is_enabled,
        ..
    } = label;
    let place = Modifier::empty()
        .test_tag(tag)
        .content_description(name)
        .semantics(move |config| config.enabled = is_enabled)
        .graphics_layer(move || GraphicsLayer {
            alpha: if is_enabled { 1.0 } else { DIMMED },
            ..Default::default()
        });
    LiquidToggle(place, is_on, move |is_on| {
        if is_enabled {
            on_change(is_on);
        }
    });
}

/// A short choice between values, each with its segment.
#[composable]
pub(crate) fn ChoiceRow<T: Clone + PartialEq + 'static>(
    choices: Vec<(T, Segment)>,
    selected: T,
    palette: CrangramPalette,
    on_select: impl Fn(T) + 'static,
) {
    let at = choices.iter().position(|(value, _)| *value == selected);
    let (values, segments): (Vec<T>, Vec<Segment>) = choices.into_iter().unzip();
    let pick = Rc::new(move |at: usize| on_select(values[at].clone()));
    SegmentedChoice(segments, at, palette, move |at| pick(at));
}
