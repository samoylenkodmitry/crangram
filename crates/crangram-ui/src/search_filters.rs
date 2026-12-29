//! Filter drafts stay inside the dialog until the user applies them.
use std::sync::Arc;

use crangram_client::{ChatId, SearchFilters, SearchKind, SearchPhase};
use cranpose::{
    DisposableEffect, LaunchedEffect,
    liquid::{LiquidSegmentedControl, LiquidTheme},
    prelude::{
        Color, Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, Row, RowSpec, SemanticsWidgetRole, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, key, remember, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner, snapshotFlow};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::{ChatViewModel, SearchAuthor, search_queries},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, InputFieldSpec, PillButton, StyledTextField, glass_modal_modifier,
        single_line_options,
    },
};

pub(crate) const KINDS: &[(SearchKind, &str)] = &[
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

pub(crate) fn description(filters: SearchFilters, label: Option<String>) -> String {
    let date = crate::search_dates::range(filters.dates);
    let details = type_and_author(filters, label);
    if filters.dates.is_empty() {
        details
    } else if filters.sender.is_none() && filters.kind == SearchKind::All {
        date
    } else {
        format!("{date} · {details}")
    }
}

fn type_and_author(filters: SearchFilters, label: Option<String>) -> String {
    let kind = KINDS
        .iter()
        .find(|(kind, _)| *kind == filters.kind)
        .map_or("Filters", |(_, label)| *label);
    if let Some(id) = filters.sender {
        let author = label.unwrap_or_else(|| id.stable_key().to_string());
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
    apply: impl Fn(SearchFilters, Option<String>) + Copy + 'static,
) {
    let draft = rememberMutableStateOf(move || applied);
    let label = rememberMutableStateOf(|| None::<String>);
    let editing_dates = rememberMutableStateOf(|| false);
    if editing_dates.get() {
        let current = draft.get();
        crate::search_dates::DateRange(
            Some(crate::calendar_days::CalendarOwner::Chat(chat, vm)),
            current.dates,
            palette,
            move || editing_dates.set(false),
            move |dates| {
                draft.set(SearchFilters { dates, ..current });
                editing_dates.set(false);
            },
        );
        return;
    }
    let group = matches!(chat, ChatId::Group(_) | ChatId::Channel(_));
    ViewModelStoreOwner(move || {
        crate::list_actions::ActionDialog(Callback::new(dismiss), move |place| {
            LiquidTheme(palette.liquid_theme(), move || {
                if group {
                    DisposableEffect(chat, move |scope| {
                        scope.on_dispose(move || vm.get().on_close_members(chat))
                    });
                }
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
                                let dates = draft.get().dates;
                                let selected = !dates.is_empty();
                                PillButton(
                                    "Dates".into(),
                                    if selected {
                                        palette.accent
                                    } else {
                                        palette.surface
                                    },
                                    if selected {
                                        palette.text_on_accent
                                    } else {
                                        palette.accent_text
                                    },
                                    Modifier::empty()
                                        .test_tag("chat-date-range")
                                        .content_description(format!(
                                            "Filter dates, {}",
                                            crate::search_dates::range(dates)
                                        )),
                                    move || editing_dates.set(true),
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
                                let current = draft.get();
                                SenderList(chat, vm, current.sender, palette, move |author| {
                                    let sender = author.as_ref().map(|a| a.id);
                                    label.set(author.map(|a| a.label));
                                    draft.set(SearchFilters { sender, ..current });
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
                                    move || apply(SearchFilters::default(), None),
                                );
                                PillButton(
                                    "Apply".into(),
                                    palette.accent_soft,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .weight(1.0)
                                        .test_tag("search-filter-apply"),
                                    move || {
                                        apply(draft.get_non_reactive(), label.get_non_reactive());
                                    },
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
    chat: ChatId,
    vm: Handle<ChatViewModel>,
    selected: Option<ChatId>,
    palette: CrangramPalette,
    select: impl Fn(Option<SearchAuthor>) + Copy + 'static,
) {
    let field = remember(|| TextFieldState::new("")).with(|s| *s);
    let group = matches!(chat, ChatId::Group(_));
    if group {
        LaunchedEffect(chat, async move |_| {
            vm.get().on_find_members(chat, String::new());
        });
    } else {
        CollectFlow(
            chat,
            search_queries(snapshotFlow(move || field.text())),
            move |text| vm.get().on_find_members(chat, text),
        );
    }
    let input = field.text();
    let term = input.trim().trim_start_matches('@');
    let state = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let page = state
        .messages
        .member_directory
        .as_ref()
        .filter(|p| p.chat == chat && (group || p.restricted || p.query == term));
    let authors: Arc<[SearchAuthor]> = Arc::from(SearchAuthor::matching(
        &state.messages.active_messages,
        vm.get().account_id(),
        page,
        term,
    ));
    let phase = page.map(|p| p.phase);
    let more = page.is_some_and(|p| p.next.is_some());
    let show_all = term.is_empty();
    let list = rememberLazyListState();
    LaunchedEffect(input, async move |_| {
        list.scroll_to_item(0, 0.0);
    });
    StyledTextField(
        field,
        InputFieldSpec::single_line("Find a member"),
        Modifier::empty()
            .fill_max_width()
            .test_tag("search-member-input"),
        palette,
    );
    let restricted = page.is_some_and(|p| p.restricted);
    let empty = authors.is_empty();
    let show_footer = restricted
        || more
        || !matches!(phase, Some(SearchPhase::Ready) | None)
        || (empty && !show_all);
    let count = authors.len() + usize::from(show_all) + usize::from(show_footer);
    LazyColumn(choices(count), list, LazyColumnSpec::new(), move |scope| {
        let rows = Arc::clone(&authors);
        let keys = Arc::clone(&authors);
        if show_all {
            scope.item(move || {
                FilterRow(
                    "Everyone".into(),
                    "search-sender-all".into(),
                    selected.is_none(),
                    palette,
                    move || select(None),
                );
            });
        }
        scope.items(
            LazyItems::new(rows.len()).key(move |i| keys[i].id.stable_key().cast_unsigned()),
            move |i| {
                let author = rows[i].clone();
                let tag = format!("search-sender-{}", author.id.stable_key());
                FilterRow(
                    author.label.clone(),
                    tag,
                    selected == Some(author.id),
                    palette,
                    move || select(Some(author.clone())),
                );
            },
        );
        if show_footer {
            scope.item(move || {
                if restricted {
                    Text(
                        "Only recent senders are available",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                } else {
                    MemberFooter(chat, field, phase, more, palette, vm);
                }
            });
        }
    });
}

#[composable]
fn MemberFooter(
    chat: ChatId,
    field: TextFieldState,
    phase: Option<SearchPhase>,
    more: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    match phase {
        None | Some(SearchPhase::Loading) => {
            Text(
                "Finding members…",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
        }
        Some(SearchPhase::Offline | SearchPhase::Failed) => PillButton(
            "Retry member search".into(),
            palette.surface,
            palette.accent_text,
            Modifier::empty().test_tag("member-retry"),
            move || {
                if more {
                    vm.get().on_more_members(chat, field.text());
                } else {
                    vm.get().on_find_members(chat, field.text());
                }
            },
        ),
        Some(SearchPhase::Ready) if more => PillButton(
            "More members".into(),
            palette.surface,
            palette.accent_text,
            Modifier::empty().test_tag("member-more"),
            move || vm.get().on_more_members(chat, field.text()),
        ),
        Some(SearchPhase::Ready) => {
            Text(
                "No matching members",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
        }
    }
}

#[composable]
pub(crate) fn FilterRow(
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
