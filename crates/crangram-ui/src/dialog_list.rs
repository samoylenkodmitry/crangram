// Dialog list sidebar with debounced search, folder tabs, quick actions, and new-chat picker.

use std::{rc::Rc, time::Duration};

use crangram_client::model::{
    ChatId, ClientCommand, ConnectionStatus, ContactSummary, DialogSummary, FolderTab,
};
use cranpose::{
    LaunchedEffect, MutableState, delay,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Color, Column, ColumnSpec, ImeAction, LazyColumn,
        LazyColumnSpec, LazyListScope, LazyRow, LazyRowSpec, LinearArrangement, Modifier,
        PaddingValues, Point, RoundedCornerShape, Row, RowSpec, ScrollState, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, mutableStateOf, remember,
        rememberLazyListState, window_insets,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, Dialog, DialogSpec},
};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, ConnectionDot, Dispatch, FlagCallback, FocusRef,
        InputFieldSpec, PillButton, StyledTextField, single_line_options,
    },
};

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

#[derive(Clone, PartialEq)]
pub(crate) struct DialogsSlice {
    pub(crate) folders: Vec<FolderTab>,
    pub(crate) active_folder_id: i32,
    pub(crate) dialogs: Vec<DialogSummary>,
    pub(crate) search_results: Vec<DialogSummary>,
    pub(crate) contacts: Vec<ContactSummary>,
    pub(crate) contact_search_results: Vec<ContactSummary>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct DialogListActions {
    pub(crate) on_open_settings: Callback,
    pub(crate) on_open_new_chat: FlagCallback,
    pub(crate) dispatch: Dispatch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SidebarEdgeMode {
    Split,
    FullScreen,
}

#[expect(
    clippy::too_many_arguments,
    reason = "sidebar reads split reactive slices, hoisted search controls, edge mode, palette, and actions"
)]
#[composable]
pub(crate) fn DialogListPane(
    dialogs_state: MutableState<DialogsSlice>,
    active_chat_state: MutableState<Option<ChatId>>,
    connection_state: MutableState<ConnectionStatus>,
    search_state: TextFieldState,
    search_focus: FocusRef,
    edge_mode: SidebarEdgeMode,
    modifier: Modifier,
    palette: CrangramPalette,
    actions: DialogListActions,
) {
    let dialogs_slice = dialogs_state.get();
    let active_chat = active_chat_state.get();
    let connection = connection_state.get();
    let quick_action_dialog = remember(|| mutableStateOf(None::<DialogSummary>)).with(|s| *s);
    let last_sent_query = remember(|| mutableStateOf(String::new())).with(|s| *s);

    let query = search_state.text();
    let d_search = actions.dispatch.clone();
    LaunchedEffect(query.clone(), async move |_| {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            if !last_sent_query.get_non_reactive().is_empty() {
                last_sent_query.set(String::new());
                d_search.send(ClientCommand::Search(String::new()));
            }
            return;
        }
        delay(SEARCH_DEBOUNCE).await;
        if query != last_sent_query.get_non_reactive() {
            last_sent_query.set(query.clone());
            d_search.send(ClientCommand::Search(query));
        }
    });

    let showing_search = !search_state.with_text(|t| t.trim().is_empty());
    let visible_dialogs: Vec<DialogSummary> = if showing_search {
        dialogs_slice.search_results
    } else if dialogs_slice.active_folder_id == 0 {
        dialogs_slice.dialogs
    } else {
        dialogs_slice
            .dialogs
            .into_iter()
            .filter(|d| d.folder_id == dialogs_slice.active_folder_id)
            .collect()
    };

    let folder_list_state = rememberLazyListState();
    let dialog_list_state = rememberLazyListState();
    let on_settings = actions.on_open_settings;
    let on_new_chat = actions.on_open_new_chat;
    let dispatch = actions.dispatch;
    let insets = window_insets();
    let bottom_pad = match edge_mode {
        SidebarEdgeMode::Split => insets.safe_area.bottom,
        SidebarEdgeMode::FullScreen => insets.safe_area.bottom.max(insets.ime.bottom),
    };

    let dispatch_col = dispatch.clone();
    Column(
        modifier
            .fill_max_height()
            .background(palette.sidebar_bg)
            .padding_each(0.0, 0.0, 0.0, bottom_pad),
        ColumnSpec::new(),
        move || {
            DialogListHeader(
                connection.clone(),
                palette,
                on_settings.clone(),
                on_new_chat.clone(),
            );
            SearchBar(
                search_state,
                search_focus.clone(),
                palette,
                dispatch_col.clone(),
            );
            if !dialogs_slice.folders.is_empty() && !showing_search {
                FolderTabsRow(
                    dialogs_slice.folders.clone(),
                    dialogs_slice.active_folder_id,
                    folder_list_state,
                    palette,
                    dispatch_col.clone(),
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
            if visible_dialogs.is_empty() {
                EmptyDialogsState(showing_search, &connection, palette);
            } else {
                let rows = visible_dialogs.clone();
                let d_row = dispatch_col.clone();
                LazyColumn(
                    Modifier::empty().fill_max_width().weight(1.0),
                    dialog_list_state,
                    LazyColumnSpec::new().content_padding(PaddingValues::symmetric(0.0, 4.0)),
                    move |scope| {
                        let count = rows.len();
                        scope.items(count, move |idx| {
                            let item = rows[idx].clone();
                            let item_menu = item.clone();
                            let selected = active_chat == Some(item.id);
                            let d = d_row.clone();
                            DialogRow(
                                item,
                                selected,
                                palette,
                                move |chat_id| {
                                    d.send(ClientCommand::OpenChat(Some(chat_id)));
                                },
                                move || {
                                    quick_action_dialog.set(Some(item_menu.clone()));
                                },
                            );
                        });
                    },
                );
            }
        },
    );

    if let Some(target) = quick_action_dialog.get() {
        DialogQuickActionsModal(
            target,
            palette,
            Callback::new(move || quick_action_dialog.set(None)),
            dispatch,
        );
    }
}

#[composable]
fn DialogListHeader(
    connection: ConnectionStatus,
    palette: CrangramPalette,
    on_settings: Callback,
    on_new_chat: FlagCallback,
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
            let s = on_settings.clone();
            VectorIconButton(
                IconKind::Menu,
                IconButtonSpec::round(palette.surface, palette.text_primary, 36.0),
                move || s.call(),
            );
            Row(
                Modifier::empty().weight(1.0).padding_horizontal(4.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(7.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    TextWithOptions(
                        "CranGram",
                        Modifier::empty(),
                        text_style(17.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    ConnectionDot(conn.clone(), palette);
                },
            );
            let n1 = on_new_chat.clone();
            VectorIconButton(
                IconKind::Lock,
                IconButtonSpec::round(palette.secret_soft, palette.secret_text, 36.0),
                move || n1.call(true),
            );
            let n2 = on_new_chat.clone();
            VectorIconButton(
                IconKind::Compose,
                IconButtonSpec::round(palette.accent_soft, palette.accent_text, 36.0),
                move || n2.call(false),
            );
        },
    );
}

#[composable]
fn SearchBar(state: TextFieldState, focus: FocusRef, palette: CrangramPalette, dispatch: Dispatch) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_each(12.0, 2.0, 12.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(IconKind::Search, palette.text_muted, 16.0);
            StyledTextField(
                state,
                InputFieldSpec::single_line("Search chats… (⌘K)")
                    .with_ime_action(ImeAction::Search)
                    .with_focus(focus.clone()),
                Modifier::empty().weight(1.0),
                palette,
            );
            if !state.with_text(str::is_empty) {
                let d = dispatch.clone();
                VectorIconButton(
                    IconKind::Close,
                    IconButtonSpec::compact(palette.surface, palette.text_secondary, 32.0),
                    move || {
                        state.edit(|buf| buf.clear());
                        d.send(ClientCommand::Search(String::new()));
                    },
                );
            }
        },
    );
}

#[composable]
fn FolderTabsRow(
    folders: Vec<FolderTab>,
    active_id: i32,
    list_state: cranpose::prelude::LazyListState,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    LazyRow(
        Modifier::empty()
            .fill_max_width()
            .padding_each(0.0, 0.0, 0.0, 8.0),
        list_state,
        LazyRowSpec::new()
            .content_padding(PaddingValues::symmetric(12.0, 0.0))
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move |scope| {
            let count = folders.len();
            scope.items(count, move |idx| {
                let tab = folders[idx].clone();
                let active = tab.id == active_id;
                let d = dispatch.clone();
                Row(
                    Modifier::empty()
                        .height_in(36.0, f32::INFINITY)
                        .background(if active {
                            palette.accent
                        } else {
                            palette.surface
                        })
                        .rounded_corners(14.0)
                        .clickable(move |_: Point| d.send(ClientCommand::SelectFolder(tab.id)))
                        .padding_symmetric(12.0, 6.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        TextWithOptions(
                            tab.title.clone(),
                            Modifier::empty(),
                            text_style(
                                12.5,
                                FontWeight::SEMI_BOLD,
                                if active {
                                    palette.text_on_accent
                                } else {
                                    palette.text_secondary
                                },
                            ),
                            single_line_options(),
                        );
                        if tab.unread_count > 0 {
                            Box(
                                Modifier::empty()
                                    .background(if active {
                                        Color::from_rgba_u8(255, 255, 255, 65)
                                    } else {
                                        palette.accent_soft
                                    })
                                    .rounded_corners(8.0)
                                    .padding_symmetric(5.0, 1.0),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    Text(
                                        tab.unread_count.to_string(),
                                        Modifier::empty(),
                                        text_style(
                                            11.0,
                                            FontWeight::BOLD,
                                            if active {
                                                palette.text_on_accent
                                            } else {
                                                palette.accent_text
                                            },
                                        ),
                                    );
                                },
                            );
                        }
                    },
                );
            });
        },
    );
}

#[composable]
fn EmptyDialogsState(searching: bool, connection: &ConnectionStatus, palette: CrangramPalette) {
    let busy_label = match connection {
        ConnectionStatus::Connecting if !searching => Some("Connecting…"),
        ConnectionStatus::Syncing if !searching => Some("Syncing chats…"),
        _ => None,
    };
    let message = if searching {
        "No matching chats found"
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

#[composable]
fn DialogRow(
    dialog: DialogSummary,
    selected: bool,
    palette: CrangramPalette,
    on_click: impl Fn(ChatId) + 'static,
    on_menu: impl Fn() + 'static,
) {
    let chat_id = dialog.id;
    let bg = if selected {
        palette.selected_chat
    } else {
        Color::from_rgba_u8(0, 0, 0, 0)
    };
    let ring_color = if selected {
        palette.selected_chat
    } else {
        palette.sidebar_bg
    };
    let title_color = if selected {
        palette.text_on_accent
    } else {
        palette.text_primary
    };
    let sub_color = if selected {
        Color::from_rgba_u8(255, 255, 255, 224)
    } else {
        palette.text_secondary
    };
    let meta_color = if selected {
        Color::from_rgba_u8(255, 255, 255, 212)
    } else {
        palette.text_muted
    };
    let secret_icon_color = if selected {
        palette.text_on_accent
    } else {
        palette.secret_text
    };
    let draft_prefix_color = if selected {
        palette.text_on_accent
    } else {
        palette.accent_text
    };
    let menu_cb = Rc::new(on_menu);

    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(6.0, 1.0)
            .background(bg)
            .rounded_corners(10.0)
            .clickable(move |_: Point| on_click(chat_id))
            .padding_each(10.0, 8.0, 4.0, 8.0),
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
                                text_style(14.5, FontWeight::SEMI_BOLD, title_color),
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
                                TextWithOptions(
                                    activity.clone(),
                                    Modifier::empty().weight(1.0),
                                    text_style(
                                        13.0,
                                        FontWeight::MEDIUM,
                                        if selected {
                                            palette.text_on_accent
                                        } else {
                                            palette.accent_text
                                        },
                                    ),
                                    single_line_options(),
                                );
                            } else if let Some(draft) = draft_text {
                                let draft_owned = draft.to_string();
                                Row(
                                    Modifier::empty().weight(1.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(0.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        Text(
                                            "Draft: ",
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
                                            text_style(13.0, FontWeight::NORMAL, sub_color),
                                            single_line_options(),
                                        );
                                    },
                                );
                            } else {
                                TextWithOptions(
                                    dlg_bot.preview.clone(),
                                    Modifier::empty().weight(1.0),
                                    text_style(13.0, FontWeight::NORMAL, sub_color),
                                    single_line_options(),
                                );
                            }
                            if dlg_bot.unread_count > 0 {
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
                                Box(
                                    Modifier::empty()
                                        .background(badge_bg)
                                        .rounded_corners(10.0)
                                        .padding_symmetric(7.0, 2.0),
                                    BoxSpec::new().content_alignment(Alignment::CENTER),
                                    move || {
                                        Text(
                                            dlg_bot.unread_count.to_string(),
                                            Modifier::empty(),
                                            text_style(11.0, FontWeight::BOLD, badge_fg),
                                        );
                                    },
                                );
                            }
                        },
                    );
                },
            );
            let mc = Rc::clone(&menu_cb);
            VectorIconButton(
                IconKind::More,
                IconButtonSpec::compact(Color::from_rgba_u8(0, 0, 0, 0), meta_color, 30.0),
                move || mc(),
            );
        },
    );
}

#[composable]
fn DialogQuickActionsModal(
    dialog: DialogSummary,
    palette: CrangramPalette,
    on_dismiss: Callback,
    dispatch: Dispatch,
) {
    let chat_id = dialog.id;
    let is_archived = dialog.folder_id == 1;
    let dismiss_bg = on_dismiss.clone();
    Dialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let dlg = dialog.clone();
            let d = dispatch.clone();
            let close = on_dismiss.clone();
            Column(
                Modifier::empty()
                    .width_in(260.0, 320.0)
                    .background(palette.sidebar_bg)
                    .rounded_corners(16.0)
                    .border(
                        1.0,
                        Brush::solid(palette.divider),
                        RoundedCornerShape::uniform(16.0),
                    )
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
                    let d1 = d.clone();
                    let c1 = close.clone();
                    QuickMenuItem(
                        IconKind::Pin,
                        if dlg.pinned { "Unpin chat" } else { "Pin chat" },
                        palette,
                        move || {
                            d1.send(ClientCommand::PinDialog {
                                chat: chat_id,
                                pinned: !dlg.pinned,
                            });
                            c1.call();
                        },
                    );
                    let d2 = d.clone();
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
                            d2.send(ClientCommand::MuteDialog {
                                chat: chat_id,
                                muted: !dlg.muted,
                            });
                            c2.call();
                        },
                    );
                    let d3 = d.clone();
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
                            d3.send(ClientCommand::ArchiveDialog {
                                chat: chat_id,
                                archived: !is_archived,
                            });
                            c3.call();
                        },
                    );
                    if dlg.unread_count > 0 {
                        let d4 = d.clone();
                        let c4 = close.clone();
                        QuickMenuItem(IconKind::DoubleCheck, "Mark as read", palette, move || {
                            d4.send(ClientCommand::MarkRead {
                                chat: chat_id,
                                max_id: i64::MAX,
                            });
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

#[composable]
pub(crate) fn NewChatDialog(
    dialogs_state: MutableState<DialogsSlice>,
    highlight_secret: bool,
    palette: CrangramPalette,
    on_dismiss: Callback,
    dispatch: Dispatch,
) {
    let query_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let last_sent = remember(|| mutableStateOf(String::new())).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let list_state = rememberLazyListState();

    let query = query_state.text();
    let d_search = dispatch.clone();
    LaunchedEffect(query.clone(), async move |_| {
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            if !last_sent.get_non_reactive().is_empty() {
                last_sent.set(String::new());
                d_search.send(ClientCommand::SearchContacts(String::new()));
            }
            return;
        }
        delay(SEARCH_DEBOUNCE).await;
        if trimmed != last_sent.get_non_reactive() {
            last_sent.set(trimmed.clone());
            d_search.send(ClientCommand::SearchContacts(trimmed));
        }
    });

    let slice = dialogs_state.get();
    let contacts = slice.contacts;
    let remote_results = slice.contact_search_results;
    let searching_remote = !query_state.with_text(|t| t.trim().is_empty());

    let dismiss_bg = on_dismiss.clone();
    Dialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let dismiss_btn = on_dismiss.clone();
            let list = contacts.clone();
            let remote = remote_results.clone();
            let d_outer = dispatch.clone();
            Column(
                Modifier::empty()
                    .width_in(300.0, 440.0)
                    .height_in(220.0, 560.0)
                    .vertical_scroll(scroll, false)
                    .background(palette.sidebar_bg)
                    .rounded_corners(16.0)
                    .border(
                        1.0,
                        Brush::solid(palette.divider),
                        RoundedCornerShape::uniform(16.0),
                    )
                    .padding(18.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    let close_hdr = dismiss_btn.clone();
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
                                    "New Chat"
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
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            VectorIcon(IconKind::Search, palette.text_muted, 16.0);
                            StyledTextField(
                                query_state,
                                InputFieldSpec::single_line("Search @username or contact…")
                                    .with_ime_action(ImeAction::Search),
                                Modifier::empty().weight(1.0),
                                palette,
                            );
                        },
                    );
                    if searching_remote {
                        Text(
                            "Global results",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                        );
                        if remote.is_empty() {
                            Text(
                                "No matching users found.",
                                Modifier::empty().padding_vertical(8.0),
                                text_style(13.0, FontWeight::NORMAL, palette.text_muted),
                            );
                        } else {
                            for contact in remote.clone() {
                                let d1 = d_outer.clone();
                                let d2 = d_outer.clone();
                                let c1 = dismiss_btn.clone();
                                let c2 = dismiss_btn.clone();
                                ContactRow(
                                    contact,
                                    highlight_secret,
                                    palette,
                                    move |uid| {
                                        d1.send(ClientCommand::OpenChat(Some(ChatId::User(uid))));
                                        c1.call();
                                    },
                                    move |uid, hash| {
                                        d2.send(ClientCommand::StartSecretChat {
                                            user_id: uid,
                                            access_hash: hash,
                                        });
                                        c2.call();
                                    },
                                );
                            }
                        }
                    }
                    if !list.is_empty() {
                        Text(
                            "Contacts",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                        );
                        let items = list.clone();
                        let d_item = d_outer.clone();
                        let close_item = dismiss_btn.clone();
                        LazyColumn(
                            Modifier::empty().fill_max_width().height_in(60.0, 320.0),
                            list_state,
                            LazyColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                            move |scope| {
                                let count = items.len();
                                scope.items(count, move |idx| {
                                    let contact = items[idx].clone();
                                    let d1 = d_item.clone();
                                    let d2 = d_item.clone();
                                    let c1 = close_item.clone();
                                    let c2 = close_item.clone();
                                    ContactRow(
                                        contact,
                                        highlight_secret,
                                        palette,
                                        move |uid| {
                                            d1.send(ClientCommand::OpenChat(Some(ChatId::User(
                                                uid,
                                            ))));
                                            c1.call();
                                        },
                                        move |uid, hash| {
                                            d2.send(ClientCommand::StartSecretChat {
                                                user_id: uid,
                                                access_hash: hash,
                                            });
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
                            text_style(13.5, FontWeight::NORMAL, palette.text_muted),
                        );
                    }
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
