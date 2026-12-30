// The rows of one list of chats: a folder or the results of a search.

use std::{
    cell::Cell,
    collections::BTreeSet,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    sync::Arc,
};

use coroflow::{FlowExt, MainScope};
use crangram_client::model::{ChatId, ConnectionStatus, DialogSummary, FolderTab, SearchPhase};
use cranpose::{
    AsyncImage, ImageRequest, MutableState,
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, ContentScale, DragAndDropTarget,
        DragHover, DroppedData, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope,
        LazyListState, LinearArrangement, Modifier, PaddingValues, Point, RoundedCornerShape, Row,
        RowSpec, SwipeDismissDirection, SwipeToDismiss, SwipeToDismissSpec, Text, TextWithOptions,
        VerticalAlignment, composable, key, local_focus_manager, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::{CollectFlow, Handle, snapshotFlow};

use crate::{
    chat_swipe_prefs::{ChatSwipeBackground, effective_row_swipe_direction, run_chat_swipe_action},
    data::ChatSwipeAction,
    drop_handler::{dropped_text_payload, send_dropped_items},
    icons::{IconKind, VectorIcon},
    message_view::MessagePaneDrop,
    motion::{
        CountBadge, Entrance, RowOrder, TypingDots, entering, gliding, rememberPresence,
        rememberTouch,
    },
    presentation::{ChatList, DialogListViewModel, ListPlace},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, CrangramVerticalScrollbar, GlassHairline, content_image_key,
        single_line_options,
    },
};

const FIRST_SCREEN: usize = 14;
const ROW_RADIUS: f32 = 18.0;
// A list scrolled further than this holds its rows.
const HELD_AFTER: f32 = 24.0;
// A list that moves further than this takes the focus from the search field.
const FOCUS_SLOP: f32 = 6.0;

/// What one list shows.
#[derive(Clone, PartialEq)]
pub(crate) struct DialogRowsSpec {
    pub(crate) list: ChatList,
    pub(crate) chats: Arc<[DialogSummary]>,
    pub(crate) hits: Arc<Vec<crangram_client::GlobalHit>>,
    pub(crate) next: Option<crangram_client::GlobalCursor>,
    /// The archive has a row over the other chats.
    pub(crate) archive: Option<FolderTab>,
    pub(crate) has_more: bool,
    pub(crate) loading: bool,
    /// How far the search is, in a list of results.
    pub(crate) search: Option<SearchPhase>,
    pub(crate) connection: ConnectionStatus,
}

/// What the lists of the pane share.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct DialogRowsContext {
    /// The room under the header.
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    pub(crate) active_chat: Option<ChatId>,
    pub(crate) introduced: MutableState<bool>,
    pub(crate) quick_actions: MutableState<Option<DialogSummary>>,
    pub(crate) selected_chats: MutableState<BTreeSet<ChatId>>,
    pub(crate) palette: CrangramPalette,
    pub(crate) drop: MessagePaneDrop,
    pub(crate) drop_scope: Handle<MainScope>,
    pub(crate) vm: Handle<DialogListViewModel>,
    pub(crate) swipe_right: ChatSwipeAction,
    pub(crate) swipe_left: ChatSwipeAction,
    pub(crate) available_swipe: Option<SwipeDismissDirection>,
}

/// A list of chats that comes back to the place where the reader left it.
#[composable]
pub(crate) fn DialogRows(spec: DialogRowsSpec, ctx: DialogRowsContext) {
    let DialogRowsContext { palette, vm, .. } = ctx;
    let which = spec.list;
    let list = remember(move || {
        let place = vm.get().place_of(which);
        LazyListState::new(place.row, place.offset)
    })
    .with(|list| *list);
    // The results of another query start at the top.
    if which == ChatList::Search && vm.get().place_of(which) == ListPlace::default() {
        list.scroll_to_item(0, 0.0);
    }

    let focus_manager = local_focus_manager().current();
    let last_place = remember(|| Rc::new(Cell::new(None::<ListPlace>))).with(Rc::clone);
    CollectFlow(
        (),
        snapshotFlow(move || ListPlace {
            row: list.first_visible_item_index(),
            offset: list.first_visible_item_scroll_offset(),
        })
        .distinct_until_changed(),
        move |place| {
            vm.get().on_list_scrolled(which, place);
            if let Some(last) = last_place.replace(Some(place))
                && (last.row != place.row || (last.offset - place.offset).abs() >= FOCUS_SLOP)
            {
                let _ = focus_manager.clear_focus();
            }
        },
    );

    let total = spec.chats.len() + spec.hits.len();
    let next = spec.next;
    let asked_at = remember(|| Rc::new(Cell::new(None::<usize>))).with(Rc::clone);
    let wants_more = spec.has_more && !spec.loading;
    CollectFlow(
        (wants_more, total, next),
        snapshotFlow(move || {
            list.with_layout_info(|info| info.visible_items_info.last().map(|item| item.index))
                .flatten()
        })
        .distinct_until_changed(),
        move |last_row| {
            let near_end = match last_row {
                Some(row) => row.saturating_add(10) >= total,
                None => total < 16,
            };
            if wants_more && near_end {
                if let Some(cursor) = next {
                    vm.get().on_more_results(cursor);
                } else if which != ChatList::Search && asked_at.replace(Some(total)) != Some(total)
                {
                    vm.get().on_load_more_dialogs();
                }
            }
        },
    );

    // A list keeps its first row in place when the order changes. At the top the reader wants to
    // see what came first instead, so the list stays at its start.
    let at_top = list.first_visible_item_index_non_reactive() == 0
        && list.first_visible_item_scroll_offset_non_reactive() < HELD_AFTER;
    let order = if at_top {
        RowOrder::Moves
    } else {
        RowOrder::Held
    };
    let first = spec.chats.first().map(|dialog| dialog.id);
    let last_first = remember(|| Cell::new(first));
    if last_first.with(|last| last.replace(first)) != first && at_top {
        list.scroll_to_item(0, 0.0);
    }

    if total == 0 && spec.archive.is_none() {
        Column(
            Modifier::empty()
                .fill_max_size()
                .padding_each(0.0, ctx.top, 0.0, ctx.bottom),
            ColumnSpec::new(),
            move || {
                EmptyDialogsState(spec.list, spec.search, &spec.connection, palette);
            },
        );
        return;
    }
    Box(
        Modifier::empty().fill_max_size(),
        BoxSpec::new(),
        move || {
            let spec = spec.clone();
            LazyColumn(
                Modifier::empty().fill_max_size(),
                list,
                LazyColumnSpec::new().content_padding(PaddingValues::new(
                    0.0,
                    ctx.top + 2.0,
                    0.0,
                    ctx.bottom + 8.0,
                )),
                move |scope| {
                    let archive = spec.archive.clone();
                    let above = usize::from(archive.is_some());
                    let messages = above + spec.chats.len();
                    let end = messages + spec.hits.len();
                    let hits = Arc::clone(&spec.hits);
                    let hit_keys = Arc::clone(&hits);
                    let searching = spec.list == ChatList::Search;
                    let keys = Arc::clone(&spec.chats);
                    let chats = Arc::clone(&spec.chats);
                    scope.items(
                        LazyItems::new(end + usize::from(spec.loading))
                            .key(move |idx| {
                                if idx < above {
                                    3
                                } else if idx == end {
                                    1
                                } else if idx >= messages {
                                    let hit = &hit_keys[idx - messages];
                                    let mut hash = DefaultHasher::new();
                                    (hit.dialog.id, hit.message_id).hash(&mut hash);
                                    hash.finish() << 2
                                } else {
                                    let raw = keys[idx - above].id.stable_key().cast_unsigned();
                                    (raw & ((1_u64 << 60) - 1)) << 2 | 2
                                }
                            })
                            .content_type(move |idx| {
                                if idx < above {
                                    2
                                } else if idx >= messages && idx < end {
                                    3
                                } else {
                                    u64::from(idx == end)
                                }
                            }),
                        move |idx| {
                            if idx < above {
                                if let Some(tab) = archive.clone() {
                                    ArchivedChatsRow(tab, palette, vm);
                                }
                                return;
                            }
                            if idx == end {
                                LoadMoreDialogsFooter(palette, searching);
                                return;
                            }
                            if idx >= messages {
                                if idx == messages {
                                    Text(
                                        "Messages",
                                        Modifier::empty().padding_symmetric(16.0, 6.0),
                                        text_style(
                                            13.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.accent_text,
                                        ),
                                    );
                                }
                                let hit = &hits[idx - messages];
                                key((hit.dialog.id, hit.message_id), || {
                                    ChatRow(
                                        hit.dialog.clone(),
                                        Some(hit.message_id),
                                        searching,
                                        idx,
                                        order,
                                        ctx,
                                    );
                                });
                            } else {
                                let chat = chats[idx - above].clone();
                                key(chat.id, || ChatRow(chat, None, searching, idx, order, ctx));
                            }
                            if idx + 1 < end {
                                GlassHairline(palette, 68.0, 14.0);
                            }
                        },
                    );
                },
            );
            CrangramVerticalScrollbar(
                list,
                palette,
                Modifier::empty()
                    .align(Alignment::CENTER_END)
                    .padding_each(0.0, ctx.top, 0.0, ctx.bottom),
            );
        },
    );
}

#[composable]
fn ChatRow(
    chat: DialogSummary,
    message_id: Option<i64>,
    searching: bool,
    index: usize,
    order: RowOrder,
    ctx: DialogRowsContext,
) {
    let entrance = (!ctx.introduced.get_non_reactive() && index < FIRST_SCREEN)
        .then_some(Entrance::Row(index as u8));
    let selected_set = ctx.selected_chats.get();
    let multi_select = message_id.is_none() && !selected_set.is_empty();
    let checked = multi_select && selected_set.contains(&chat.id);
    let selected = if multi_select {
        checked
    } else {
        message_id.is_none() && ctx.active_chat == Some(chat.id)
    };
    let menu_chat = message_id.is_none().then(|| chat.clone());
    DialogRow(
        chat,
        DialogRowContext {
            message_id,
            index,
            order,
            entrance,
            selected,
            selection_box: multi_select.then_some(checked),
            palette: ctx.palette,
            drop: ctx.drop,
            drop_scope: ctx.drop_scope,
            vm: ctx.vm,
            swipe_right: ctx.swipe_right,
            swipe_left: ctx.swipe_left,
            available_swipe: ctx.available_swipe,
        },
        move |chat_id| {
            if let Some(id) = message_id {
                ctx.vm.get().on_open_hit(chat_id, id);
            } else if !ctx.selected_chats.get_non_reactive().is_empty() {
                ctx.selected_chats.update(|set| {
                    if !set.remove(&chat_id) {
                        set.insert(chat_id);
                    }
                });
            } else if searching {
                ctx.vm.get().on_open_search_chat(chat_id);
            } else {
                ctx.vm.get().on_open_chat(chat_id);
            }
        },
        move || ctx.quick_actions.set(menu_chat.clone()),
    );
}

#[composable]
fn ArchivedChatsRow(tab: FolderTab, palette: CrangramPalette, vm: Handle<DialogListViewModel>) {
    let unread = tab.unread_count;
    Row(
        crate::glass::row(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(6.0, 2.0),
            14.0,
            Color(
                palette.surface.0,
                palette.surface.1,
                palette.surface.2,
                0.72,
            ),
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
fn EmptyDialogsState(
    list: ChatList,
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
    } else if list == ChatList::Folder(0) {
        "No chats yet. Start a new chat above."
    } else {
        "No chats in this folder."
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
struct DialogRowColors {
    ring: Color,
    title: Color,
    sub: Color,
    meta: Color,
    secret_icon: Color,
    draft_prefix: Color,
    drop_hover: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct DialogRowContext {
    message_id: Option<i64>,
    index: usize,
    order: RowOrder,
    entrance: Option<Entrance>,
    selected: bool,
    selection_box: Option<bool>,
    palette: CrangramPalette,
    drop: MessagePaneDrop,
    drop_scope: Handle<MainScope>,
    vm: Handle<DialogListViewModel>,
    swipe_right: ChatSwipeAction,
    swipe_left: ChatSwipeAction,
    available_swipe: Option<SwipeDismissDirection>,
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
    let row_modifier = touch.wash(
        crate::glass::selection(
            place.fill_max_width().padding_symmetric(4.0, 1.0),
            ROW_RADIUS,
            bg,
            presence,
        ),
        ROW_RADIUS,
        light,
    );
    let mut row_modifier = if let Some(id) = ctx.message_id {
        row_modifier.test_tag(format!("global-hit-{}-{id}", chat_id.stable_key()))
    } else {
        crate::list_actions::context_actions(row_modifier, chat_id, "Chat actions", on_menu)
    };
    if is_drop_hover {
        row_modifier =
            row_modifier.border(1.5, palette.accent, RoundedCornerShape::uniform(ROW_RADIUS));
    }
    if ctx.message_id.is_none() && dialog.can_post {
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
                drop.gate.get().suppress_incoming(dropped.items.len());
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
    let colors = DialogRowColors {
        ring: ring_color,
        title: title_color,
        sub: sub_color,
        meta: meta_color,
        secret_icon: secret_icon_color,
        draft_prefix: draft_prefix_color,
        drop_hover: is_drop_hover,
    };
    let row_modifier = touch
        .clickable(row_modifier, move |_: Point| on_click(chat_id))
        .padding_each(12.0, 9.0, 12.0, 9.0);
    let swipe_dir = if ctx.message_id.is_none() && ctx.selection_box.is_none() {
        effective_row_swipe_direction(ctx.available_swipe, ctx.swipe_right, ctx.swipe_left)
    } else {
        None
    };
    if let Some(direction) = swipe_dir {
        let confirm_dialog = dialog.clone();
        let bg_dialog = dialog.clone();
        let swipe_vm = ctx.vm;
        let swipe_right = ctx.swipe_right;
        let swipe_left = ctx.swipe_left;
        let spec = SwipeToDismissSpec::default()
            .with_direction(direction)
            .with_threshold_fraction(0.22)
            .with_max_offset_fraction(0.28)
            .with_confirm_dismiss(move |side| {
                run_chat_swipe_action(side, swipe_right, swipe_left, &confirm_dialog, swipe_vm);
                false
            })
            .with_background(move |side| {
                ChatSwipeBackground(side, bg_dialog.clone(), swipe_right, swipe_left, palette);
            });
        let row_dialog = dialog;
        SwipeToDismiss(
            Modifier::empty()
                .fill_max_width()
                .test_tag(format!("dialog-swipe-{}", chat_id.stable_key())),
            spec,
            || {},
            move || {
                DialogRowContent(row_dialog.clone(), ctx, row_modifier.clone(), colors);
            },
        );
    } else {
        DialogRowContent(dialog, ctx, row_modifier, colors);
    }
}

#[composable]
fn DialogRowContent(
    dialog: DialogSummary,
    ctx: DialogRowContext,
    row_modifier: Modifier,
    colors: DialogRowColors,
) {
    let selected = ctx.selected;
    let palette = ctx.palette;
    let DialogRowColors {
        ring: ring_color,
        title: title_color,
        sub: sub_color,
        meta: meta_color,
        secret_icon: secret_icon_color,
        draft_prefix: draft_prefix_color,
        drop_hover,
    } = colors;
    Row(
        row_modifier,
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let dlg = dialog.clone();
            if let Some(checked) = ctx.selection_box {
                Box(
                    Modifier::empty()
                        .size_points(22.0, 22.0)
                        .background(if checked {
                            palette.accent
                        } else {
                            palette.surface
                        })
                        .rounded_corners(11.0)
                        .test_tag(format!("dialog-select-box-{}", dlg.id.stable_key())),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            if checked { "✓" } else { "" },
                            Modifier::empty(),
                            text_style(12.0, FontWeight::BOLD, palette.text_on_accent),
                        );
                    },
                );
            }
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
                                if let Some(thumb) = dlg_bot
                                    .preview_thumb_bytes
                                    .clone()
                                    .filter(|bytes| !bytes.is_empty())
                                {
                                    let thumb_key = content_image_key("dialog-preview", &thumb);
                                    let request = ImageRequest::bytes(thumb_key, thumb.to_arc());
                                    let thumb_tag =
                                        format!("dialog-preview-thumb-{}", dlg_bot.id.stable_key());
                                    AsyncImage(
                                        request,
                                        None,
                                        Modifier::empty()
                                            .size_points(16.0, 16.0)
                                            .rounded_corners(4.0)
                                            .clip_to_bounds()
                                            .test_tag(thumb_tag),
                                        ContentScale::Crop,
                                        move || {
                                            Box(
                                                Modifier::empty()
                                                    .size_points(16.0, 16.0)
                                                    .background(palette.surface)
                                                    .rounded_corners(4.0),
                                                BoxSpec::new(),
                                                || {},
                                            );
                                        },
                                        move |_| {
                                            Box(
                                                Modifier::empty()
                                                    .size_points(16.0, 16.0)
                                                    .background(palette.surface)
                                                    .rounded_corners(4.0),
                                                BoxSpec::new(),
                                                || {},
                                            );
                                        },
                                    );
                                }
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
                            if dlg_bot.unread_reactions_count > 0 {
                                let heart_bg = if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.danger_red
                                };
                                let heart_fg = if selected {
                                    palette.danger_red
                                } else {
                                    palette.text_on_accent
                                };
                                Box(
                                    Modifier::empty()
                                        .size_points(20.0, 20.0)
                                        .background(heart_bg)
                                        .rounded_corners(10.0)
                                        .content_description(format!(
                                            "{} unread reactions",
                                            dlg_bot.unread_reactions_count
                                        ))
                                        .test_tag("dialog-unread-reactions"),
                                    BoxSpec::new().content_alignment(Alignment::CENTER),
                                    move || VectorIcon(IconKind::Heart, heart_fg, 11.0),
                                );
                            }
                            if dlg_bot.unread_mentions_count > 0 {
                                Box(
                                    Modifier::empty()
                                        .size_points(20.0, 20.0)
                                        .background(badge_bg)
                                        .rounded_corners(10.0)
                                        .content_description(format!(
                                            "{} unread mentions",
                                            dlg_bot.unread_mentions_count
                                        ))
                                        .test_tag("dialog-unread-mentions"),
                                    BoxSpec::new().content_alignment(Alignment::CENTER),
                                    move || VectorIcon(IconKind::At, badge_fg, 12.0),
                                );
                            }
                            if dlg_bot.unread_mark && dlg_bot.unread_count == 0 {
                                Box(
                                    Modifier::empty()
                                        .width(12.0)
                                        .height(12.0)
                                        .background(badge_bg)
                                        .rounded_corners(6.0)
                                        .content_description("Marked as unread")
                                        .test_tag("dialog-unread-mark"),
                                    BoxSpec::new(),
                                    || {},
                                );
                            } else {
                                CountBadge(dlg_bot.unread_count, badge_bg, badge_fg);
                            }
                        },
                    );
                },
            );
            if drop_hover {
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
fn LoadMoreDialogsFooter(palette: CrangramPalette, searching: bool) {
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
                    if !searching {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(14.0, 14.0),
                            palette.accent,
                            2.0,
                        );
                    }
                    Text(
                        if searching {
                            "Searching messages…"
                        } else {
                            "Loading more chats…"
                        },
                        Modifier::empty(),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                    );
                },
            );
        },
    );
}
