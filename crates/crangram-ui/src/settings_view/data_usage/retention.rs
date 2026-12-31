// A local exception changes the lifetime of cached copies in one cloud conversation.
use crangram_client::{CacheRetention, CacheScope, DataUsageSettingsState};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LinearArrangement, Modifier, MutableState, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment, composable, remember, rememberLazyListState,
    },
    text::FontWeight,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, snapshotFlow};

use crate::{
    presentation::DataUsageViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, SearchInput, StyledSearchField, single_line_options},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CachePage {
    Account,
    Chats,
    Edit(CacheScope),
}

#[composable]
pub(super) fn RetentionChats(
    page: MutableState<CachePage>,
    vm: Handle<DataUsageViewModel>,
    state: &DataUsageSettingsState,
    palette: CrangramPalette,
) {
    let input = remember(|| SearchInput::new("")).with(|s| *s);
    let scroll = rememberLazyListState();
    let chats = vm.get().chats().collectAsStateWithLifecycle().get();
    CollectFlow((), snapshotFlow(move || input.field.text()), move |text| {
        vm.get().on_filter(text);
    });
    if let CachePage::Edit(scope) = page.get() {
        let (title, default, back) = if let CacheScope::Chat(chat) = scope {
            let Some(entry) = chats.iter().find(|entry| entry.chat == chat) else {
                Text(
                    "This chat is unavailable.",
                    Modifier::empty(),
                    text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                );
                return;
            };
            (entry.title.clone(), entry.inherited, CachePage::Chats)
        } else {
            (
                scope.label().to_owned(),
                Some(state.cache_retention),
                CachePage::Account,
            )
        };
        TextWithOptions(
            title,
            Modifier::empty().fill_max_width(),
            text_style(16.0, FontWeight::BOLD, palette.text_primary),
            single_line_options(),
        );
        Text(
            "The interval applies to cached copies on this device. A shorter interval can remove older copies now.",
            Modifier::empty(),
            text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
        );
        let selected = state.cache_exceptions.get(&scope).copied();
        Column(
            Modifier::empty()
                .fill_max_width()
                .weight(1.0)
                .vertical_scroll(
                    remember(|| cranpose::prelude::ScrollState::new(0.0)).with(|s| *s),
                    false,
                ),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                for choice in std::iter::once(None).chain(CacheRetention::ALL.map(Some)) {
                    let (label, tag) = match choice {
                        None => (
                            default.map_or_else(
                                || "Use default".to_owned(),
                                |d| format!("Use default ({})", d.label()),
                            ),
                            "default",
                        ),
                        Some(value) => (
                            value.label().to_owned(),
                            match value {
                                CacheRetention::OneDay => "day",
                                CacheRetention::OneWeek => "week",
                                CacheRetention::OneMonth => "month",
                                CacheRetention::Forever => "forever",
                            },
                        ),
                    };
                    let active = selected == choice;
                    PillButton(
                        label,
                        if active {
                            palette.accent
                        } else {
                            palette.surface
                        },
                        if active {
                            palette.text_on_accent
                        } else {
                            palette.text_primary
                        },
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("data-exception-{tag}"))
                            .semantics(move |config| config.selected = Some(active)),
                        move || {
                            if !active {
                                vm.get().on_exception(scope, choice);
                            }
                            page.set(back);
                        },
                    );
                }
            },
        );
        return;
    }
    StyledSearchField(
        input,
        "Search chats".to_owned(),
        None,
        Modifier::empty()
            .fill_max_width()
            .test_tag("data-exception-search"),
        palette,
        Some(Callback::new(move || {
            input.field.set_text("");
        })),
        None,
    );
    if chats.is_empty() {
        Text(
            "No matching chats",
            Modifier::empty(),
            text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
        );
        return;
    }
    LazyColumn(
        Modifier::empty()
            .weight(1.0)
            .fill_max_width()
            .test_tag("data-exception-list"),
        scroll,
        LazyColumnSpec::new(),
        move |scope| {
            let keys = std::sync::Arc::clone(&chats);
            let entries = std::sync::Arc::clone(&chats);
            scope.items(
                LazyItems::new(entries.len())
                    .key(move |i| keys[i].chat.stable_key().cast_unsigned()),
                move |i| {
                    let entry = &entries[i];
                    let chat = entry.chat;
                    let name = entry.title.clone();
                    let value = entry.window.map_or("Default", CacheRetention::label);
                    Row(
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("data-exception-chat-{}", chat.stable_key()))
                            .clickable(move |_| page.set(CachePage::Edit(CacheScope::Chat(chat))))
                            .padding_symmetric(8.0, 14.0),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            TextWithOptions(
                                name.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(15.0, FontWeight::MEDIUM, palette.text_primary),
                                single_line_options(),
                            );
                            Text(
                                value,
                                Modifier::empty(),
                                text_style(14.0, FontWeight::MEDIUM, palette.accent_text),
                            );
                        },
                    );
                },
            );
        },
    );
}
