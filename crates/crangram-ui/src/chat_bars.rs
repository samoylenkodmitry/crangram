// Conversation top utility bars: pinned messages banner and in-chat message search bar.

use std::sync::Arc;

use crangram_client::model::{
    ChatId, ForumTopicSummary, InChatSearchState, MessagePinAction, PinnedMessageSummary,
    SearchPhase,
};
use cranpose::{
    LaunchedEffect,
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, Key, KeyEventType, LazyColumn,
        LazyColumnSpec, LazyItems, LazyListScope, LazyRow, LazyRowSpec, LinearArrangement,
        Modifier, PaddingValues, Point, Row, RowSpec, SpanStyle, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, remember, rememberLazyListState,
        rememberMutableStateOf,
    },
    text::{AnnotatedString, FontWeight},
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::{CollectFlow, Handle, snapshotFlow};

use crate::{
    glass::floating_bar,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    motion::{Entrance, entering},
    presentation::{ChatViewModel, search_queries},
    tab_lens::{TabLens, TabRow},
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
    let idx = active_idx.get().min(count.saturating_sub(1));
    let current = pinned[idx].clone();
    let target_id = current.message_id;
    let prefix = "Pinned message";
    let mut header_builder = AnnotatedString::builder().append(prefix);
    if count > 1 {
        let suffix = format!(" {} of {count}", idx + 1);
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
                    .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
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
                    if permissions == PinPermissions::CanUnpin {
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
                },
            );
        },
    );
}

#[composable]
pub(crate) fn InChatSearchBar(
    chat_id: ChatId,
    search: Option<InChatSearchState>,
    on_jump: IdCallback,
    on_close: Callback,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let field = remember(|| TextFieldState::new("")).with(|s| *s);
    let selected_idx = rememberMutableStateOf(|| 0_usize);
    let requested_index = rememberMutableStateOf(|| None::<usize>);
    CollectFlow(
        chat_id,
        search_queries(snapshotFlow(move || field.text())),
        move |query| {
            requested_index.set(None);
            selected_idx.set(0);
            vm.get().on_search_chat_messages(chat_id, query);
        },
    );

    let query = field.text();
    let trimmed = query.trim();
    let current = search
        .as_ref()
        .filter(|s| !trimmed.is_empty() && s.query == trimmed);
    let phase = current.map_or(SearchPhase::Loading, |s| s.phase);
    let loading = current.is_some() && phase == SearchPhase::Loading;
    let has_older = current.is_some_and(|s| s.next_offset.is_some());
    let hits = current.map_or_else(Arc::default, |s| Arc::clone(&s.hits));
    let total_count = current.map_or(0, |s| s.total_count);
    let hit_count = hits.len();
    let cur_idx = selected_idx.get().min(hit_count.saturating_sub(1));
    let status_text = if trimmed.is_empty() {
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
            let close_ctrl = on_close.clone();
            let status_row = status_text.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(12.0, 6.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Search, palette.text_muted, 16.0);
                    let close_key = close_ctrl.clone();
                    let hits_key = Arc::clone(&hits_ctrl);
                    let jump_key = jump_ctrl.clone();
                    StyledTextField(
                        field,
                        InputFieldSpec::single_line("Search in this chat…"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("in-chat-search-input")
                            .on_preview_key_event(move |event| {
                                if event.type_() != KeyEventType::KeyDown {
                                    return false;
                                }
                                match event.key() {
                                    Key::Escape => {
                                        vm.get().on_search_chat_messages(chat_id, String::new());
                                        close_key.call();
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
                    if loading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                    }
                    if !status_row.is_empty() {
                        Text(
                            status_row.clone(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    }
                    if hit_count > 0 {
                        let hits_prev = Arc::clone(&hits_ctrl);
                        let jump_prev = jump_ctrl.clone();
                        PillButton(
                            "Prev".to_string(),
                            palette.surface,
                            palette.text_primary,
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
                        PillButton(
                            "Next".to_string(),
                            palette.surface,
                            palette.text_primary,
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
                    let close_btn = close_ctrl.clone();
                    Box(
                        Modifier::empty().test_tag("in-chat-search-close"),
                        BoxSpec::new(),
                        move || {
                            let close_click = close_btn.clone();
                            VectorIconButton(
                                IconKind::Close,
                                IconButtonSpec::compact(
                                    palette.surface,
                                    palette.text_secondary,
                                    30.0,
                                ),
                                move || {
                                    vm.get().on_search_chat_messages(chat_id, String::new());
                                    close_click.call();
                                },
                            );
                        },
                    );
                },
            );

            if hit_count > 0 {
                let hits_list = Arc::clone(&hits);
                let jump_list = on_jump.clone();
                let list_height = ((hit_count.min(4) as f32) * 44.0).clamp(44.0, 176.0);
                Box(
                    Modifier::empty()
                        .fill_max_width()
                        .height(list_height)
                        .background(palette.window_bg)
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
                                        Row(
                                            Modifier::empty()
                                                .test_tag(format!("search-hit-{msg_id}"))
                                                .fill_max_width()
                                                .background(if is_selected {
                                                    palette.accent_soft
                                                } else {
                                                    palette.sidebar_bg
                                                })
                                                .clickable(move |_: Point| {
                                                    requested_index.set(None);
                                                    selected_idx.set(i);
                                                    jump_click.call(msg_id);
                                                })
                                                .padding_symmetric(14.0, 6.0),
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
                        CrangramVerticalScrollbar(
                            list_state,
                            palette,
                            Modifier::empty().align(Alignment::CENTER_END),
                        );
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
                            vm.get().on_search_chat_messages(chat_id, query);
                        }
                    },
                );
            }

            Box(
                Modifier::empty()
                    .fill_max_width()
                    .height(1.0)
                    .background(palette.divider),
                BoxSpec::new(),
                || {},
            );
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

#[composable]
pub(crate) fn ForumTopicsStrip(
    chat_id: ChatId,
    topics: Arc<[ForumTopicSummary]>,
    active_topic_id: Option<i32>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if topics.is_empty() {
        return;
    }
    let list_state = rememberLazyListState();
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("forum-topics-strip"),
        ColumnSpec::new(),
        move || {
            const START: f32 = 10.0;
            const HEIGHT: f32 = 36.0;
            let selected = match active_topic_id {
                None => Some(0),
                Some(id) => topics
                    .iter()
                    .position(|topic| topic.id == id)
                    .map(|at| at + 1),
            };
            let items = Arc::clone(&topics);
            let strip = Modifier::empty().fill_max_width().padding_vertical(6.0);
            Box(strip, BoxSpec::new(), move || {
                let items = Arc::clone(&items);
                LazyRow(
                    Modifier::empty().fill_max_width(),
                    list_state,
                    LazyRowSpec::new()
                        .content_padding(PaddingValues::symmetric(START, 0.0))
                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                    move |scope| {
                        let count = items.len() + 1;
                        let keys = Arc::clone(&items);
                        let list = Arc::clone(&items);
                        scope.items(
                            LazyItems::new(count)
                                .key(move |idx| {
                                    if idx == 0 {
                                        0_u64
                                    } else {
                                        u64::from(keys[idx - 1].id.cast_unsigned())
                                            .saturating_add(1)
                                    }
                                })
                                .content_type(|_| 0),
                            move |idx| {
                                if idx == 0 {
                                    let selected = active_topic_id.is_none();
                                    let base = Modifier::empty()
                                        .height(HEIGHT)
                                        .test_tag("forum-topic-all");
                                    let pill_mod = if selected {
                                        base
                                    } else {
                                        crate::glass::panel(base, 18.0, palette.surface)
                                    };
                                    Box(
                                        pill_mod
                                            .clickable(move |_: Point| {
                                                vm.get().on_select_forum_topic(chat_id, None);
                                            })
                                            .padding_symmetric(14.0, 6.0),
                                        BoxSpec::new().content_alignment(Alignment::CENTER),
                                        move || {
                                            TextWithOptions(
                                                "All topics",
                                                Modifier::empty(),
                                                text_style(
                                                    13.0,
                                                    FontWeight::SEMI_BOLD,
                                                    if selected {
                                                        palette.text_on_accent
                                                    } else {
                                                        palette.text_primary
                                                    },
                                                ),
                                                single_line_options(),
                                            );
                                        },
                                    );
                                } else {
                                    let topic = &list[idx - 1];
                                    let tid = topic.id;
                                    let selected = active_topic_id == Some(tid);
                                    let title = topic.title.clone();
                                    let unread = topic.unread_count;
                                    let base = Modifier::empty()
                                        .height(HEIGHT)
                                        .test_tag(format!("forum-topic-{tid}"));
                                    let pill_mod = if selected {
                                        base
                                    } else {
                                        crate::glass::panel(base, 18.0, palette.surface)
                                    };
                                    Row(
                                        pill_mod
                                            .clickable(move |_: Point| {
                                                vm.get().on_select_forum_topic(chat_id, Some(tid));
                                            })
                                            .padding_symmetric(13.0, 6.0),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                6.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            TextWithOptions(
                                                title.clone(),
                                                Modifier::empty(),
                                                text_style(
                                                    13.0,
                                                    FontWeight::SEMI_BOLD,
                                                    if selected {
                                                        palette.text_on_accent
                                                    } else {
                                                        palette.text_primary
                                                    },
                                                ),
                                                single_line_options(),
                                            );
                                            if unread > 0 {
                                                Box(
                                                    Modifier::empty()
                                                        .background(if selected {
                                                            Color::from_rgba_u8(255, 255, 255, 68)
                                                        } else {
                                                            Color::from_rgba_u8(168, 210, 245, 58)
                                                        })
                                                        .rounded_corners(9.0)
                                                        .padding_symmetric(6.0, 1.5),
                                                    BoxSpec::new()
                                                        .content_alignment(Alignment::CENTER),
                                                    move || {
                                                        Text(
                                                            crate::widgets::format_compact_u32(
                                                                unread,
                                                            ),
                                                            Modifier::empty(),
                                                            text_style(
                                                                11.0,
                                                                FontWeight::BOLD,
                                                                palette.text_primary,
                                                            ),
                                                        );
                                                    },
                                                );
                                            }
                                        },
                                    );
                                }
                            },
                        );
                    },
                );
                if let Some(selected) = selected {
                    TabLens(
                        TabRow {
                            tabs: list_state,
                            start: START,
                            height: HEIGHT,
                        },
                        selected,
                        palette,
                    );
                }
            });
        },
    );
}
