// Dialog list sidebar with debounced search, folder tabs, quick actions, and new-chat picker.

use std::{cell::Cell, collections::BTreeSet, rc::Rc, sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope};
use crangram_client::model::{
    ChatId, ConnectionStatus, ContactSummary, CreateChatKind, DialogSummary, FolderTab, SearchPhase,
};
use cranpose::{
    LaunchedEffect, MutableState, SaveableStorage, Saver, delay,
    liquid::{LiquidModifierExt, LiquidScrollEdge, LiquidShape},
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, DragAndDropTarget, DragHover,
        DroppedData, Key, KeyEventType, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LazyRow, LazyRowSpec, LinearArrangement, Modifier, PaddingValues, Point, PointerButton,
        PointerEventKind, RoundedCornerShape, Row, RowSpec, ScrollState, Text, TextFieldState,
        TextWithOptions, UnhandledKeyEvents, VerticalAlignment, composable, key,
        local_focus_manager, remember, rememberLazyListState, rememberMutableStateOf,
        window_insets,
    },
    rememberSaveable,
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec, FlowRow, FlowSpec},
};
use cranpose_animation::animateColorAsState;
use cranpose_coroflow::{
    CollectFlow, Handle, StateFlowCollect, rememberCoroutineScope, snapshotFlow, viewModel,
};

use crate::{
    data::AppServices,
    drop_handler::{dropped_text_payload, send_dropped_items},
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    message_view::MessagePaneDrop,
    motion::{
        CountBadge, Entrance, RowOrder, TypingDots, colour_shift, entering, gliding,
        rememberPresence, rememberTouch,
    },
    presentation::{AppMessages, DialogListViewModel, NewChatStart, NewChatViewModel, SearchLink},
    tab_lens::{TabLens, TabRow},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, ConnectionDot, CrangramVerticalScrollbar, FocusRef,
        GlassHairline, InputFieldSpec, PillButton, StyledSearchField, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

const FIRST_SCREEN: usize = 14;
const INTRO: Duration = Duration::from_millis(400);
const ROW_RADIUS: f32 = 18.0;
// A list scrolled further than this holds its rows.
const HELD_AFTER: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SidebarEdgeMode {
    Split,
    FullScreen,
}

#[composable]
pub(crate) fn DialogListPane(
    services: Handle<AppServices>,
    messages: Handle<AppMessages>,
    drop: MessagePaneDrop,
    pending_search: MutableState<Option<String>>,
    edge_mode: SidebarEdgeMode,
    modifier: Modifier,
    palette: CrangramPalette,
) {
    let vm = viewModel((), move |scope| {
        DialogListViewModel::new(scope, services.get().telegram.clone(), messages.get())
    });
    let drop_scope = rememberCoroutineScope();
    let state = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let quick_action_dialog = rememberMutableStateOf(|| None::<DialogSummary>);
    let search_state = remember(|| TextFieldState::new(vm.get().query())).with(|s| *s);
    let search_focus = remember(FocusRef::new).with(Clone::clone);

    CollectFlow((), snapshotFlow(move || search_state.text()), move |text| {
        vm.get().on_query_changed(text);
    });

    let pending_req = pending_search.get();
    let sf_effect = search_focus.clone();
    CollectFlow(
        pending_req.clone(),
        coroflow::flow(async move |emitter| {
            if let Some(req) = pending_req {
                emitter.emit(req).await;
            }
        }),
        move |req| {
            if !req.is_empty() {
                search_state.edit(|buf| {
                    buf.clear();
                    buf.insert(&req);
                    buf.place_cursor_at_end();
                });
                vm.get().on_query_changed(req);
            }
            sf_effect.request_focus();
            pending_search.set(None);
        },
    );

    UnhandledKeyEvents(move |event| {
        if event.type_() == KeyEventType::KeyDown
            && event.key() == Key::Escape
            && !search_state.with_text(str::is_empty)
        {
            search_state.edit(|buf| buf.clear());
            vm.get().on_query_changed(String::new());
            return true;
        }
        false
    });

    // The rows of the first screen come in one after another, once for each start of the app.
    let introduced = rememberSaveable(
        "introduced",
        SaveableStorage::InMemory,
        Saver::of_display(),
        || false,
    );
    let has_rows = !state.visible_dialogs.is_empty();
    LaunchedEffect(has_rows, async move |_| {
        if has_rows {
            delay(INTRO).await;
            introduced.set(true);
        }
    });

    let folder_list_state = rememberLazyListState();
    let dialog_list_state = rememberLazyListState();
    let insets = window_insets();
    let bottom_pad = match edge_mode {
        SidebarEdgeMode::Split => insets.safe_area.bottom,
        SidebarEdgeMode::FullScreen => insets.safe_area.bottom.max(insets.ime.bottom),
    };

    let showing_search = state.showing_search;
    let link = state.link;
    let can_submit = link.as_ref().is_some_and(|link| link.can_open);
    let search_phase = state.search_phase;
    let active_chat = state.active_chat;
    let active_folder_id = state.active_folder_id;
    let folders = state.folders;
    let visible_dialogs = state.visible_dialogs;
    let connection = state.connection;
    let has_more_dialogs = state.has_more_dialogs;
    let dialogs_loading = state.dialogs_loading;

    let archived_tab = if active_folder_id == 0 && !showing_search {
        folders.iter().find(|f| f.id == 1).cloned()
    } else {
        None
    };
    let total_rows = visible_dialogs.len();
    let last_dialog_page = rememberMutableStateOf(|| None::<(i32, usize)>);
    CollectFlow(
        (
            active_folder_id,
            has_more_dialogs,
            dialogs_loading,
            total_rows,
        ),
        snapshotFlow(move || {
            dialog_list_state
                .with_layout_info(|info| info.visible_items_info.last().map(|item| item.index))
                .flatten()
        })
        .distinct_until_changed(),
        move |last_vis| {
            if !has_more_dialogs || dialogs_loading {
                return;
            }
            let near_end = match last_vis {
                Some(idx) => idx.saturating_add(10) >= total_rows,
                None => total_rows < 16,
            };
            let key = (active_folder_id, total_rows);
            if near_end && last_dialog_page.get_non_reactive() != Some(key) {
                last_dialog_page.set(Some(key));
                vm.get().on_load_more_dialogs();
            }
        },
    );

    let focus_manager = local_focus_manager().current();
    let mut prev_dialog_scroll: Option<(usize, i32)> = None;
    CollectFlow(
        (),
        snapshotFlow(move || {
            (
                dialog_list_state.first_visible_item_index(),
                dialog_list_state.first_visible_item_scroll_offset().round() as i32,
            )
        })
        .distinct_until_changed(),
        move |pos| {
            if let Some((prev_idx, prev_off)) = prev_dialog_scroll.replace(pos)
                && (prev_idx != pos.0 || (prev_off - pos.1).abs() >= 6)
            {
                let _ = focus_manager.clear_focus();
            }
        },
    );

    let top_overlay_size = rememberMutableStateOf(|| cranpose::prelude::Size::ZERO);
    let top_inset = insets.safe_area.top;
    let has_folder_tabs = !folders.is_empty() && !showing_search;
    let has_retry_banner =
        showing_search && matches!(search_phase, SearchPhase::Offline | SearchPhase::Failed);
    let has_archived_banner = active_folder_id == 1 && !showing_search;
    let top_chrome_h = top_overlay_size.get().height.max(top_inset);

    // A list keeps its first row in place when the order changes. At the top the reader wants to
    // see what came first instead, so the list stays at its start.
    let at_top = dialog_list_state
        .with_layout_info_non_reactive(|info| {
            info.visible_items_info
                .first()
                .is_none_or(|row| row.index == 0 && row.offset > -HELD_AFTER)
        })
        .unwrap_or(true);
    let order = if at_top {
        RowOrder::Moves
    } else {
        RowOrder::Held
    };
    let first_row = visible_dialogs.first().map(|dialog| dialog.id);
    let last_first_row = remember(|| Cell::new(first_row));
    if last_first_row.with(|last| last.replace(first_row)) != first_row && at_top {
        dialog_list_state.scroll_to_item(0, 0.0);
    }

    let returned = remember(|| introduced.get_non_reactive()).with(|returned| *returned);
    let modifier = if returned && edge_mode == SidebarEdgeMode::FullScreen {
        entering(modifier, Entrance::Back)
    } else {
        modifier
    };
    Box(modifier.fill_max_height(), BoxSpec::new(), move || {
        let rows = Arc::clone(&visible_dialogs);
        let archived_row = archived_tab.clone();
        let show_footer = dialogs_loading;
        let conn_empty = connection.clone();
        if let Some(link) = link.clone() {
            Box(
                Modifier::empty().fill_max_size().padding_each(
                    12.0,
                    top_chrome_h,
                    12.0,
                    bottom_pad,
                ),
                BoxSpec::new(),
                move || SearchLinkRow(link.clone(), palette, vm),
            );
        } else if rows.is_empty() && archived_row.is_none() {
            Column(
                Modifier::empty()
                    .fill_max_size()
                    .padding_each(0.0, top_chrome_h, 0.0, bottom_pad),
                ColumnSpec::new(),
                move || {
                    EmptyDialogsState(showing_search.then_some(search_phase), &conn_empty, palette);
                },
            );
        } else {
            Box(
                Modifier::empty()
                    .fill_max_size()
                    .padding_each(8.0, 0.0, 8.0, 0.0),
                BoxSpec::new(),
                move || {
                    let rows_list = Arc::clone(&rows);
                    let archived_hdr = archived_row.clone();
                    Box(
                        glass_modal_modifier(
                            Modifier::empty().fill_max_size().padding_each(
                                0.0,
                                top_chrome_h + 2.0,
                                0.0,
                                bottom_pad + 8.0,
                            ),
                            26.0,
                            palette,
                        )
                        .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let rows_list = Arc::clone(&rows_list);
                            let archived_hdr = archived_hdr.clone();
                            LazyColumn(
                                Modifier::empty().fill_max_size(),
                                dialog_list_state,
                                LazyColumnSpec::new()
                                    .content_padding(PaddingValues::symmetric(0.0, 6.0)),
                                move |scope| {
                                    let has_archived_banner = archived_hdr.is_some();
                                    let offset = usize::from(has_archived_banner);
                                    let count = rows_list.len();
                                    let total = offset + count + usize::from(show_footer);
                                    let rows_key = Arc::clone(&rows_list);
                                    let rows_content = Arc::clone(&rows_list);
                                    let archived_item = archived_hdr.clone();
                                    scope.items(
                                        LazyItems::new(total)
                                            .key(move |idx| {
                                                if has_archived_banner && idx == 0 {
                                                    3
                                                } else if idx == offset + count {
                                                    1
                                                } else {
                                                    let raw = rows_key[idx - offset]
                                                        .id
                                                        .stable_key()
                                                        .cast_unsigned();
                                                    (raw & ((1_u64 << 60) - 1)) << 2 | 2
                                                }
                                            })
                                            .content_type(move |idx| {
                                                if has_archived_banner && idx == 0 {
                                                    2
                                                } else {
                                                    u64::from(idx == offset + count)
                                                }
                                            }),
                                        move |idx| {
                                            if has_archived_banner && idx == 0 {
                                                if let Some(tab) = archived_item.clone() {
                                                    ArchivedChatsRow(tab, palette, vm);
                                                }
                                                return;
                                            }
                                            if idx == offset + count {
                                                LoadMoreDialogsFooter(palette);
                                                return;
                                            }
                                            let item = rows_content[idx - offset].clone();
                                            key(item.id, || {
                                                let item_menu = item.clone();
                                                let selected = active_chat == Some(item.id);
                                                let entrance = (!introduced.get_non_reactive()
                                                    && idx < FIRST_SCREEN)
                                                    .then_some(Entrance::Row(idx as u8));
                                                DialogRow(
                                                    item,
                                                    DialogRowContext {
                                                        index: idx,
                                                        order,
                                                        entrance,
                                                        selected,
                                                        palette,
                                                        drop,
                                                        drop_scope,
                                                        vm,
                                                    },
                                                    move |chat_id| vm.get().on_open_chat(chat_id),
                                                    move || {
                                                        quick_action_dialog
                                                            .set(Some(item_menu.clone()));
                                                    },
                                                );
                                            });
                                            if idx + 1 < offset + count {
                                                GlassHairline(palette, 68.0, 14.0);
                                            }
                                        },
                                    );
                                },
                            );
                            CrangramVerticalScrollbar(
                                dialog_list_state,
                                palette,
                                Modifier::empty().align(Alignment::CENTER_END),
                            );
                        },
                    );
                },
            );
        }

        crate::glass::ScrollEdgeOverlay(LiquidScrollEdge::Top, top_chrome_h + 14.0);
        if bottom_pad > 0.0 {
            crate::glass::ScrollEdgeOverlay(LiquidScrollEdge::Bottom, bottom_pad + 20.0);
        }

        let folders_top = Arc::clone(&folders);
        let conn_top = connection.clone();
        let search_focus_top = search_focus.clone();
        Column(
            Modifier::empty()
                .fill_max_width()
                .align(Alignment::TOP_CENTER)
                .report_size_state(top_overlay_size)
                .padding_each(0.0, top_inset, 0.0, 0.0),
            ColumnSpec::new(),
            move || {
                DialogListHeader(conn_top.clone(), palette, vm);
                SearchBar(
                    search_state,
                    search_focus_top.clone(),
                    palette,
                    vm,
                    can_submit,
                );
                if has_retry_banner {
                    RetryDirectorySearch(palette, move || vm.get().on_retry_search());
                }
                if has_folder_tabs {
                    FolderTabsRow(
                        Arc::clone(&folders_top),
                        active_folder_id,
                        folder_list_state,
                        palette,
                        vm,
                    );
                }
                if has_archived_banner {
                    ArchivedFolderBanner(palette, vm);
                }
            },
        );
    });

    if let Some(target) = quick_action_dialog.get() {
        DialogQuickActionsModal(
            target,
            palette,
            Callback::new(move || quick_action_dialog.set(None)),
            vm,
        );
    }
}

#[composable]
fn DialogListHeader(
    connection: ConnectionStatus,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(8.0, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let conn = connection.clone();
            Box(
                Modifier::empty().test_tag("open-settings-btn"),
                BoxSpec::new(),
                move || {
                    VectorIconButton(
                        IconKind::Menu,
                        IconButtonSpec::round(palette.surface, palette.text_primary, 42.0),
                        move || vm.get().on_open_settings(),
                    );
                },
            );
            Row(
                Modifier::empty().weight(1.0).padding_horizontal(4.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::Center)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    TextWithOptions(
                        "CranGram",
                        Modifier::empty(),
                        text_style(21.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    if conn != ConnectionStatus::Connected {
                        ConnectionDot(conn.clone(), palette);
                    }
                    VectorIconButton(
                        IconKind::Lock,
                        IconButtonSpec::round(Color::TRANSPARENT, palette.text_primary, 30.0),
                        move || vm.get().on_open_new_chat(true),
                    );
                },
            );
            Box(
                Modifier::empty().test_tag("open-new-chat-btn"),
                BoxSpec::new(),
                move || {
                    VectorIconButton(
                        IconKind::Compose,
                        IconButtonSpec::round(palette.accent_soft, palette.text_primary, 42.0),
                        move || vm.get().on_open_new_chat(false),
                    );
                },
            );
        },
    );
}

#[composable]
fn SearchBar(
    state: TextFieldState,
    focus: FocusRef,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
    can_submit: bool,
) {
    let on_clear = Callback::new(move || {
        state.edit(|buf| buf.clear());
        vm.get().on_query_changed(String::new());
    });
    Box(
        Modifier::empty()
            .fill_max_width()
            .padding_each(12.0, 2.0, 12.0, 8.0),
        BoxSpec::new(),
        move || {
            StyledSearchField(
                state,
                "Search chats".to_string(),
                Some(focus.clone()),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("dialog-search-input"),
                palette,
                Some(on_clear.clone()),
                can_submit.then(|| Callback::new(move || vm.get().on_open_search_link())),
            );
        },
    );
}

#[composable]
fn SearchLinkRow(link: SearchLink, palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    let modifier = crate::glass::panel(Modifier::empty().fill_max_width(), 22.0, palette.surface)
        .test_tag("search-link")
        .content_description(format!("{} {}", link.title, link.detail));
    let modifier = if link.can_open {
        modifier.clickable(move |_: Point| vm.get().on_open_search_link())
    } else {
        modifier
    };
    Row(
        modifier.padding_symmetric(14.0, 12.0),
        RowSpec::new()
            .vertical_alignment(VerticalAlignment::CenterVertically)
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            if link.can_open {
                VectorIcon(IconKind::Forward, palette.accent_text, 18.0);
            }
            let detail = link.detail.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new(),
                move || {
                    Text(
                        link.title,
                        Modifier::empty(),
                        text_style(15.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                    Text(
                        detail.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            if link.can_open {
                VectorIcon(IconKind::ChevronRight, palette.text_secondary, 16.0);
            }
        },
    );
}

#[composable]
fn FolderTabsRow(
    folders: Arc<[FolderTab]>,
    active_id: i32,
    list_state: cranpose::prelude::LazyListState,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    const START: f32 = 10.0;
    const HEIGHT: f32 = 34.0;
    let selected = folders.iter().position(|tab| tab.id == active_id);
    Box(
        Modifier::empty()
            .fill_max_width()
            .clip_to_bounds()
            .padding_each(0.0, 0.0, 0.0, 8.0),
        BoxSpec::new(),
        move || {
            let folders = Arc::clone(&folders);
            LazyRow(
                Modifier::empty().fill_max_width(),
                list_state,
                LazyRowSpec::new()
                    .content_padding(PaddingValues::symmetric(START, 0.0))
                    .horizontal_arrangement(LinearArrangement::SpacedBy(1.0)),
                move |scope| {
                    let keys = Arc::clone(&folders);
                    let tabs = Arc::clone(&folders);
                    scope.items(
                        LazyItems::new(folders.len())
                            .key(move |idx| u64::from(keys[idx].id.cast_unsigned())),
                        move |idx| {
                            let tab = tabs[idx].clone();
                            let id = tab.id;
                            let modifier = Modifier::empty().height(HEIGHT);
                            FolderTabLabel(tab, id == active_id, modifier, palette, move || {
                                vm.get().on_select_folder(id);
                            });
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
        },
    );
}

#[composable]
fn FolderTabLabel(
    tab: FolderTab,
    active: bool,
    modifier: Modifier,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let ink = animateColorAsState(
        if active {
            palette.text_on_accent
        } else {
            palette.text_primary
        },
        colour_shift(),
        "tab ink",
    )
    .get();
    let light = Color(ink.0, ink.1, ink.2, 0.12);
    Row(
        touch
            .clickable(touch.wash(modifier, 17.0, light), move |_: Point| {
                on_click();
            })
            .padding_symmetric(11.0, 0.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            TextWithOptions(
                tab.title.clone(),
                touch.lift(Modifier::empty(), 0.07),
                text_style(
                    13.0,
                    if active {
                        FontWeight::SEMI_BOLD
                    } else {
                        FontWeight::MEDIUM
                    },
                    ink,
                ),
                single_line_options(),
            );
            if tab.unread_count > 0 && active {
                CountBadge(
                    tab.unread_count,
                    Color::from_rgba_u8(255, 255, 255, 64),
                    palette.text_on_accent,
                );
            }
        },
    );
}

#[composable]
fn ArchivedChatsRow(tab: FolderTab, palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    let unread = tab.unread_count;
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(6.0, 2.0)
            .glass_effect(
                crate::glass::material()
                    .shape(LiquidShape::RoundedRect(14.0))
                    .tint(Color(
                        palette.surface.0,
                        palette.surface.1,
                        palette.surface.2,
                        0.72,
                    )),
            )
            .test_tag("archived-chats-banner")
            .clickable(move |_: Point| vm.get().on_select_folder(1))
            .padding_symmetric(10.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty()
                    .size_points(40.0, 40.0)
                    .background(palette.badge_muted)
                    .rounded_corners(20.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    VectorIcon(IconKind::Archive, palette.text_on_accent, 18.0);
                },
            );
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        "Archived Chats",
                        Modifier::empty(),
                        text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        "Tap to open grouped archived chats",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            CountBadge(unread, palette.badge_muted, palette.text_on_accent);
        },
    );
}

#[composable]
fn ArchivedFolderBanner(palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Archive, palette.accent_text, 15.0);
                    Text(
                        "Archived Chats",
                        Modifier::empty(),
                        text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                },
            );
            PillButton(
                "All Chats".to_string(),
                palette.surface,
                palette.accent_text,
                Modifier::empty().test_tag("archived-back-all"),
                move || vm.get().on_select_folder(0),
            );
        },
    );
}

#[composable]
fn RetryDirectorySearch(palette: CrangramPalette, retry: impl Fn() + 'static) {
    PillButton(
        "Retry global search".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty().test_tag("retry-global-search"),
        retry,
    );
}

#[composable]
fn EmptyDialogsState(
    search: Option<SearchPhase>,
    connection: &ConnectionStatus,
    palette: CrangramPalette,
) {
    let searching = search.is_some();
    let busy_label = match connection {
        ConnectionStatus::Connecting if !searching => Some("Connecting…"),
        ConnectionStatus::Syncing if !searching => Some("Syncing chats…"),
        _ => None,
    };
    let message = if let Some(phase) = search {
        match phase {
            SearchPhase::Loading => "Searching…",
            SearchPhase::Offline => "Offline. No matching chats on this device.",
            SearchPhase::Failed => "Global search failed.",
            SearchPhase::Ready => "No matching chats found",
        }
    } else if let Some(lbl) = busy_label {
        lbl
    } else {
        "No chats yet. Start a new chat above."
    };
    Box(
        Modifier::empty().fill_max_width().weight(1.0).padding(24.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Column(
                Modifier::empty(),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(10.0))
                    .horizontal_alignment(
                        cranpose::prelude::HorizontalAlignment::CenterHorizontally,
                    ),
                move || {
                    if busy_label.is_some() {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(24.0, 24.0),
                            palette.accent,
                            2.5,
                        );
                    }
                    Text(
                        message,
                        Modifier::empty(),
                        text_style(13.5, FontWeight::NORMAL, palette.text_muted),
                    );
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
struct DialogRowContext {
    index: usize,
    order: RowOrder,
    entrance: Option<Entrance>,
    selected: bool,
    palette: CrangramPalette,
    drop: MessagePaneDrop,
    drop_scope: Handle<MainScope>,
    vm: Handle<DialogListViewModel>,
}

#[composable]
fn DialogRow(
    dialog: DialogSummary,
    ctx: DialogRowContext,
    on_click: impl Fn(ChatId) + 'static,
    on_menu: impl Fn() + 'static,
) {
    let chat_id = dialog.id;
    let selected = ctx.selected;
    let palette = ctx.palette;
    let drag_hovered = rememberMutableStateOf(|| false);
    let is_drop_hover = drag_hovered.get();
    let touch = rememberTouch();
    let presence = rememberPresence(selected || is_drop_hover);
    let bg = if is_drop_hover {
        palette.accent_soft
    } else {
        palette.selected_chat
    };
    let ring_color = if is_drop_hover {
        palette.accent_soft
    } else if selected {
        palette.selected_chat
    } else {
        palette.sidebar_bg
    };
    let title_color = if is_drop_hover {
        palette.text_primary
    } else if selected {
        palette.text_on_accent
    } else {
        palette.text_primary
    };
    let sub_color = if is_drop_hover {
        palette.text_secondary
    } else if selected {
        Color::from_rgba_u8(255, 255, 255, 224)
    } else {
        palette.text_secondary
    };
    let meta_color = if is_drop_hover {
        palette.accent_text
    } else if selected {
        Color::from_rgba_u8(255, 255, 255, 212)
    } else {
        palette.text_muted
    };
    let secret_icon_color = if selected && !is_drop_hover {
        palette.text_on_accent
    } else {
        palette.secret_text
    };
    let draft_prefix_color = if selected && !is_drop_hover {
        palette.text_on_accent
    } else {
        palette.danger_red
    };
    let menu_cb = Rc::new(on_menu);
    let menu_secondary = Rc::clone(&menu_cb);
    let place = gliding(Modifier::empty(), ctx.index, ctx.order);
    let entrance = remember(|| ctx.entrance).with(|entrance| *entrance);
    let place = match entrance {
        Some(entrance) => entering(place, entrance),
        None => place,
    };
    let light = if palette.is_dark {
        Color::from_rgba_u8(150, 214, 255, 42)
    } else {
        Color::from_rgba_u8(0, 120, 212, 34)
    };
    let mut row_modifier = touch
        .wash(
            crate::glass::selection(
                place.fill_max_width().padding_symmetric(4.0, 1.0),
                ROW_RADIUS,
                bg,
                presence,
            ),
            ROW_RADIUS,
            light,
        )
        .pointer_input(chat_id, move |scope| {
            let menu = Rc::clone(&menu_secondary);
            async move {
                scope
                    .await_pointer_event_scope(|await_scope| async move {
                        loop {
                            let ev = await_scope.await_pointer_event().await;
                            if ev.kind == PointerEventKind::Down
                                && ev.buttons.contains(PointerButton::Secondary)
                            {
                                menu();
                            }
                        }
                    })
                    .await;
            }
        });
    if is_drop_hover {
        row_modifier =
            row_modifier.border(1.5, palette.accent, RoundedCornerShape::uniform(ROW_RADIUS));
    }
    if dialog.can_post {
        let vm = ctx.vm;
        let drop = ctx.drop;
        let drop_scope = ctx.drop_scope;
        let target = DragAndDropTarget::new()
            .on_entered(move |payload| {
                if payload.downcast_ref::<DragHover>().is_some() {
                    drag_hovered.set(true);
                }
            })
            .on_exited(move |_| {
                drag_hovered.set(false);
            })
            .on_drop(move |payload, _| {
                drag_hovered.set(false);
                let Some(dropped) = payload.downcast_ref::<DroppedData>() else {
                    return false;
                };
                drop.gate.get().mark_handled();
                vm.get().on_open_chat(chat_id);
                if !dropped.items.is_empty() {
                    send_dropped_items(
                        drop_scope,
                        chat_id,
                        dropped.items.clone(),
                        move |chat, name, mime, bytes| {
                            vm.get().on_send_attachment(chat, name, mime, bytes);
                        },
                    );
                } else if let Some(text) = dropped_text_payload(dropped) {
                    drop.pending_text.set(Some((chat_id, text)));
                }
                true
            });
        row_modifier = row_modifier.drag_and_drop_target(target);
    }
    Row(
        touch
            .clickable(row_modifier, move |_: Point| on_click(chat_id))
            .padding_each(12.0, 9.0, 12.0, 9.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let dlg = dialog.clone();
            Avatar(
                dlg.title.clone(),
                AvatarSpec {
                    color_index: dlg.avatar_color,
                    size: 46.0,
                    online: dlg.online,
                    is_secret: dlg.is_secret,
                    ring_color,
                    cache_key: Some(format!("avatar-chat-{}", dlg.id.stable_key())),
                    image_bytes: dlg.avatar_bytes.clone(),
                },
                palette,
            );
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    let dlg_top = dlg.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            if dlg_top.is_secret {
                                VectorIcon(IconKind::Lock, secret_icon_color, 12.0);
                            }
                            TextWithOptions(
                                dlg_top.title.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(15.5, FontWeight::SEMI_BOLD, title_color),
                                single_line_options(),
                            );
                            if dlg_top.muted {
                                VectorIcon(IconKind::Muted, meta_color, 12.0);
                            }
                            if dlg_top.pinned {
                                VectorIcon(IconKind::Pin, meta_color, 12.0);
                            }
                            Text(
                                dlg_top.time_label.clone(),
                                Modifier::empty(),
                                text_style(11.5, FontWeight::NORMAL, meta_color),
                            );
                        },
                    );
                    let dlg_bot = dlg.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let draft_text = dlg_bot
                                .draft
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty());
                            if let Some(activity) = &dlg_bot.activity_label {
                                let ink = if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.accent_text
                                };
                                TypingDots(ink);
                                TextWithOptions(
                                    activity.clone(),
                                    Modifier::empty().weight(1.0),
                                    text_style(13.0, FontWeight::MEDIUM, ink),
                                    single_line_options(),
                                );
                            } else if let Some(draft) = draft_text {
                                let draft_owned = draft.to_string();
                                Row(
                                    Modifier::empty().weight(1.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        Text(
                                            "Draft:",
                                            Modifier::empty(),
                                            text_style(
                                                13.0,
                                                FontWeight::SEMI_BOLD,
                                                draft_prefix_color,
                                            ),
                                        );
                                        TextWithOptions(
                                            draft_owned.clone(),
                                            Modifier::empty().weight(1.0),
                                            text_style(14.0, FontWeight::NORMAL, sub_color),
                                            single_line_options(),
                                        );
                                    },
                                );
                            } else {
                                TextWithOptions(
                                    dlg_bot.preview.clone(),
                                    Modifier::empty().weight(1.0),
                                    text_style(14.0, FontWeight::NORMAL, sub_color),
                                    single_line_options(),
                                );
                            }
                            let badge_bg = if selected {
                                palette.text_on_accent
                            } else if dlg_bot.muted {
                                palette.badge_muted
                            } else {
                                palette.accent
                            };
                            let badge_fg = if selected {
                                palette.selected_chat
                            } else {
                                palette.text_on_accent
                            };
                            CountBadge(dlg_bot.unread_count, badge_bg, badge_fg);
                        },
                    );
                },
            );
            if is_drop_hover {
                Box(
                    Modifier::empty()
                        .background(palette.accent)
                        .rounded_corners(8.0)
                        .padding_symmetric(8.0, 3.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            "Drop",
                            Modifier::empty(),
                            text_style(11.0, FontWeight::BOLD, palette.text_on_accent),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn LoadMoreDialogsFooter(palette: CrangramPalette) {
    Box(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 10.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    CircularProgressIndicator(
                        Modifier::empty().size_points(14.0, 14.0),
                        palette.accent,
                        2.0,
                    );
                    Text(
                        "Loading more chats…",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                    );
                },
            );
        },
    );
}

#[composable]
fn DialogQuickActionsModal(
    dialog: DialogSummary,
    palette: CrangramPalette,
    on_dismiss: Callback,
    vm: Handle<DialogListViewModel>,
) {
    let chat_id = dialog.id;
    let is_archived = dialog.folder_id == 1;
    let dismiss_bg = on_dismiss.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let dlg = dialog.clone();
            let close = on_dismiss.clone();
            Column(
                glass_modal_modifier(Modifier::empty().width_in(260.0, 320.0), 18.0, palette)
                    .padding(14.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    TextWithOptions(
                        dlg.title.clone(),
                        Modifier::empty()
                            .padding_horizontal(6.0)
                            .padding_vertical(4.0),
                        text_style(15.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    let c_info = close.clone();
                    Box(
                        Modifier::empty().test_tag("dialog-action-info"),
                        BoxSpec::new(),
                        move || {
                            let ci = c_info.clone();
                            QuickMenuItem(
                                IconKind::Eye,
                                "View profile / info",
                                palette,
                                move || {
                                    vm.get().on_open_chat_info(chat_id);
                                    ci.call();
                                },
                            );
                        },
                    );
                    if dlg.pending_secret_request
                        && let ChatId::Secret(secret_id) = chat_id
                    {
                        let c_acc = close.clone();
                        QuickMenuItem(IconKind::Lock, "Accept secret chat", palette, move || {
                            vm.get().on_accept_secret(secret_id);
                            c_acc.call();
                        });
                        let c_dec = close.clone();
                        QuickMenuItem(IconKind::Close, "Decline secret chat", palette, move || {
                            vm.get().on_decline_secret(secret_id);
                            c_dec.call();
                        });
                    }
                    let c1 = close.clone();
                    QuickMenuItem(
                        IconKind::Pin,
                        if dlg.pinned { "Unpin chat" } else { "Pin chat" },
                        palette,
                        move || {
                            vm.get().on_toggle_pin(chat_id);
                            c1.call();
                        },
                    );
                    let c2 = close.clone();
                    QuickMenuItem(
                        IconKind::Muted,
                        if dlg.muted {
                            "Unmute notifications"
                        } else {
                            "Mute notifications"
                        },
                        palette,
                        move || {
                            vm.get().on_toggle_mute(chat_id);
                            c2.call();
                        },
                    );
                    let c3 = close.clone();
                    QuickMenuItem(
                        IconKind::Archive,
                        if is_archived {
                            "Unarchive chat"
                        } else {
                            "Archive chat"
                        },
                        palette,
                        move || {
                            vm.get().on_toggle_archive(chat_id);
                            c3.call();
                        },
                    );
                    if dlg.unread_count > 0 {
                        let c4 = close.clone();
                        QuickMenuItem(IconKind::DoubleCheck, "Mark as read", palette, move || {
                            vm.get().on_mark_read(chat_id);
                            c4.call();
                        });
                    }
                },
            );
        },
    );
}

#[composable]
fn QuickMenuItem(
    icon: IconKind,
    label: &'static str,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let click = Rc::new(on_click);
    Row(
        Modifier::empty()
            .fill_max_width()
            .height_in(44.0, f32::INFINITY)
            .background(palette.surface)
            .rounded_corners(10.0)
            .clickable(move |_: Point| click())
            .padding_symmetric(12.0, 10.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(icon, palette.accent_text, 16.0);
            Text(
                label,
                Modifier::empty(),
                text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NewChatTab {
    Contacts,
    Group,
    Channel,
    Link,
}

#[composable]
pub(crate) fn NewChatDialog(
    services: Handle<AppServices>,
    start: NewChatStart,
    palette: CrangramPalette,
    on_dismiss: Callback,
) {
    let vm = viewModel((), move |scope| {
        NewChatViewModel::new(scope, services.get().telegram.clone())
    });
    let state = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let highlight_secret = matches!(start, NewChatStart::Secret);
    let invite = match start {
        NewChatStart::Invite(value) => Some(value),
        _ => None,
    };
    let active_tab = rememberMutableStateOf(|| {
        if invite.is_some() {
            NewChatTab::Link
        } else {
            NewChatTab::Contacts
        }
    });
    let query_state = remember(|| TextFieldState::new(vm.get().query())).with(|s| *s);
    let group_title_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let group_members = rememberMutableStateOf(BTreeSet::<i64>::new);
    let channel_title_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let channel_about_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let link_state = remember(|| TextFieldState::new(invite.unwrap_or_default())).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let list_state = rememberLazyListState();

    CollectFlow((), snapshotFlow(move || query_state.text()), move |text| {
        vm.get().on_query_changed(text);
    });

    let contacts = state.contacts;
    let remote_results = state.remote_results;
    let searching_remote = state.searching_remote;
    let phase = state.phase;

    let dismiss_bg = on_dismiss.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let dismiss_btn = on_dismiss.clone();
            let list = contacts.clone();
            let remote = remote_results.clone();
            let current_tab = active_tab.get();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .width_in(300.0, 440.0)
                        .height_in(260.0, 580.0),
                    18.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let dismiss_col = dismiss_btn.clone();
                    let list_col = list.clone();
                    let remote_col = remote.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                        move || {
                            let close_hdr = dismiss_col.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        if highlight_secret {
                                            "New Secret Chat"
                                        } else {
                                            match current_tab {
                                                NewChatTab::Contacts => "New Chat",
                                                NewChatTab::Group => "New Group",
                                                NewChatTab::Channel => "New Channel",
                                                NewChatTab::Link => "Open Link / @user",
                                            }
                                        },
                                        Modifier::empty(),
                                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                                    );
                                    let close = close_hdr.clone();
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || close.call(),
                                    );
                                },
                            );
                            if !highlight_secret {
                                FlowRow(
                                    Modifier::empty().fill_max_width(),
                                    FlowSpec::new()
                                        .main_axis_spacing(6.0)
                                        .cross_axis_spacing(6.0),
                                    move || {
                                        for (tab, label, tag) in [
                                            (
                                                NewChatTab::Contacts,
                                                "Contacts",
                                                "newchat-tab-contacts",
                                            ),
                                            (NewChatTab::Group, "Group", "newchat-tab-group"),
                                            (NewChatTab::Channel, "Channel", "newchat-tab-channel"),
                                            (NewChatTab::Link, "Join Link", "newchat-tab-link"),
                                        ] {
                                            let selected = current_tab == tab;
                                            PillButton(
                                                label.to_string(),
                                                if selected {
                                                    palette.accent
                                                } else {
                                                    palette.surface
                                                },
                                                if selected {
                                                    palette.text_on_accent
                                                } else {
                                                    palette.text_secondary
                                                },
                                                Modifier::empty().test_tag(tag),
                                                move || active_tab.set(tab),
                                            );
                                        }
                                    },
                                );
                            }
                            match current_tab {
                                NewChatTab::Group => {
                                    let close_grp = dismiss_col.clone();
                                    let group_contacts = list_col.clone();
                                    StyledTextField(
                                        group_title_state,
                                        InputFieldSpec::single_line("Group name"),
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("new-group-title"),
                                        palette,
                                    );
                                    if !group_contacts.is_empty() {
                                        Text(
                                            "Select members (optional)",
                                            Modifier::empty(),
                                            text_style(
                                                12.0,
                                                FontWeight::SEMI_BOLD,
                                                palette.text_secondary,
                                            ),
                                        );
                                        let picked = group_members.get();
                                        FlowRow(
                                            Modifier::empty().fill_max_width(),
                                            FlowSpec::new()
                                                .main_axis_spacing(6.0)
                                                .cross_axis_spacing(6.0),
                                            move || {
                                                for contact in group_contacts.iter().take(24) {
                                                    let uid = contact.user_id;
                                                    let is_picked = picked.contains(&uid);
                                                    PillButton(
                                                        contact.name.clone(),
                                                        if is_picked {
                                                            palette.accent
                                                        } else {
                                                            palette.surface
                                                        },
                                                        if is_picked {
                                                            palette.text_on_accent
                                                        } else {
                                                            palette.text_primary
                                                        },
                                                        Modifier::empty(),
                                                        move || {
                                                            let mut next =
                                                                group_members.get_non_reactive();
                                                            if !next.remove(&uid) {
                                                                next.insert(uid);
                                                            }
                                                            group_members.set(next);
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                    }
                                    PillButton(
                                        "Create Group".to_string(),
                                        palette.accent,
                                        palette.text_on_accent,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("create-group-submit"),
                                        move || {
                                            let title = group_title_state.text();
                                            if !title.trim().is_empty() {
                                                let members: Vec<i64> = group_members
                                                    .get_non_reactive()
                                                    .into_iter()
                                                    .collect();
                                                vm.get().on_create_group(title, members);
                                                close_grp.call();
                                            }
                                        },
                                    );
                                }
                                NewChatTab::Channel => {
                                    let close_ch = dismiss_col.clone();
                                    StyledTextField(
                                        channel_title_state,
                                        InputFieldSpec::single_line("Channel name"),
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("new-channel-title"),
                                        palette,
                                    );
                                    StyledTextField(
                                        channel_about_state,
                                        InputFieldSpec::single_line("Description (optional)"),
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("new-channel-about"),
                                        palette,
                                    );
                                    PillButton(
                                        "Create Channel".to_string(),
                                        palette.accent,
                                        palette.text_on_accent,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("create-channel-submit"),
                                        move || {
                                            let title = channel_title_state.text();
                                            if !title.trim().is_empty() {
                                                vm.get().on_create_channel(
                                                    title,
                                                    channel_about_state.text(),
                                                    CreateChatKind::Channel,
                                                );
                                                close_ch.call();
                                            }
                                        },
                                    );
                                }
                                NewChatTab::Link => {
                                    let close_lnk = dismiss_col.clone();
                                    Text(
                                        "Enter a public @username, t.me/channel link, or private t.me/+invite link.",
                                        Modifier::empty(),
                                        text_style(
                                            12.5,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                    StyledTextField(
                                        link_state,
                                        InputFieldSpec::single_line(
                                            "https://t.me/leetcode_daily or @username",
                                        ),
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("join-link-input"),
                                        palette,
                                    );
                                    PillButton(
                                        "Open / Join".to_string(),
                                        palette.accent,
                                        palette.text_on_accent,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("join-link-submit"),
                                        move || {
                                            let link = link_state.text();
                                            if !link.trim().is_empty() {
                                                vm.get().on_open_telegram_link(link);
                                                close_lnk.call();
                                            }
                                        },
                                    );
                                }
                                NewChatTab::Contacts => {
                                    StyledSearchField(
                                        query_state,
                                        "Search @username or contact…".to_string(),
                                        None,
                                        Modifier::empty()
                                            .fill_max_width()
                                            .test_tag("contact-search-input"),
                                        palette,
                                        Some(Callback::new(move || {
                                            query_state.edit(|buf| buf.clear());
                                            vm.get().on_query_changed(String::new());
                                        })),
                                        None,
                                    );
                                    if searching_remote
                                        && (!remote_col.is_empty()
                                            || list_col.is_empty()
                                            || phase != SearchPhase::Ready)
                                    {
                                        Text(
                                            "Global results",
                                            Modifier::empty(),
                                            text_style(
                                                12.0,
                                                FontWeight::SEMI_BOLD,
                                                palette.text_secondary,
                                            ),
                                        );
                                        if remote_col.is_empty() {
                                            Text(
                                                match phase {
                                                    SearchPhase::Loading => "Searching…",
                                                    SearchPhase::Offline => {
                                                        "Offline. Only saved contacts are available."
                                                    }
                                                    SearchPhase::Failed => "Global search failed.",
                                                    SearchPhase::Ready => {
                                                        "No matching users found."
                                                    }
                                                },
                                                Modifier::empty().padding_vertical(8.0),
                                                text_style(
                                                    13.0,
                                                    FontWeight::NORMAL,
                                                    palette.text_muted,
                                                ),
                                            );
                                        } else {
                                            for contact in remote_col.clone() {
                                                let c1 = dismiss_col.clone();
                                                let c2 = dismiss_col.clone();
                                                ContactRow(
                                                    contact,
                                                    highlight_secret,
                                                    palette,
                                                    move |uid| {
                                                        vm.get().on_open_user_chat(uid);
                                                        c1.call();
                                                    },
                                                    move |uid, hash| {
                                                        vm.get().on_start_secret_chat(uid, hash);
                                                        c2.call();
                                                    },
                                                );
                                            }
                                        }
                                    }
                                    if searching_remote
                                        && matches!(
                                            phase,
                                            SearchPhase::Offline | SearchPhase::Failed
                                        )
                                    {
                                        RetryDirectorySearch(palette, move || {
                                            vm.get().on_retry_search();
                                        });
                                    }
                                    if !list_col.is_empty() {
                                        Text(
                                            "Contacts",
                                            Modifier::empty(),
                                            text_style(
                                                12.0,
                                                FontWeight::SEMI_BOLD,
                                                palette.text_secondary,
                                            ),
                                        );
                                        let items = list_col.clone();
                                        let close_item = dismiss_col.clone();
                                        LazyColumn(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .height_in(60.0, 320.0),
                                            list_state,
                                            LazyColumnSpec::new().vertical_arrangement(
                                                LinearArrangement::SpacedBy(6.0),
                                            ),
                                            move |scope| {
                                                let count = items.len();
                                                scope.items(count, move |idx| {
                                                    let contact = items[idx].clone();
                                                    let c1 = close_item.clone();
                                                    let c2 = close_item.clone();
                                                    ContactRow(
                                                        contact,
                                                        highlight_secret,
                                                        palette,
                                                        move |uid| {
                                                            vm.get().on_open_user_chat(uid);
                                                            c1.call();
                                                        },
                                                        move |uid, hash| {
                                                            vm.get()
                                                                .on_start_secret_chat(uid, hash);
                                                            c2.call();
                                                        },
                                                    );
                                                });
                                            },
                                        );
                                    } else if !searching_remote {
                                        Text(
                                            "No contacts synced yet. Search by @username above.",
                                            Modifier::empty().padding_vertical(16.0),
                                            text_style(
                                                13.5,
                                                FontWeight::NORMAL,
                                                palette.text_muted,
                                            ),
                                        );
                                    }
                                }
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn ContactRow(
    contact: ContactSummary,
    highlight_secret: bool,
    palette: CrangramPalette,
    on_cloud: impl Fn(i64) + 'static,
    on_secret: impl Fn(i64, i64) + 'static,
) {
    let uid = contact.user_id;
    let hash = contact.access_hash;
    let color_idx = (uid.unsigned_abs() % 8) as u8;
    let subtitle = contact
        .username
        .as_deref()
        .map(|u| format!("@{u}"))
        .or_else(|| contact.phone.clone())
        .unwrap_or_else(|| {
            if contact.online {
                "online".to_string()
            } else {
                "contact".to_string()
            }
        });
    let on_cloud_rc = Rc::new(on_cloud);
    let on_secret_rc = Rc::new(on_secret);
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding_symmetric(10.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let name_col = contact.name.clone();
            let sub_col = subtitle.clone();
            Avatar(
                name_col.clone(),
                AvatarSpec {
                    color_index: color_idx,
                    size: 38.0,
                    online: contact.online,
                    is_secret: false,
                    ring_color: palette.surface,
                    cache_key: None,
                    image_bytes: None,
                },
                palette,
            );
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        name_col.clone(),
                        Modifier::empty(),
                        text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        sub_col.clone(),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            let oc = Rc::clone(&on_cloud_rc);
            PillButton(
                "Cloud".to_string(),
                if highlight_secret {
                    palette.surface_elevated
                } else {
                    palette.accent
                },
                if highlight_secret {
                    palette.text_primary
                } else {
                    palette.text_on_accent
                },
                Modifier::empty(),
                move || oc(uid),
            );
            let os = Rc::clone(&on_secret_rc);
            PillButton(
                "Secret".to_string(),
                if highlight_secret {
                    palette.secret_green
                } else {
                    palette.secret_soft
                },
                if highlight_secret {
                    palette.text_on_accent
                } else {
                    palette.secret_text
                },
                Modifier::empty(),
                move || os(uid, hash),
            );
        },
    );
}
