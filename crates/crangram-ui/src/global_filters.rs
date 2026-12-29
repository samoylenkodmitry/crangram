//! Server filters for the search field in the chat list.
use crangram_client::{
    GlobalFilters, HistoryDay, SearchFolder, SearchKind, SearchPeers, schedule_now,
};
use cranpose::{
    liquid::CalendarDate,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, ScrollState, Text,
        composable, local_focus_manager, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::DialogListViewModel,
    schedule_picker::{DayPicker, PickerDialog},
    search_filters::{FilterRow, KINDS},
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};

#[derive(Clone, Copy, PartialEq)]
enum Picker {
    Peers,
    Folder,
    Kind,
    Dates,
}

const PEERS: &[(SearchPeers, &str)] = &[
    (SearchPeers::All, "All chats"),
    (SearchPeers::People, "People"),
    (SearchPeers::Groups, "Groups"),
    (SearchPeers::Channels, "Channels"),
];
const FOLDERS: &[(SearchFolder, &str)] = &[
    (SearchFolder::All, "All folders"),
    (SearchFolder::Main, "Main"),
    (SearchFolder::Archive, "Archive"),
];

fn label<T: Default + PartialEq>(
    name: &'static str,
    choices: &[(T, &'static str)],
    selected: T,
) -> &'static str {
    if selected == T::default() {
        return name;
    }
    choices
        .iter()
        .find(|(value, _)| *value == selected)
        .map_or("All", |(_, name)| *name)
}

fn date(day: HistoryDay) -> String {
    let d = CalendarDate::from_unix_days(day.unix_days());
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

fn range(filters: GlobalFilters) -> String {
    match (filters.from, filters.through) {
        (None, None) => "Date".into(),
        (Some(a), None) => format!("From {}", date(a)),
        (None, Some(b)) => format!("Through {}", date(b)),
        (Some(a), Some(b)) if a == b => date(a),
        (Some(a), Some(b)) => format!("{} – {}", date(a), date(b)),
    }
}

#[composable]
pub(crate) fn GlobalFiltersBar(
    filters: GlobalFilters,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let picker = rememberMutableStateOf(|| None::<Picker>);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let focus = local_focus_manager().current();
    Row(
        Modifier::empty()
            .fill_max_width()
            .horizontal_scroll(scroll, false)
            .padding_symmetric(10.0, 4.0)
            .test_tag("global-filters"),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            for (which, tag, name, active) in [
                (
                    Picker::Peers,
                    "global-peers",
                    label("Chats", PEERS, filters.peers).to_owned(),
                    filters.peers != SearchPeers::All,
                ),
                (
                    Picker::Kind,
                    "global-kind",
                    label("Type", KINDS, filters.kind).to_owned(),
                    filters.kind != SearchKind::All,
                ),
                (
                    Picker::Dates,
                    "global-dates",
                    range(filters),
                    filters.from.is_some() || filters.through.is_some(),
                ),
                (
                    Picker::Folder,
                    "global-folder",
                    label("Folder", FOLDERS, filters.folder).to_owned(),
                    filters.folder != SearchFolder::All,
                ),
            ] {
                PillButton(
                    name,
                    if active {
                        palette.accent
                    } else {
                        palette.surface
                    },
                    if active {
                        palette.text_on_accent
                    } else {
                        palette.text_secondary
                    },
                    Modifier::empty().test_tag(tag),
                    move || {
                        let _ = focus.clear_focus();
                        picker.set(Some(which));
                    },
                );
            }
            if filters != GlobalFilters::default() {
                PillButton(
                    "Reset".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty().test_tag("global-reset"),
                    move || vm.get().on_filters(GlobalFilters::default()),
                );
            }
        },
    );
    let dismiss = move || picker.set(None);
    let apply = move |scope| {
        dismiss();
        vm.get().on_filters(scope);
    };
    match picker.get() {
        None => {}
        Some(Picker::Dates) => DateRange(filters, palette, dismiss, apply),
        Some(which) => PickerDialog(palette, dismiss, move |panel| {
            Column(panel.padding(10.0), ColumnSpec::new(), move || {
                match which {
                    Picker::Peers => Options(PEERS, filters.peers, palette, move |peers| {
                        apply(GlobalFilters { peers, ..filters });
                    }),
                    Picker::Folder => Options(FOLDERS, filters.folder, palette, move |folder| {
                        apply(GlobalFilters { folder, ..filters });
                    }),
                    Picker::Kind => Options(KINDS, filters.kind, palette, move |kind| {
                        apply(GlobalFilters { kind, ..filters });
                    }),
                    Picker::Dates => {}
                }
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty().fill_max_width(),
                    dismiss,
                );
            });
        }),
    }
}

#[composable]
fn Options<T: Copy + PartialEq + std::fmt::Debug + 'static>(
    choices: &'static [(T, &'static str)],
    selected: T,
    palette: CrangramPalette,
    choose: impl Fn(T) + Copy + 'static,
) {
    for &(value, name) in choices {
        FilterRow(
            name.into(),
            format!("global-option-{value:?}").to_ascii_lowercase(),
            value == selected,
            palette,
            move || choose(value),
        );
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Bound {
    From,
    Through,
}

#[composable]
fn DateRange(
    filters: GlobalFilters,
    palette: CrangramPalette,
    dismiss: impl Fn() + Copy + 'static,
    apply: impl Fn(GlobalFilters) + Copy + 'static,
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
                initial,
                palette,
                title,
                "Choose",
                move || bound.set(None),
                move |day| {
                    draft.set(match edge {
                        Bound::From => GlobalFilters {
                            from: Some(day),
                            ..current
                        },
                        Bound::Through => GlobalFilters {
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
                    (Bound::From, "From", "global-from", current.from),
                    (Bound::Through, "Through", "global-through", current.through),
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
                                            Bound::From => GlobalFilters {
                                                from: None,
                                                ..current
                                            },
                                            Bound::Through => GlobalFilters {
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
                            Modifier::empty().weight(1.0).test_tag("global-dates-apply"),
                            move || apply(current),
                        );
                    },
                );
            },
        );
    });
}
