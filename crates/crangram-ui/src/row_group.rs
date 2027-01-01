//! Groups of flat rows on one glass, as on a page of settings.

use cranpose::{prelude::*, text::FontWeight};

use crate::{
    icons::{IconKind, VectorIcon},
    live_glass::{Ground, provide_ground},
    motion::rememberTouch,
    theme::{CrangramPalette, text_style},
    widgets::single_line_options,
};

const RADIUS: f32 = 26.0;
const EDGE: f32 = 18.0;
const ICON: f32 = 23.0;
const GAP: f32 = 16.0;
const ROW: f32 = 50.0;
// The light of a pressed row keeps away from the edge of the glass.
const LIGHT_ROOM: f32 = 6.0;

/// The name over a group of rows.
#[composable]
fn GroupTitle(title: &'static str, palette: CrangramPalette) {
    Text(
        title,
        Modifier::empty().padding_each(EDGE, 10.0, EDGE, 0.0),
        text_style(17.0, FontWeight::SEMI_BOLD, palette.accent_text),
    );
}

/// Puts `content` on one glass under `title`. Whatever lies there is flat.
#[composable]
pub(crate) fn RowGroup<C>(title: &'static str, palette: CrangramPalette, content: C)
where
    C: Fn() + 'static,
{
    GroupTitle(title, palette);
    RowGroupBody(palette, content);
}

/// A glass group under an existing page heading.
#[composable]
pub(crate) fn RowGroupBody(palette: CrangramPalette, content: impl Fn() + 'static) {
    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), RADIUS, palette)
            .padding_symmetric(0.0, 7.0),
        ColumnSpec::new(),
        move || provide_ground(Ground::Glass, || content()),
    );
}

/// The place of a part of a group that is no row, with the room of a row beside it.
pub(crate) fn group_part() -> Modifier {
    Modifier::empty()
        .fill_max_width()
        .padding_symmetric(EDGE, 8.0)
}

/// Holds a part of a group that is no row.
#[composable]
pub(crate) fn GroupPart<C>(content: C)
where
    C: Fn() + 'static,
{
    Column(
        group_part(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        content,
    );
}

/// What a row of a group says and what it does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RowKind {
    /// Opens a page.
    #[default]
    Opens,
    /// Acts at once.
    Acts,
    /// Takes something away.
    Destroys,
}

/// One row: an icon, a name and perhaps a value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GroupRow {
    icon: IconKind,
    name: String,
    tag: String,
    value: Option<String>,
    kind: RowKind,
    is_enabled: bool,
}

impl GroupRow {
    pub(crate) fn new(icon: IconKind, name: impl Into<String>, tag: impl Into<String>) -> Self {
        Self {
            icon,
            name: name.into(),
            tag: tag.into(),
            value: None,
            kind: RowKind::Opens,
            is_enabled: true,
        }
    }

    pub(crate) fn kind(self, kind: RowKind) -> Self {
        Self { kind, ..self }
    }

    pub(crate) fn value(self, value: impl Into<String>) -> Self {
        Self {
            value: Some(value.into()),
            ..self
        }
    }

    pub(crate) fn enabled(self, is_enabled: bool) -> Self {
        Self { is_enabled, ..self }
    }
}

/// Shows `row`. A press washes it with light.
#[composable]
pub(crate) fn ActionRow(row: GroupRow, palette: CrangramPalette, on_click: impl Fn() + 'static) {
    let touch = rememberTouch();
    let GroupRow {
        icon,
        name,
        tag,
        value,
        kind,
        is_enabled,
    } = row;
    let ink = match (is_enabled, kind) {
        (false, _) => palette.text_muted,
        (true, RowKind::Destroys) => palette.danger_red,
        (true, RowKind::Opens | RowKind::Acts) => palette.text_primary,
    };
    let place = Modifier::empty()
        .fill_max_width()
        .height(ROW)
        .padding_symmetric(LIGHT_ROOM, 0.0);
    let light = touch.wash(place, ROW * 0.42, palette.text_primary.with_alpha(0.12));
    let surface = if is_enabled {
        touch.clickable(light, move |_: Point| on_click())
    } else {
        light
    };
    Row(
        surface
            .test_tag(tag)
            .merge_descendants()
            .semantics(move |config| {
                config.role = Some(SemanticsWidgetRole::Button);
                config.enabled = is_enabled;
            })
            .padding_symmetric(EDGE - LIGHT_ROOM, 0.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(GAP))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(icon, ink, ICON);
            TextWithOptions(
                name.clone(),
                Modifier::empty().weight(1.0),
                text_style(16.5, FontWeight::MEDIUM, ink),
                single_line_options(),
            );
            if let Some(value) = value.clone() {
                TextWithOptions(
                    value,
                    Modifier::empty(),
                    text_style(15.0, FontWeight::NORMAL, palette.text_secondary),
                    single_line_options(),
                );
            }
            if kind == RowKind::Opens {
                VectorIcon(IconKind::ChevronRight, palette.text_secondary, 16.0);
            }
        },
    );
}
