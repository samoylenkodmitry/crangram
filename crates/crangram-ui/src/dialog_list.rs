// Dialog list sidebar with search, folder tabs, unread badges, and new-chat picker modal.

use crangram_client::model::{
    AppSnapshot, ChatId, ClientCommand, ContactSummary, DialogSummary, FolderTab,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Color, Column, ColumnSpec, LazyColumn, LazyColumnSpec,
        LazyListScope, LazyRow, LazyRowSpec, LinearArrangement, Modifier, PaddingValues, Point,
        RoundedCornerShape, Row, RowSpec, Text, TextFieldState, TextWithOptions, VerticalAlignment,
        composable, remember, rememberLazyListState,
    },
    text::FontWeight,
    widgets::{Dialog, DialogSpec},
};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, ConnectionDot, Dispatch, FlagCallback, IconChip,
        InputFieldSpec, PillButton, StyledTextField, single_line_options,
    },
};

#[derive(Clone, PartialEq)]
pub(crate) struct DialogListActions {
    pub(crate) on_open_settings: Callback,
    pub(crate) on_open_new_chat: FlagCallback,
    pub(crate) dispatch: Dispatch,
}

#[composable]
pub(crate) fn DialogListPane(
    snapshot: AppSnapshot,
    modifier: Modifier,
    palette: CrangramPalette,
    actions: DialogListActions,
) {
    let search_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let last_sent_query = remember(|| cranpose::mutableStateOf(String::new())).with(|s| *s);
    let query = search_state.text();
    if query != last_sent_query.get() {
        last_sent_query.set(query.clone());
        actions.dispatch.send(ClientCommand::Search(query.clone()));
    }

    let showing_search = !query.trim().is_empty();
    let visible_dialogs: Vec<DialogSummary> = if showing_search {
        snapshot.search_results
    } else if snapshot.active_folder_id == 0 {
        snapshot.dialogs
    } else {
        snapshot
            .dialogs
            .into_iter()
            .filter(|d| d.folder_id == snapshot.active_folder_id)
            .collect()
    };

    let folder_list_state = rememberLazyListState();
    let dialog_list_state = rememberLazyListState();
    let on_settings = actions.on_open_settings;
    let on_new_chat = actions.on_open_new_chat;
    let dispatch = actions.dispatch;

    Column(
        modifier.fill_max_height().background(palette.sidebar_bg),
        ColumnSpec::new(),
        move || {
            DialogListHeader(
                snapshot.connection.clone(),
                palette,
                on_settings.clone(),
                on_new_chat.clone(),
            );
            SearchBar(search_state, palette, dispatch.clone());
            if !snapshot.folders.is_empty() && !showing_search {
                FolderTabsRow(
                    snapshot.folders.clone(),
                    snapshot.active_folder_id,
                    folder_list_state,
                    palette,
                    dispatch.clone(),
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
                EmptyDialogsState(showing_search, palette);
            } else {
                let rows = visible_dialogs.clone();
                let active_chat = snapshot.active_chat;
                let d_row = dispatch.clone();
                LazyColumn(
                    Modifier::empty().fill_max_width().weight(1.0),
                    dialog_list_state,
                    LazyColumnSpec::new().content_padding(PaddingValues::symmetric(0.0, 4.0)),
                    move |scope| {
                        let count = rows.len();
                        scope.items(count, move |idx| {
                            let item = rows[idx].clone();
                            let selected = active_chat == Some(item.id);
                            let d = d_row.clone();
                            DialogRow(item, selected, palette, move |chat_id| {
                                d.send(ClientCommand::OpenChat(Some(chat_id)));
                            });
                        });
                    },
                );
            }
        },
    );
}

#[composable]
fn DialogListHeader(
    connection: crangram_client::model::ConnectionStatus,
    palette: CrangramPalette,
    on_settings: Callback,
    on_new_chat: FlagCallback,
) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 10.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let conn = connection.clone();
            let s = on_settings.clone();
            IconChip(
                "☰".to_string(),
                palette.surface,
                palette.text_primary,
                34.0,
                move || s.call(),
            );
            Row(
                Modifier::empty().weight(1.0),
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
            IconChip(
                "🔒".to_string(),
                palette.secret_soft,
                palette.secret_green,
                34.0,
                move || n1.call(true),
            );
            let n2 = on_new_chat.clone();
            IconChip(
                "✎".to_string(),
                palette.accent_soft,
                palette.accent,
                34.0,
                move || n2.call(false),
            );
        },
    );
}

#[composable]
fn SearchBar(state: TextFieldState, palette: CrangramPalette, dispatch: Dispatch) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_each(12.0, 0.0, 12.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            StyledTextField(
                state,
                InputFieldSpec::single_line("Search chats…"),
                Modifier::empty().weight(1.0),
                palette,
            );
            if !state.with_text(str::is_empty) {
                let d = dispatch.clone();
                IconChip(
                    "×".to_string(),
                    palette.surface,
                    palette.text_secondary,
                    30.0,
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
            .padding_each(12.0, 0.0, 12.0, 8.0),
        list_state,
        LazyRowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move |scope| {
            let count = folders.len();
            scope.items(count, move |idx| {
                let tab = folders[idx].clone();
                let active = tab.id == active_id;
                let d = dispatch.clone();
                Row(
                    Modifier::empty()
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
                                                palette.accent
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
fn EmptyDialogsState(searching: bool, palette: CrangramPalette) {
    Box(
        Modifier::empty().fill_max_width().weight(1.0).padding(24.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                if searching {
                    "No matching chats found"
                } else {
                    "No chats yet. Tap ✎ or 🔒 to start one."
                },
                Modifier::empty(),
                text_style(13.5, FontWeight::NORMAL, palette.text_muted),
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
) {
    let chat_id = dialog.id;
    let bg = if selected {
        palette.selected_chat
    } else {
        Color::from_rgba_u8(0, 0, 0, 0)
    };
    let title_color = if selected {
        palette.text_on_accent
    } else {
        palette.text_primary
    };
    let sub_color = if selected {
        Color::from_rgba_u8(255, 255, 255, 210)
    } else {
        palette.text_secondary
    };
    let meta_color = if selected {
        Color::from_rgba_u8(255, 255, 255, 190)
    } else {
        palette.text_muted
    };
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(6.0, 2.0)
            .background(bg)
            .rounded_corners(10.0)
            .clickable(move |_: Point| on_click(chat_id))
            .padding_symmetric(10.0, 8.0),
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
                                Text(
                                    "🔒",
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.secret_green),
                                );
                            }
                            TextWithOptions(
                                dlg_top.title.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(14.5, FontWeight::SEMI_BOLD, title_color),
                                single_line_options(),
                            );
                            if dlg_top.muted {
                                Text(
                                    "🔇",
                                    Modifier::empty(),
                                    text_style(10.5, FontWeight::NORMAL, meta_color),
                                );
                            }
                            if dlg_top.pinned {
                                Text(
                                    "📌",
                                    Modifier::empty(),
                                    text_style(10.5, FontWeight::NORMAL, meta_color),
                                );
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
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let (preview, p_color) = match &dlg_bot.activity_label {
                                Some(activity) => (
                                    activity.clone(),
                                    if selected {
                                        palette.text_on_accent
                                    } else {
                                        palette.accent
                                    },
                                ),
                                None => (dlg_bot.preview.clone(), sub_color),
                            };
                            TextWithOptions(
                                preview,
                                Modifier::empty().weight(1.0),
                                text_style(13.0, FontWeight::NORMAL, p_color),
                                single_line_options(),
                            );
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
        },
    );
}

#[composable]
pub(crate) fn NewChatDialog(
    contacts: Vec<ContactSummary>,
    highlight_secret: bool,
    palette: CrangramPalette,
    on_dismiss: Callback,
    dispatch: Dispatch,
) {
    let list_state = rememberLazyListState();
    let dismiss_bg = on_dismiss.clone();
    Dialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let dismiss_btn = on_dismiss.clone();
            let list = contacts.clone();
            let d_outer = dispatch.clone();
            Column(
                Modifier::empty()
                    .width_in(300.0, 440.0)
                    .height_in(180.0, 520.0)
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
                            IconChip(
                                "×".to_string(),
                                palette.surface,
                                palette.text_secondary,
                                30.0,
                                move || close.call(),
                            );
                        },
                    );
                    if list.is_empty() {
                        Text(
                            "No contacts synced yet.",
                            Modifier::empty().padding_vertical(20.0),
                            text_style(13.5, FontWeight::NORMAL, palette.text_muted),
                        );
                    } else {
                        let items = list.clone();
                        let d_item = d_outer.clone();
                        let close_item = dismiss_btn.clone();
                        LazyColumn(
                            Modifier::empty().fill_max_width().height_in(60.0, 380.0),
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
    let on_cloud_rc = std::rc::Rc::new(on_cloud);
    let on_secret_rc = std::rc::Rc::new(on_secret);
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
            let oc = std::rc::Rc::clone(&on_cloud_rc);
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
            let os = std::rc::Rc::clone(&on_secret_rc);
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
                    palette.secret_green
                },
                Modifier::empty(),
                move || os(uid, hash),
            );
        },
    );
}
