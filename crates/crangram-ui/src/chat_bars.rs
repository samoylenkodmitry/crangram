// Conversation top utility bars: pinned messages banner and in-chat message search bar.

use std::sync::Arc;

use crangram_client::model::{
    ChatId, InChatSearchState, MessagePinAction, PinnedMessageSummary, SearchPhase,
};
use cranpose::{
    LaunchedEffect,
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, Key, KeyEventType, LazyColumn,
        LazyColumnSpec, LazyItems, LazyListScope, LinearArrangement, Modifier, Point, Row, RowSpec,
        SpanStyle, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable,
        derivedStateOf, key, remember, rememberLazyListState, rememberMutableStateOf,
    },
    text::{AnnotatedString, FontWeight},
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect, snapshotFlow};

use crate::{
    glass::floating_bar,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton, VectorIconButtonWithModifier},
    motion::{Entrance, entering},
    presentation::{ChatViewModel, search_queries},
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, IdCallback, InputFieldSpec, PillButton,
        StyledTextField, single_line_options,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PinPermissions {
    CanUnpin,
    ReadOnly,
}

#[composable]
pub(crate) fn PinnedMessageBanner(
    chat_id: ChatId,
    pinned: Arc<[PinnedMessageSummary]>,
    total_count: u32,
    permissions: PinPermissions,
    on_jump: IdCallback,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if pinned.is_empty() {
        return;
    }
    let active_idx = rememberMutableStateOf(|| 0_usize);
    let count = pinned.len();
    let total = usize::try_from(total_count).unwrap_or(count).max(count);
    let idx = active_idx.get().min(count.saturating_sub(1));
    let current = pinned[idx].clone();
    let target_id = current.message_id;
    let prefix = "Pinned message";
    let mut header_builder = AnnotatedString::builder().append(prefix);
    if total > 1 {
        let suffix = format!(" {} of {total}", idx + 1);
        let start = prefix.len();
        let end = start + suffix.len();
        header_builder = header_builder.append(&suffix).add_style(
            SpanStyle {
                color: Some(palette.text_secondary),
                font_weight: Some(FontWeight::MEDIUM),
                ..SpanStyle::default()
            },
            start..end,
        );
    }
    let header_label = header_builder.to_annotated_string();
    let preview_line = if current.sender_name.is_empty() {
        current.preview
    } else {
        format!("{}: {}", current.sender_name, current.preview)
    };

    Box(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(10.0, 4.0),
            20.0,
            palette.surface,
        )
        .test_tag("pinned-banner"),
        BoxSpec::new(),
        move || {
            let jump_cb = on_jump.clone();
            let header_row = header_label.clone();
            let preview_row = preview_line.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .clickable(move |_: Point| {
                        jump_cb.call(target_id);
                        if count > 1 {
                            active_idx.set((idx + 1) % count);
                        }
                    })
                    .padding_symmetric(12.0, 8.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Pin, palette.accent_text, 16.0);
                    let header_col = header_row.clone();
                    let preview_col = preview_row.clone();
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.5)),
                        move || {
                            TextWithOptions(
                                header_col.clone(),
                                Modifier::empty(),
                                text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
                                single_line_options(),
                            );
                            TextWithOptions(
                                preview_col.clone(),
                                Modifier::empty(),
                                text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
                                single_line_options(),
                            );
                        },
                    );
                    VectorIconButtonWithModifier(
                        IconKind::Menu,
                        IconButtonSpec::compact(
                            Color::from_rgba_u8(0, 0, 0, 0),
                            palette.accent_text,
                            28.0,
                        ),
                        Modifier::empty()
                            .test_tag("pinned-list-btn")
                            .content_description("All pinned messages"),
                        move || vm.get().on_open_pinned_list(chat_id),
                    );
                    match permissions {
                        PinPermissions::CanUnpin => {
                            Box(
                                Modifier::empty().test_tag("unpin-banner-btn"),
                                BoxSpec::new(),
                                move || {
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::compact(
                                            Color::from_rgba_u8(0, 0, 0, 0),
                                            palette.text_muted,
                                            28.0,
                                        ),
                                        move || {
                                            vm.get().on_update_message_pin(
                                                chat_id,
                                                target_id,
                                                MessagePinAction::Unpin,
                                            );
                                        },
                                    );
                                },
                            );
                        }
                        PinPermissions::ReadOnly => {
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::compact(
                                    Color::from_rgba_u8(0, 0, 0, 0),
                                    palette.text_muted,
                                    28.0,
                                ),
                                Modifier::empty()
                                    .test_tag("dismiss-pinned-banner-btn")
                                    .content_description("Hide pinned banner"),
                                move || vm.get().on_dismiss_pinned_banner(chat_id),
                            );
                        }
                    }
                },
            );
        },
    );
}

const SEARCH_ROW_HEIGHT: f32 = 48.0;

#[composable]
pub(crate) fn InChatSearchBar(
    chat_id: ChatId,
    search: Option<InChatSearchState>,
    on_jump: IdCallback,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let field = remember(|| TextFieldState::new("")).with(|s| *s);
    CollectFlow(chat_id, vm.get().pending_tag(), move |tag| {
        if let Some(tag) = tag {
            field.edit(|buffer| {
                buffer.clear();
                buffer.insert(&tag);
                buffer.place_cursor_at_end();
            });
            vm.get().on_tag_shown(&tag);
        }
    });
    CollectFlow(
        chat_id,
        search_queries(snapshotFlow(move || field.text())),
        move |query| {
            vm.get().on_search_text(chat_id, query);
        },
    );

    let show_filters = rememberMutableStateOf(|| false);
    let author_label = rememberMutableStateOf(|| None::<String>);
    let filters = vm
        .get()
        .applied_search()
        .collectAsStateWithLifecycle()
        .get()
        .filters;
    let query = field.text();
    let trimmed = query.trim();
    // Results can already be visible when coroflow dispatches a debounced query.
    // Reset navigation only when the field actually changes.
    let (selected_idx, requested_index) = key((chat_id, trimmed), || {
        (
            rememberMutableStateOf(|| 0_usize),
            rememberMutableStateOf(|| None::<usize>),
        )
    });
    let current = search.as_ref().filter(|s| {
        (!trimmed.is_empty() || !filters.is_empty())
            && s.query.text == trimmed
            && s.query.filters == filters
    });
    let phase = current.map_or(SearchPhase::Loading, |s| s.phase);
    let loading = current.is_some() && phase == SearchPhase::Loading;
    let has_older = current.is_some_and(|s| s.next_offset.is_some());
    let hits = current.map_or_else(Arc::default, |s| Arc::clone(&s.hits));
    let total_count = current.map_or(0, |s| s.total_count);
    let hit_count = hits.len();
    let cur_idx = selected_idx.get().min(hit_count.saturating_sub(1));
    let status_text = if trimmed.is_empty() && filters.is_empty() {
        String::new()
    } else if hit_count > 0 {
        format!("{} / {total_count}", cur_idx + 1)
    } else {
        match phase {
            SearchPhase::Ready => "No results",
            SearchPhase::Loading => "Searching…",
            SearchPhase::Failed => "Search failed",
            SearchPhase::Offline => "Offline",
        }
        .to_owned()
    };
    let list_state = rememberLazyListState();
    if show_filters.get() {
        crate::search_filters::FilterDialog(
            chat_id,
            filters,
            vm,
            palette,
            move || show_filters.set(false),
            move |next, label| {
                show_filters.set(false);
                if filters.sender != next.sender {
                    author_label.set(label);
                }
                if next != filters {
                    requested_index.set(None);
                    selected_idx.set(0);
                    list_state.scroll_to_item(0, 0.0);
                    vm.get()
                        .on_search_filters(chat_id, field.text().trim().to_owned(), next);
                }
            },
        );
    }
    let destination = requested_index
        .get()
        .and_then(|index| hits.get(index).map(|hit| (index, hit.message_id)));
    let jump_page = on_jump.clone();
    LaunchedEffect(destination, async move |_| {
        if let Some((index, message_id)) = destination {
            requested_index.set(None);
            selected_idx.set(index);
            list_state.scroll_to_item(index, 0.0);
            jump_page.call(message_id);
        }
    });

    Column(
        floating_bar(Modifier::empty(), palette).test_tag("in-chat-search-bar"),
        ColumnSpec::new(),
        move || {
            let hits_ctrl = Arc::clone(&hits);
            let jump_ctrl = on_jump.clone();
            let calendar_visible = status_text.is_empty() && !vm.get().is_comment_thread();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(8.0, 6.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if calendar_visible {
                        VectorIconButtonWithModifier(
                            IconKind::Calendar,
                            IconButtonSpec::round(palette.surface, palette.accent_text, 36.0),
                            Modifier::empty().test_tag("search-calendar"),
                            move || vm.get().on_open_history_calendar(),
                        );
                        VectorIconButtonWithModifier(
                            IconKind::Filter,
                            IconButtonSpec::round(palette.surface, palette.accent_text, 36.0),
                            Modifier::empty().test_tag("search-filters"),
                            move || show_filters.set(true),
                        );
                    }
                    let hits_key = Arc::clone(&hits_ctrl);
                    let jump_key = jump_ctrl.clone();
                    StyledTextField(
                        field,
                        InputFieldSpec::single_line("Search"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("in-chat-search-input")
                            .on_preview_key_event(move |event| {
                                if event.type_() != KeyEventType::KeyDown {
                                    return false;
                                }
                                match event.key() {
                                    Key::Escape => {
                                        vm.get().on_close_search(chat_id);
                                        true
                                    }
                                    Key::Enter if !hits_key.is_empty() => {
                                        let idx =
                                            selected_idx.get_non_reactive().min(hits_key.len() - 1);
                                        jump_key.call(hits_key[idx].message_id);
                                        true
                                    }
                                    _ => false,
                                }
                            }),
                        palette,
                    );
                    if hit_count > 0 {
                        let hits_prev = Arc::clone(&hits_ctrl);
                        let jump_prev = jump_ctrl.clone();
                        VectorIconButtonWithModifier(
                            IconKind::OlderMatch,
                            IconButtonSpec::round(palette.surface, palette.accent_text, 36.0),
                            Modifier::empty().test_tag("search-prev"),
                            move || {
                                if cur_idx + 1 == hit_count && has_older {
                                    if !loading {
                                        requested_index.set(Some(hit_count));
                                        vm.get().on_load_older_search_matches(
                                            chat_id,
                                            field.text().trim().to_owned(),
                                        );
                                    }
                                    return;
                                }
                                requested_index.set(None);
                                let next_i = (cur_idx + 1) % hit_count;
                                list_state.scroll_to_item(next_i, 0.0);
                                selected_idx.set(next_i);
                                jump_prev.call(hits_prev[next_i].message_id);
                            },
                        );
                        let hits_next = Arc::clone(&hits_ctrl);
                        let jump_next = jump_ctrl.clone();
                        VectorIconButtonWithModifier(
                            IconKind::NewerMatch,
                            IconButtonSpec::round(palette.surface, palette.accent_text, 36.0),
                            Modifier::empty().test_tag("search-next"),
                            move || {
                                let next_i = if cur_idx == 0 {
                                    hit_count - 1
                                } else {
                                    cur_idx - 1
                                };
                                requested_index.set(None);
                                list_state.scroll_to_item(next_i, 0.0);
                                selected_idx.set(next_i);
                                jump_next.call(hits_next[next_i].message_id);
                            },
                        );
                    }
                    VectorIconButtonWithModifier(
                        IconKind::Close,
                        IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0),
                        Modifier::empty().test_tag("in-chat-search-close"),
                        move || vm.get().on_close_search(chat_id),
                    );
                },
            );

            // Match counts can grow as pages arrive. They should never resize
            // the text field while the user is typing.
            if !status_text.is_empty() {
                let status = status_text.clone();
                let comments = vm.get().is_comment_thread();
                let row = Modifier::empty()
                    .fill_max_width()
                    .height_in(44.0, f32::INFINITY);
                let (label, row) = if comments {
                    ("Comments".to_owned(), row.test_tag("comment-search-status"))
                } else {
                    let label = crate::search_filters::description(filters, author_label.get());
                    let row = row
                        .test_tag("search-filters")
                        .content_description(format!("Search filters, {label}"))
                        .clickable(move |_: Point| show_filters.set(true));
                    (label, row)
                };
                Row(
                    row.padding_symmetric(14.0, 4.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        if !comments {
                            VectorIcon(IconKind::Filter, palette.accent_text, 18.0);
                        }
                        TextWithOptions(
                            label.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(13.0, FontWeight::SEMI_BOLD, palette.accent_text),
                            single_line_options(),
                        );
                        if loading {
                            CircularProgressIndicator(
                                Modifier::empty().size_points(14.0, 14.0),
                                palette.accent,
                                2.0,
                            );
                        }
                        Text(
                            status.clone(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    },
                );
            }
            if hit_count > 0 {
                let hits_list = Arc::clone(&hits);
                let jump_list = on_jump.clone();
                let list_height = (hit_count.min(4) as f32) * SEARCH_ROW_HEIGHT;
                Box(
                    Modifier::empty()
                        .fill_max_width()
                        .weight_with_fill(1.0, false)
                        .height(list_height)
                        .clip_to_bounds(),
                    BoxSpec::new(),
                    move || {
                        let rows = Arc::clone(&hits_list);
                        let jump_row = jump_list.clone();
                        LazyColumn(
                            Modifier::empty().fill_max_size(),
                            list_state,
                            LazyColumnSpec::new(),
                            move |scope| {
                                let keys = Arc::clone(&rows);
                                let items = Arc::clone(&rows);
                                let jump_item = jump_row.clone();
                                scope.items(
                                    LazyItems::new(items.len())
                                        .key(move |i| keys[i].message_id.cast_unsigned())
                                        .content_type(|_| 0),
                                    move |i| {
                                        let hit = &items[i];
                                        let msg_id = hit.message_id;
                                        let is_selected = i == cur_idx;
                                        let sender = hit.sender_name.clone();
                                        let preview = hit.preview.clone();
                                        let time = hit.time_label.clone();
                                        let jump_click = jump_item.clone();
                                        let row = Modifier::empty()
                                            .test_tag(format!("search-hit-{msg_id}"))
                                            .fill_max_width()
                                            .height_in(SEARCH_ROW_HEIGHT, f32::INFINITY)
                                            .padding_symmetric(6.0, 4.0);
                                        let row = if is_selected {
                                            crate::glass::row(row, 18.0, palette.accent_soft)
                                        } else {
                                            row
                                        };
                                        Row(
                                            row.clickable(move |_: Point| {
                                                requested_index.set(None);
                                                selected_idx.set(i);
                                                jump_click.call(msg_id);
                                            })
                                            .padding_symmetric(8.0, 4.0),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpaceBetween,
                                                )
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                let sender_col = sender.clone();
                                                let preview_col = preview.clone();
                                                Column(
                                                    Modifier::empty().weight(1.0),
                                                    ColumnSpec::new(),
                                                    move || {
                                                        TextWithOptions(
                                                            sender_col.clone(),
                                                            Modifier::empty(),
                                                            text_style(
                                                                11.5,
                                                                FontWeight::SEMI_BOLD,
                                                                palette.accent_text,
                                                            ),
                                                            single_line_options(),
                                                        );
                                                        TextWithOptions(
                                                            preview_col.clone(),
                                                            Modifier::empty(),
                                                            text_style(
                                                                12.5,
                                                                FontWeight::NORMAL,
                                                                palette.text_primary,
                                                            ),
                                                            single_line_options(),
                                                        );
                                                    },
                                                );
                                                Text(
                                                    time.clone(),
                                                    Modifier::empty()
                                                        .padding_each(8.0, 0.0, 0.0, 0.0),
                                                    text_style(
                                                        10.5,
                                                        FontWeight::NORMAL,
                                                        palette.text_muted,
                                                    ),
                                                );
                                            },
                                        );
                                    },
                                );
                            },
                        );
                        let scrollable = derivedStateOf(move || {
                            list_state.can_scroll_forward() || list_state.can_scroll_backward()
                        });
                        if scrollable.get() {
                            CrangramVerticalScrollbar(
                                list_state,
                                palette,
                                Modifier::empty()
                                    .align(Alignment::CENTER_END)
                                    .test_tag("search-results-scrollbar"),
                            );
                        }
                    },
                );
            }

            if !loading
                && (has_older || matches!(phase, SearchPhase::Failed | SearchPhase::Offline))
            {
                let caption = match phase {
                    SearchPhase::Offline => "Offline. Retry search",
                    SearchPhase::Failed => "Retry search",
                    _ => "Load older matches",
                };
                PillButton(
                    caption.to_owned(),
                    palette.surface,
                    palette.text_primary,
                    Modifier::empty().test_tag("search-more"),
                    move || {
                        let query = field.text().trim().to_owned();
                        if has_older {
                            requested_index.set(Some(hit_count));
                            vm.get().on_load_older_search_matches(chat_id, query);
                        } else {
                            vm.get().on_retry_search(chat_id);
                        }
                    },
                );
            }
        },
    );
}

#[derive(Clone, PartialEq)]
pub(crate) struct SelectionBarProps {
    pub(crate) selected_count: usize,
    pub(crate) can_copy: bool,
    pub(crate) can_forward: bool,
    pub(crate) can_delete: bool,
    pub(crate) on_copy: Callback,
    pub(crate) on_forward: Callback,
    pub(crate) on_delete: Callback,
    pub(crate) on_cancel: Callback,
}

#[composable]
pub(crate) fn SelectionActionBar(props: SelectionBarProps, palette: CrangramPalette) {
    let insets = cranpose::prelude::window_insets();
    let bottom_pad = insets.safe_area.bottom;
    let count_label = if props.selected_count == 1 {
        "1 selected".to_string()
    } else {
        format!("{} selected", props.selected_count)
    };
    Column(
        floating_bar(
            entering(Modifier::empty(), Entrance::Piece(0)).padding_each(0.0, 3.0, 0.0, bottom_pad),
            palette,
        )
        .test_tag("selection-bar"),
        ColumnSpec::new(),
        move || {
            let label = count_label.clone();
            let on_copy = props.on_copy.clone();
            let on_forward = props.on_forward.clone();
            let on_delete = props.on_delete.clone();
            let on_cancel = props.on_cancel.clone();
            let can_copy = props.can_copy;
            let can_forward = props.can_forward;
            let can_delete = props.can_delete;
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(12.0, 8.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let cancel_cb = on_cancel.clone();
                    VectorIconButton(
                        IconKind::Close,
                        IconButtonSpec::compact(palette.surface, palette.text_secondary, 32.0),
                        move || cancel_cb.call(),
                    );
                    TextWithOptions(
                        label.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    if can_copy {
                        let copy_cb = on_copy.clone();
                        PillButton(
                            "Copy".to_string(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty().test_tag("selection-copy"),
                            move || copy_cb.call(),
                        );
                    }
                    if can_forward {
                        let fwd_cb = on_forward.clone();
                        PillButton(
                            "Forward".to_string(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty().test_tag("selection-forward"),
                            move || fwd_cb.call(),
                        );
                    }
                    if can_delete {
                        let del_cb = on_delete.clone();
                        PillButton(
                            "Delete".to_string(),
                            palette.danger_soft,
                            palette.danger_red,
                            Modifier::empty().test_tag("selection-delete"),
                            move || del_cb.call(),
                        );
                    }
                },
            );
        },
    );
}
