//! Filter drafts stay inside the dialog until the user applies them.
use std::sync::Arc;

use crangram_client::{ChatId, SearchFilters, SearchKind};
use cranpose::{
    liquid::{LiquidSegmentedControl, LiquidTheme},
    prelude::{
        Color, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Row, RowSpec, SemanticsWidgetRole, Text, TextWithOptions,
        VerticalAlignment, composable, key, remember, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, ViewModelStoreOwner};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, glass_modal_modifier, single_line_options},
};

const KINDS: &[(SearchKind, &str)] = &[
    (SearchKind::All, "All messages"),
    (SearchKind::Media, "Photos and videos"),
    (SearchKind::Photos, "Photos"),
    (SearchKind::Videos, "Videos"),
    (SearchKind::Files, "Files"),
    (SearchKind::Links, "Links"),
    (SearchKind::Music, "Music"),
    (SearchKind::Voice, "Voice messages"),
    (SearchKind::VideoNotes, "Video messages"),
    (SearchKind::Gifs, "GIFs"),
    (SearchKind::Polls, "Polls"),
    (SearchKind::Pinned, "Pinned"),
    (SearchKind::Contacts, "Contacts"),
    (SearchKind::Locations, "Locations"),
];

pub(crate) fn description(filters: SearchFilters, vm: Handle<ChatViewModel>) -> String {
    let kind = KINDS
        .iter()
        .find(|(kind, _)| *kind == filters.kind)
        .map_or("Filters", |(_, label)| *label);
    if let Some(id) = filters.sender {
        let author = vm
            .get()
            .search_authors()
            .into_iter()
            .find(|a| a.id == id)
            .map_or_else(|| id.stable_key().to_string(), |a| a.label);
        if filters.kind == SearchKind::All {
            return format!("From {author}");
        }
        return format!("{kind} · {author}");
    }
    if filters.is_empty() {
        "Filters".into()
    } else {
        kind.into()
    }
}

#[composable]
pub(crate) fn FilterDialog(
    chat: ChatId,
    applied: SearchFilters,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
    dismiss: impl Fn() + Copy + 'static,
    apply: impl Fn(SearchFilters) + Copy + 'static,
) {
    let group = matches!(chat, ChatId::Group(_) | ChatId::Channel(_));
    ViewModelStoreOwner(move || {
        crate::list_actions::ActionDialog(Callback::new(dismiss), move |place| {
            LiquidTheme(palette.liquid_theme(), move || {
                let draft = rememberMutableStateOf(move || applied);
                let from = rememberMutableStateOf(|| false);
                Column(
                    glass_modal_modifier(
                        place.padding(10.0).width_in(0.0, 400.0).fill_max_width(),
                        22.0,
                        palette,
                    )
                    .padding(10.0)
                    .test_tag("search-filter-dialog"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move || {
                        Row(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_each(8.0, 0.0, 0.0, 0.0),
                            RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                Text(
                                    "Search filters",
                                    Modifier::empty().weight(1.0),
                                    text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                                );
                                VectorIconButtonWithModifier(
                                    IconKind::Close,
                                    IconButtonSpec::round(
                                        palette.surface,
                                        palette.text_secondary,
                                        32.0,
                                    ),
                                    Modifier::empty().test_tag("search-filter-cancel"),
                                    dismiss,
                                );
                            },
                        );
                        let show_authors = from.get();
                        if group {
                            LiquidSegmentedControl(
                                Modifier::empty()
                                    .fill_max_width()
                                    .height(44.0)
                                    .test_tag("search-filter-tabs"),
                                usize::from(show_authors),
                                move |i| from.set(i == 1),
                                move |tabs| {
                                    tabs.segment("Type");
                                    tabs.segment("From");
                                },
                            );
                        }
                        key(show_authors, move || {
                            if show_authors {
                                SenderList(vm, draft.get(), palette, move |filters| {
                                    draft.set(filters);
                                });
                            } else {
                                TypeList(draft.get(), palette, move |filters| {
                                    draft.set(filters);
                                });
                            }
                        });
                        Row(
                            Modifier::empty().fill_max_width(),
                            RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                            move || {
                                PillButton(
                                    "Reset".into(),
                                    palette.surface,
                                    palette.text_secondary,
                                    Modifier::empty()
                                        .weight(1.0)
                                        .test_tag("search-filter-reset"),
                                    move || apply(SearchFilters::default()),
                                );
                                PillButton(
                                    "Apply".into(),
                                    palette.accent_soft,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .weight(1.0)
                                        .test_tag("search-filter-apply"),
                                    move || apply(draft.get_non_reactive()),
                                );
                            },
                        );
                    },
                );
            });
        });
    });
}

fn choices(count: usize) -> Modifier {
    Modifier::empty()
        .weight_with_fill(1.0, false)
        .height(44.0 * count as f32)
        .fill_max_width()
        .clip_to_bounds()
}

#[composable]
fn TypeList(
    filters: SearchFilters,
    palette: CrangramPalette,
    select: impl Fn(SearchFilters) + Copy + 'static,
) {
    LazyColumn(
        choices(KINDS.len()),
        rememberLazyListState(),
        LazyColumnSpec::new(),
        move |scope| {
            scope.items(LazyItems::new(KINDS.len()), move |i| {
                let (kind, label) = KINDS[i];
                FilterRow(
                    label.to_owned(),
                    format!("search-kind-{kind:?}").to_ascii_lowercase(),
                    filters.kind == kind,
                    palette,
                    move || select(SearchFilters { kind, ..filters }),
                );
            });
        },
    );
}

#[composable]
fn SenderList(
    vm: Handle<ChatViewModel>,
    filters: SearchFilters,
    palette: CrangramPalette,
    select: impl Fn(SearchFilters) + Copy + 'static,
) {
    let authors: Arc<[crate::presentation::SearchAuthor]> =
        remember(move || Arc::from(vm.get().search_authors())).with(Arc::clone);
    let count = authors.len() + 1;
    LazyColumn(
        choices(count),
        rememberLazyListState(),
        LazyColumnSpec::new(),
        move |scope| {
            let rows = Arc::clone(&authors);
            scope.items(LazyItems::new(count), move |i| {
                let author = i.checked_sub(1).map(|index| &rows[index]);
                let sender = author.map(|a| a.id);
                let label = author.map_or("Everyone", |a| a.label.as_str());
                let tag = sender.map_or_else(
                    || "search-sender-all".into(),
                    |id| format!("search-sender-{}", id.stable_key()),
                );
                FilterRow(
                    label.to_owned(),
                    tag,
                    filters.sender == sender,
                    palette,
                    move || select(SearchFilters { sender, ..filters }),
                );
            });
        },
    );
}

#[composable]
fn FilterRow(
    label: String,
    tag: String,
    selected: bool,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    Row(
        Modifier::empty()
            .test_tag(tag)
            .fill_max_width()
            .height_in(44.0, f32::INFINITY)
            .background(if selected {
                palette.accent_soft
            } else {
                Color::TRANSPARENT
            })
            .rounded_corners(12.0)
            .selectable(selected, Some(SemanticsWidgetRole::RadioButton), on_click)
            .padding_symmetric(12.0, 6.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                label.clone(),
                Modifier::empty().weight(1.0),
                text_style(
                    15.0,
                    FontWeight::MEDIUM,
                    if selected {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    },
                ),
                single_line_options(),
            );
            if selected {
                VectorIcon(IconKind::Check, palette.accent_text, 18.0);
            }
        },
    );
}
