//! Date range selection for global and in-chat message search.
use crangram_client::{HistoryDay, SearchDates, schedule_now};
use cranpose::{
    liquid::CalendarDate,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, composable,
        rememberMutableStateOf,
    },
    text::FontWeight,
};

use crate::{
    schedule_picker::{DayPicker, PickerDialog},
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};
fn date(day: HistoryDay) -> String {
    let d = CalendarDate::from_unix_days(day.unix_days());
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

pub(crate) fn range(filters: SearchDates) -> String {
    match (filters.from, filters.through) {
        (None, None) => "Date".into(),
        (Some(a), None) => format!("From {}", date(a)),
        (None, Some(b)) => format!("Through {}", date(b)),
        (Some(a), Some(b)) if a == b => date(a),
        (Some(a), Some(b)) => format!("{} – {}", date(a), date(b)),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Bound {
    From,
    Through,
}

#[composable]
pub(crate) fn DateRange(
    owner: Option<crate::calendar_days::CalendarOwner>,
    filters: SearchDates,
    palette: CrangramPalette,
    dismiss: impl Fn() + Copy + 'static,
    apply: impl Fn(SearchDates) + Copy + 'static,
) {
    let draft = rememberMutableStateOf(move || filters);
    let bound = rememberMutableStateOf(|| None::<Bound>);
    let current = draft.get();
    if let Some(edge) = bound.get() {
        let (day, title) = match edge {
            Bound::From => (current.from.or(current.through), "From date"),
            Bound::Through => (current.through.or(current.from), "Through date"),
        };
        if let Some(initial) = day.or_else(|| HistoryDay::from_unix_seconds(schedule_now())) {
            DayPicker(
                owner,
                initial,
                palette,
                title,
                "Choose",
                move || bound.set(None),
                move |day| {
                    draft.set(match edge {
                        Bound::From => SearchDates {
                            from: Some(day),
                            ..current
                        },
                        Bound::Through => SearchDates {
                            through: Some(day),
                            ..current
                        },
                    });
                    bound.set(None);
                },
            );
            return;
        }
    }
    PickerDialog(palette, dismiss, move |panel| {
        Column(
            panel.padding(12.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                Text(
                    "Message dates (UTC)",
                    Modifier::empty(),
                    text_style(16.0, FontWeight::SEMI_BOLD, palette.text_primary),
                );
                for (edge, title, tag, value) in [
                    (Bound::From, "From", "search-date-from", current.from),
                    (
                        Bound::Through,
                        "Through",
                        "search-date-through",
                        current.through,
                    ),
                ] {
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                        move || {
                            PillButton(
                                format!(
                                    "{title} {}",
                                    value.map_or_else(|| "any date".into(), date)
                                ),
                                palette.surface,
                                palette.text_primary,
                                Modifier::empty().weight(1.0).test_tag(tag),
                                move || bound.set(Some(edge)),
                            );
                            if value.is_some() {
                                PillButton(
                                    "Clear".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag(format!("{tag}-clear")),
                                    move || {
                                        draft.set(match edge {
                                            Bound::From => SearchDates {
                                                from: None,
                                                ..current
                                            },
                                            Bound::Through => SearchDates {
                                                through: None,
                                                ..current
                                            },
                                        });
                                    },
                                );
                            }
                        },
                    );
                }
                if !current.valid() {
                    Text(
                        "Choose an end date on or after the start date.",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.danger_red),
                    );
                }
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        PillButton(
                            "Cancel".into(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().weight(1.0),
                            dismiss,
                        );
                        PillButtonEnabled(
                            "Apply".into(),
                            palette.accent,
                            palette.text_on_accent,
                            current.valid(),
                            Modifier::empty().weight(1.0).test_tag("search-dates-apply"),
                            move || apply(current),
                        );
                    },
                );
            },
        );
    });
}
