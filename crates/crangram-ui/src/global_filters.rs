//! Server filters for the search field in the chat list.
use crangram_client::{GlobalFilters, SearchFolder, SearchKind, SearchPeers};
use cranpose::prelude::{
    Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, ScrollState, Text,
    VerticalAlignment, composable, local_focus_manager, remember, rememberMutableStateOf,
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::DialogListViewModel,
    schedule_picker::PickerDialog,
    search_dates::{DateRange, range},
    search_filters::{FilterRow, KINDS},
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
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

#[composable]
pub(crate) fn GlobalFiltersBar(
    filters: GlobalFilters,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    if filters.peers == SearchPeers::PublicPosts {
        Row(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(10.0, 4.0),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(12.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                PillButton(
                    "My chats".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty().test_tag("global-reset"),
                    move || vm.get().on_filters(GlobalFilters::default()),
                );
                Text(
                    "Public posts",
                    Modifier::empty().weight(1.0),
                    text_style(
                        16.0,
                        cranpose::text::FontWeight::SEMI_BOLD,
                        palette.text_primary,
                    ),
                );
            },
        );
        return;
    }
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
                    range(filters.dates),
                    !filters.dates.is_empty(),
                ),
                (
                    Picker::Folder,
                    "global-folder",
                    label("Folder", FOLDERS, filters.folder).to_owned(),
                    filters.folder != SearchFolder::All,
                ),
            ] {
                if which == Picker::Folder {
                    PillButton(
                        "Posts".into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty()
                            .test_tag("global-posts")
                            .content_description("Search public posts"),
                        move || {
                            let _ = focus.clear_focus();
                            vm.get().on_filters(GlobalFilters::public_posts());
                        },
                    );
                }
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
        Some(Picker::Dates) => DateRange(None, filters.dates, palette, dismiss, move |dates| {
            apply(GlobalFilters { dates, ..filters });
        }),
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
