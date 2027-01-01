// Dialog list sidebar with debounced search, folder tabs, quick actions, and new-chat picker.

use std::{collections::BTreeSet, rc::Rc, sync::Arc, time::Duration};

use crangram_client::model::{ChatId, ContactSummary, CreateChatKind, DialogSummary, SearchPhase};
use cranpose::{
    LaunchedEffect, MutableState, SaveableStorage, Saver, delay,
    prelude::{
        Alignment, AnimatedVisibility, Box, BoxSpec, Column, ColumnSpec, HorizontalPager, Key,
        KeyEventType, LazyColumn, LazyColumnSpec, LazyListScope, LinearArrangement, Modifier,
        PagerSpec, Point, Row, RowSpec, ScrollState, Size, SwipeDismissDirection, Text,
        TextFieldState, TextWithOptions, UnhandledKeyEvents, VerticalAlignment, composable,
        fade_in, fade_out, key, remember, rememberLazyListState, rememberMutableStateOf,
        window_insets,
    },
    rememberSaveable,
    text::FontWeight,
    widgets::{DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{
    CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner, rememberCoroutineScope,
    snapshotFlow, viewModel,
};

use crate::{
    data::{AppServices, ChatSwipeAction},
    dialog_batch_bar::{DialogBatchBar, DialogBatchSummaryBanner},
    dialog_rows::{DialogRows, DialogRowsContext, DialogRowsSpec},
    folder_tabs::{FolderTabsRow, FolderTurn, rememberFolderTurn},
    header_blur::{HeaderVeil, HeaderWords},
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton, VectorIconButtonWithModifier},
    list_actions::QuickMenuItem,
    main_menu::MainMenu,
    message_view::MessagePaneDrop,
    motion::{Entrance, entering},
    presentation::{
        AppMessages, ChatList, DialogListUiState, DialogListViewModel, NewChatStart,
        NewChatViewModel, SearchLink,
    },
    search_header::{DialogListHeader, HEADER_HEIGHT, SearchField},
    shared_folders_dialog::{SharedFoldersDialog, SharedFoldersDialogModel},
    side_drawer::{SideDrawer, rememberDrawer},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, IdCallback, InputFieldSpec,
        PillButton, SearchInput, StyledSearchField, StyledTextField, glass_modal_modifier,
        single_line_options,
    },
};

const INTRO: Duration = Duration::from_millis(400);
// The folders that every account has.
const ALL_CHATS: i32 = 0;
const ARCHIVE: i32 = 1;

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
    let chat_peek = vm.get().chat_peek().collectAsStateWithLifecycle().get();
    let quick_actions = rememberMutableStateOf(|| None::<DialogSummary>);
    let selected_chats = rememberMutableStateOf(BTreeSet::<ChatId>::new);
    let shared_folder_modal = rememberMutableStateOf(|| None::<Option<i32>>);
    let search = remember(|| SearchField::new(&vm.get().query())).with(Clone::clone);

    let search_text = search.input.field;
    CollectFlow((), snapshotFlow(move || search_text.text()), move |text| {
        vm.get().on_query_changed(text);
    });

    let pending = pending_search.get();
    let asked = search.clone();
    CollectFlow(
        pending.clone(),
        coroflow::flow(async move |emitter| {
            if let Some(query) = pending {
                emitter.emit(query).await;
            }
        }),
        move |query| {
            if !query.is_empty() {
                asked.input.field.edit(|buf| {
                    buf.clear();
                    buf.insert(&query);
                    buf.place_cursor_at_end();
                });
                vm.get().on_query_changed(query);
            }
            asked.start();
            pending_search.set(None);
        },
    );

    let escaped = search.clone();
    UnhandledKeyEvents(move |event| {
        if event.type_() == KeyEventType::KeyDown && event.key() == Key::Escape {
            if !selected_chats.get_non_reactive().is_empty() {
                selected_chats.set(BTreeSet::new());
                return true;
            }
            if escaped.open.get_non_reactive() {
                escaped.close(vm);
                return true;
            }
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
    let has_rows = !state.visible_dialogs.is_empty() || !state.hits.is_empty();
    LaunchedEffect(has_rows, async move |_| {
        if has_rows {
            delay(INTRO).await;
            introduced.set(true);
        }
    });

    let insets = window_insets();
    let bottom = match edge_mode {
        SidebarEdgeMode::Split => insets.safe_area.bottom,
        SidebarEdgeMode::FullScreen => insets.safe_area.bottom.max(insets.ime.bottom),
    };
    let top_inset = insets.safe_area.top;
    let empty_search = search.open.get() && !state.showing_search();
    let frequent = if empty_search {
        let peers = vm.get().top_peers().collectAsStateWithLifecycle();
        peers
            .read(|p| p.enabled && !p.peers.is_empty())
            .then_some(peers)
    } else {
        None
    };
    let suggestions = empty_search && (frequent.is_some() || !state.recent_searches.is_empty());
    // The first frame has no measured header. A list at its end would come back in a wrong place
    // when the room over it changes, so the first frame starts from the usual height.
    let has_tabs = !state.folders.is_empty() && !state.showing_search() && !suggestions;
    let header_size = rememberMutableStateOf(|| Size::new(0.0, top_inset + HEADER_HEIGHT));
    let look = services
        .get()
        .appearance
        .look()
        .collectAsStateWithLifecycle()
        .get();
    let search_row = vm.get().search_row().collectAsStateWithLifecycle().get();
    let is_covered = rememberMutableStateOf(|| false);
    let rows = DialogRowsContext {
        search_index: search_row.and_then(|row| state.result_index(row)),
        is_covered,
        top: header_size.get().height.max(top_inset),
        bottom,
        active_chat: state.active_chat,
        introduced,
        quick_actions,
        selected_chats,
        palette,
        drop,
        drop_scope,
        vm,
        swipe_right: look.swipe_right,
        swipe_left: look.swipe_left,
        available_swipe: Some(SwipeDismissDirection::Both),
    };
    let turn = rememberFolderTurn(Arc::clone(&state.folders), state.active_folder_id, vm);

    let returned = remember(|| introduced.get_non_reactive()).with(|returned| *returned);
    let modifier = if returned && edge_mode == SidebarEdgeMode::FullScreen {
        entering(modifier, Entrance::Back)
    } else {
        modifier
    };
    let modal_folder_id = state.active_folder_id;
    let modal_dialogs = Arc::clone(&state.visible_dialogs);
    let modal_folder_pages = Arc::clone(&state.folder_pages);
    let shared_folders_state = Arc::clone(&state.shared_folders);
    let shared_folders_tabs = Arc::clone(&state.folders);
    let shared_folders_dialogs = Arc::clone(&state.visible_dialogs);
    let drawer = rememberDrawer();
    let calls_shown = rememberMutableStateOf(|| false);
    let is_pulled = look.swipe_right == ChatSwipeAction::Menu
        && selected_chats.read(BTreeSet::is_empty)
        && !search.open.get();
    let under = drawer.clone();
    let menu = move || {
        MainMenu(
            services,
            messages,
            under.clone(),
            Callback::new(move || calls_shown.set(true)),
            palette,
        );
    };
    let header_menu = {
        let drawer = drawer.clone();
        Callback::new(move || drawer.open())
    };
    // Beside an open chat the page slides under the edge of the pane.
    let pane = match edge_mode {
        SidebarEdgeMode::Split => modifier.fill_max_height().clip_to_bounds(),
        SidebarEdgeMode::FullScreen => modifier.fill_max_height(),
    };
    let page = move || {
        if let Some(link) = state.link.clone() {
            Box(
                Modifier::empty()
                    .fill_max_size()
                    .padding_each(12.0, rows.top, 12.0, bottom),
                BoxSpec::new(),
                move || SearchLinkRow(link.clone(), palette, vm),
            );
        } else if state.showing_search()
            && state.filters.peers == crangram_client::SearchPeers::PublicPosts
            && state.hits.is_empty()
        {
            let prompt = state.public_prompt;
            let phase = state.search_phase;
            Box(
                Modifier::empty()
                    .fill_max_size()
                    .padding_each(16.0, rows.top, 16.0, bottom),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || crate::public_post_prompt::PublicPostPromptView(prompt, phase, palette, vm),
            );
        } else if state.showing_search() {
            DialogRows(found_chats(&state), rows);
        } else if suggestions {
            crate::recent_searches::RecentSearches(
                Arc::clone(&state.recent_searches),
                frequent,
                rows,
            );
        } else {
            FolderPager(state.clone(), turn, rows);
        }
        HeaderVeil(is_covered.get(), HeaderWords::line(top_inset));

        let can_start = !state.showing_search() && !empty_search && selected_chats.get().is_empty();
        Box(
            Modifier::empty().align(Alignment::BOTTOM_END).padding_each(
                0.0,
                0.0,
                18.0,
                bottom + 14.0,
            ),
            BoxSpec::new(),
            move || {
                AnimatedVisibility(can_start, fade_in(), fade_out(), move || {
                    NewChatButton(palette, vm);
                });
            },
        );

        let (state, search) = (state.clone(), search.clone());
        let header_menu = header_menu.clone();
        Column(
            Modifier::empty()
                .fill_max_width()
                .align(Alignment::TOP_CENTER)
                .report_size_state(header_size)
                .padding_each(0.0, top_inset, 0.0, 0.0),
            ColumnSpec::new(),
            move || {
                let folders = Arc::clone(&state.folders);
                let shared = Arc::clone(&state.shared_folders);
                DialogListHeader(
                    state.connection.clone(),
                    search.clone(),
                    state.can_submit_search() && selected_chats.read(BTreeSet::is_empty),
                    palette,
                    vm,
                    header_menu.clone(),
                    move || {
                        if has_tabs {
                            FolderTabsRow(
                                Arc::clone(&folders),
                                turn,
                                crate::search_header::BESIDE_BUTTON,
                                palette,
                                vm,
                                Arc::clone(&shared),
                                IdCallback::new(move |id| {
                                    let filter_id = i32::try_from(id).ok().filter(|&f| f > 1);
                                    if let Some(fid) = filter_id {
                                        vm.get().on_load_folder_invites(fid);
                                    }
                                    shared_folder_modal.set(Some(filter_id));
                                }),
                            );
                        }
                    },
                );
                if state.showing_search() {
                    if state.link.is_none() {
                        crate::global_filters::GlobalFiltersBar(state.filters, palette, vm);
                    }
                    if matches!(
                        state.search_phase,
                        SearchPhase::Offline | SearchPhase::Failed
                    ) {
                        RetryDirectorySearch(palette, move || vm.get().on_retry_search());
                    }
                    return;
                }
                if suggestions {
                    return;
                }
                if state.active_folder_id == ARCHIVE {
                    ArchivedFolderBanner(palette, vm);
                } else {
                    crate::stories_ui::StoryTrayBar(services, palette);
                }
                if !state.archived_mentions.is_empty() {
                    crate::dialog_snooze::ArchivedMentionsStrip(
                        Arc::clone(&state.archived_mentions),
                        palette,
                        vm,
                    );
                }
                DialogBatchBar(
                    selected_chats,
                    Arc::clone(&state.visible_dialogs),
                    state.active_folder_id,
                    state
                        .dialog_batch
                        .as_ref()
                        .is_some_and(|summary| summary.in_progress),
                    palette,
                    vm,
                );
                if let Some(summary) = state.dialog_batch.clone() {
                    DialogBatchSummaryBanner(summary, palette, vm);
                }
            },
        );
    };
    // The veil lies still under the page and the menu. The rows run under the header and to the edges
    // of the screen, as the chat does.
    Box(
        crate::glass::list_veil(pane, palette),
        BoxSpec::new(),
        move || {
            SideDrawer(drawer.clone(), is_pulled, menu.clone(), page.clone());
        },
    );
    if calls_shown.get() {
        ViewModelStoreOwner(move || {
            crate::call_history_dialog::CallHistoryDialog(
                services,
                palette,
                Callback::new(move || calls_shown.set(false)),
            );
        });
    }

    if let Some(target) = quick_actions.get() {
        DialogQuickActionsModal(
            target,
            modal_folder_id,
            Arc::clone(&modal_dialogs),
            selected_chats,
            palette,
            Callback::new(move || quick_actions.set(None)),
            vm,
        );
    }

    if let Some(peek) = chat_peek {
        let peek_dialog = modal_dialogs
            .iter()
            .find(|d| d.id == peek.chat)
            .cloned()
            .or_else(|| {
                modal_folder_pages
                    .iter()
                    .flat_map(|page| page.dialogs.iter())
                    .find(|d| d.id == peek.chat)
                    .cloned()
            });
        crate::chat_peek_dialog::ChatPeekDialog(peek, peek_dialog, palette, vm);
    }

    if shared_folder_modal.get().is_some() || shared_folders_state.invite_preview.is_some() {
        let initial_filter_id = shared_folder_modal.get().flatten();
        SharedFoldersDialog(
            SharedFoldersDialogModel {
                initial_filter_id,
                folders: Arc::clone(&shared_folders_tabs),
                dialogs: Arc::clone(&shared_folders_dialogs),
                state: Arc::clone(&shared_folders_state),
            },
            palette,
            vm,
            Callback::new(move || shared_folder_modal.set(None)),
        );
    }
}

// Floats over the end of the list, where a thumb reaches it.
#[composable]
fn NewChatButton(palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    const SIZE: f32 = 58.0;
    VectorIconButtonWithModifier(
        IconKind::Compose,
        IconButtonSpec::round(palette.surface, palette.accent_text, SIZE),
        Modifier::empty().test_tag("open-new-chat-btn"),
        move || vm.get().on_open_new_chat(false),
    );
}

fn found_chats(state: &DialogListUiState) -> DialogRowsSpec {
    DialogRowsSpec {
        folder_tags: state.folder_tags.clone(),
        list: ChatList::Search,
        chats: Arc::clone(&state.visible_dialogs),
        placements: Arc::clone(&state.placements),
        archive: None,
        hits: Arc::clone(&state.hits),
        next: state.next,
        has_more: state.next.is_some() && state.search_phase == SearchPhase::Ready,
        loading: state.search_phase == SearchPhase::Loading,
        search: Some(state.search_phase),
        connection: state.connection.clone(),
        is_shown: true,
    }
}

// One page for each folder, in the order of the tabs. A finger that moves to the side turns them.
#[composable]
fn FolderPager(state: DialogListUiState, turn: FolderTurn, rows: DialogRowsContext) {
    let spec = PagerSpec {
        // The neighbours are ready before the finger moves.
        beyond_viewport_page_count: 1,
        ..PagerSpec::default()
    };
    let page_count = state.folders.len().max(1);
    HorizontalPager(
        Modifier::empty().fill_max_size(),
        turn.pager,
        spec,
        page_count,
        move |page| {
            let folder = state
                .folders
                .get(page)
                .map_or(state.active_folder_id, |tab| tab.id);
            let is_active = folder == state.active_folder_id;
            let archive = (folder == ALL_CHATS)
                .then(|| state.folders.iter().find(|tab| tab.id == ARCHIVE).cloned())
                .flatten();
            let available_swipe = match (page == 0, page + 1 >= page_count) {
                (true, true) => Some(SwipeDismissDirection::Both),
                (true, false) => Some(SwipeDismissDirection::StartToEnd),
                (false, true) => Some(SwipeDismissDirection::EndToStart),
                (false, false) => None,
            };
            let page_rows = DialogRowsContext {
                available_swipe,
                ..rows
            };
            let spec = DialogRowsSpec {
                folder_tags: state.folder_tags.clone(),
                list: ChatList::Folder(folder),
                chats: state.chats_of(folder),
                placements: Arc::default(),
                hits: Arc::default(),
                next: None,
                archive,
                has_more: is_active && state.has_more_dialogs,
                loading: is_active && state.dialogs_loading,
                search: None,
                connection: state.connection.clone(),
                is_shown: is_active,
            };
            key(folder, move || DialogRows(spec, page_rows));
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
fn DialogQuickActionsModal(
    dialog: DialogSummary,
    active_folder_id: i32,
    visible_dialogs: Arc<[DialogSummary]>,
    selected_chats: MutableState<BTreeSet<ChatId>>,
    palette: CrangramPalette,
    on_dismiss: Callback,
    vm: Handle<DialogListViewModel>,
) {
    let chat_id = dialog.id;
    let is_archived = dialog.folder_id == 1;
    let pinned_order: Vec<ChatId> = if active_folder_id == ALL_CHATS || active_folder_id == ARCHIVE
    {
        visible_dialogs
            .iter()
            .filter(|d| d.pinned && !d.id.is_secret() && d.folder_id == active_folder_id)
            .map(|d| d.id)
            .collect()
    } else {
        Vec::new()
    };
    let pin_pos = if dialog.pinned && !chat_id.is_secret() {
        pinned_order.iter().position(|&id| id == chat_id)
    } else {
        None
    };
    let dlg = dialog;
    let close = on_dismiss.clone();
    crate::list_actions::QuickMenu(dlg.title.clone(), palette, on_dismiss, move || {
        let c_peek = close.clone();
        Box(
            Modifier::empty().test_tag("dialog-action-preview"),
            BoxSpec::new(),
            move || {
                let cp = c_peek.clone();
                QuickMenuItem(IconKind::Eye, "Preview chat", palette, move || {
                    vm.get().on_peek_chat(Some(chat_id));
                    cp.call();
                });
            },
        );
        let c_info = close.clone();
        Box(
            Modifier::empty().test_tag("dialog-action-info"),
            BoxSpec::new(),
            move || {
                let ci = c_info.clone();
                QuickMenuItem(IconKind::Eye, "View profile / info", palette, move || {
                    vm.get().on_open_chat_info(chat_id);
                    ci.call();
                });
            },
        );
        let c_sel = close.clone();
        Box(
            Modifier::empty().test_tag("dialog-action-select"),
            BoxSpec::new(),
            move || {
                let cs = c_sel.clone();
                QuickMenuItem(IconKind::Check, "Select chats", palette, move || {
                    selected_chats.update(|set| {
                        set.insert(chat_id);
                    });
                    cs.call();
                });
            },
        );
        if let Some(pos) = pin_pos {
            if pos > 0 {
                let mut moved_up = pinned_order.clone();
                moved_up.swap(pos - 1, pos);
                let c_up = close.clone();
                Box(
                    Modifier::empty().test_tag("dialog-action-pin-up"),
                    BoxSpec::new(),
                    move || {
                        let order = moved_up.clone();
                        let cu = c_up.clone();
                        QuickMenuItem(IconKind::Pin, "Move pin up", palette, move || {
                            vm.get().on_reorder_pinned(active_folder_id, order.clone());
                            cu.call();
                        });
                    },
                );
            }
            if pos + 1 < pinned_order.len() {
                let mut moved_down = pinned_order.clone();
                moved_down.swap(pos, pos + 1);
                let c_down = close.clone();
                Box(
                    Modifier::empty().test_tag("dialog-action-pin-down"),
                    BoxSpec::new(),
                    move || {
                        let order = moved_down.clone();
                        let cd = c_down.clone();
                        QuickMenuItem(IconKind::Pin, "Move pin down", palette, move || {
                            vm.get().on_reorder_pinned(active_folder_id, order.clone());
                            cd.call();
                        });
                    },
                );
            }
        }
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
        let snooze_until = vm.get().snooze_until(chat_id);
        crate::dialog_snooze::SnoozeChoicesSection(
            chat_id,
            snooze_until,
            palette,
            close.clone(),
            vm,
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
        if dlg.is_channel {
            let c_rel = close.clone();
            QuickMenuItem(IconKind::Search, "Related channels", palette, move || {
                vm.get().on_open_similar_channels(Some(chat_id));
                c_rel.call();
            });
        }
        let c4 = close.clone();
        if dlg.is_unread() {
            QuickMenuItem(IconKind::DoubleCheck, "Mark as read", palette, move || {
                vm.get().on_mark_read(chat_id);
                c4.call();
            });
        } else if !chat_id.is_secret() {
            QuickMenuItem(IconKind::Unread, "Mark as unread", palette, move || {
                vm.get().on_mark_unread(chat_id);
                c4.call();
            });
        }
    });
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
    let query_state = remember(|| SearchInput::new(vm.get().query())).with(|s| *s);
    let group_title_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let group_members = rememberMutableStateOf(BTreeSet::<i64>::new);
    let channel_title_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let channel_about_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let link_state = remember(|| TextFieldState::new(invite.unwrap_or_default())).with(|s| *s);
    let editing_contact = rememberMutableStateOf(|| None::<ContactSummary>);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let list_state = rememberLazyListState();

    CollectFlow(
        (),
        snapshotFlow(move || query_state.field.text()),
        move |text| {
            vm.get().on_query_changed(text);
        },
    );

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
                                            query_state.field.edit(|buf| buf.clear());
                                            vm.get().on_query_changed(String::new());
                                        })),
                                        None,
                                    );
                                    if !highlight_secret {
                                        crate::contacts_manage_ui::AddContactCard(palette, vm);
                                        if let Some(editing) = editing_contact.get() {
                                            crate::contacts_manage_ui::EditContactCard(
                                                editing,
                                                palette,
                                                vm,
                                                Callback::new(move || editing_contact.set(None)),
                                            );
                                        }
                                    }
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
                                                    None,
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
                                                    let edit_contact = contact.clone();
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
                                                        (!highlight_secret).then(|| {
                                                            Callback::new(move || {
                                                                editing_contact.set(Some(
                                                                    edit_contact.clone(),
                                                                ));
                                                            })
                                                        }),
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
    on_edit: Option<Callback>,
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
            if let Some(edit_cb) = on_edit.clone() {
                PillButton(
                    "Edit".to_string(),
                    palette.surface_elevated,
                    palette.text_secondary,
                    Modifier::empty().test_tag(format!("contact-edit-{uid}")),
                    move || edit_cb.call(),
                );
            }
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
