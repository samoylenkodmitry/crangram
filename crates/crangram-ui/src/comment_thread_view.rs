// Full-screen native Telegram conversation pane for a channel's linked discussion group or a single post's comments.

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
    sync::Arc,
};

use coroflow::FlowExt;
use crangram_client::{
    ChatId, ChatMessage, Discussion, DiscussionAction, DiscussionStatus, Posting,
};
use cranpose::{
    BackHandler, LaunchedEffect, TextFieldBuffer,
    clipboard_session::clipboard_write_text,
    liquid::LiquidMotion,
    prelude::{
        Alignment, AnimatedVisibility, Box, BoxSpec, BoxWithConstraints, BoxWithConstraintsScope,
        CollectEvents, Column, ColumnSpec, DragAndDropTarget, DragHover, DroppedData, Key,
        KeyEventType, LazyColumn, LazyColumnSpec, LazyItems, LazyListScope, LinearArrangement,
        Modifier, PaddingValues, Point, Row, RowSpec, Text, TextFieldState, TextWithOptions,
        UnhandledKeyEvents, VerticalAlignment, composable, fade_in, fade_out, key, remember,
        rememberClipboardPastes, rememberDragAndDropHover, rememberLazyListState,
        rememberMutableStateOf, slide_in_horizontally, slide_out_horizontally, unix_time_secs,
        window_insets,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::{
    CollectFlow, Handle, StateFlowCollect, ViewModelStoreOwner, rememberCoroutineScope,
    snapshotFlow, viewModel,
};

use crate::{
    arrivals::Arrivals,
    bubble_look::BubbleLook,
    chat_bars::{SelectionActionBar, SelectionBarProps},
    composer_assist::try_format_shortcut,
    drop_handler::{
        DropZoneOverlay, append_text_to_composer, dropped_text_payload, send_dropped_items,
    },
    header_blur::{HeaderWords, ListGrows, ListVeil},
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    live_glass::is_clear,
    media_album::{AlbumBubbleData, MediaAlbumBubble},
    media_gallery::{MediaGalleryDialog, collect_discussion_gallery_items},
    message_content::LightboxPhoto,
    message_selection::{MessageSelection, SelectedIds, currentSelection, toggle_selected_id},
    message_view::{
        CenteredPillDivider, ComposerArea, ComposerBindings, ComposerScheduleMode,
        HistoryAvailability, MessageActionsContext, MessageActionsDialog, MessageItemRow,
        MessagePaneDeps, MessagePaneDrop, MessageRowData, ScrollToBottomOverlay, TimelineItem,
        build_timeline, find_last_editable_outgoing, format_selected_copy_text, rememberEntrance,
        timeline_surface,
    },
    motion::{arriving, rememberLatest, screen_fade},
    paste_handler::{
        PasteContext, PasteOrigin, ShortcutKind, handle_clipboard_payload, try_shortcut_paste,
    },
    presentation::{ChatViewModel, ComposerMode, DiscussionViewModel},
    reading_order::ReadingOrder,
    reply_trail::{JumpOrigin, rememberReplyTrail},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, FocusRef, IdCallback, PillButton,
        PillButtonEnabled, single_line_options,
    },
};

#[derive(Clone)]
enum DiscussionEntry {
    RootPost { msg_index: usize, msg_id: i64 },
    RootAlbum { count: usize, first_msg_id: i64 },
    OriginalPost,
    Timeline(TimelineItem),
    Tail(Tail),
}

/// What stands where the next messages will come.
#[derive(Clone, PartialEq)]
enum Tail {
    Loading,
    Empty,
    Failed(String),
}

impl Tail {
    fn of(view: &Discussion) -> Option<Self> {
        match &view.status {
            DiscussionStatus::Failed(error) => Some(Self::Failed(error.clone())),
            _ if view.has_newer => Some(Self::Loading),
            DiscussionStatus::Loading if view.messages.is_empty() => Some(Self::Loading),
            DiscussionStatus::Ready if view.messages.is_empty() => Some(Self::Empty),
            _ => None,
        }
    }
}

impl DiscussionEntry {
    fn page_id(&self) -> Option<i64> {
        match self {
            Self::Timeline(TimelineItem::Message { msg_id, .. }) => Some(*msg_id),
            Self::Timeline(TimelineItem::Album { first_msg_id, .. }) => Some(*first_msg_id),
            _ => None,
        }
    }

    fn stable_key(&self, arrivals: &Arrivals) -> u64 {
        const MASK_58: u64 = (1_u64 << 58) - 1;
        match self {
            Self::RootPost { msg_id, .. } => ((msg_id.cast_unsigned() & MASK_58) << 3) | 6,
            Self::RootAlbum { first_msg_id, .. } => {
                ((first_msg_id.cast_unsigned() & MASK_58) << 3) | 7
            }
            Self::OriginalPost => 8,
            Self::Tail(_) => 9,
            Self::Timeline(item) => item.stable_key(arrivals).wrapping_add(16),
        }
    }

    fn content_type(&self) -> u64 {
        match self {
            Self::RootPost { .. } => 20,
            Self::RootAlbum { .. } => 21,
            Self::OriginalPost => 22,
            Self::Timeline(item) => item.content_type(),
            Self::Tail(_) => 23,
        }
    }
}

// The share of its width that the page slides when it opens.
const PAGE_WAY: f32 = 0.2;
// The header has one height, so the content under it never moves.
const HEADER_HEIGHT: f32 = 64.0;
const REFRESH_SIZE: f32 = 42.0;

#[composable]
pub(crate) fn DiscussionSlot(
    deps: MessagePaneDeps,
    drop: MessagePaneDrop,
    max_width_dp: f32,
    palette: CrangramPalette,
) {
    let view = deps
        .services
        .get()
        .telegram
        .discussion()
        .collectAsStateWithLifecycle()
        .get();
    let open = view.is_some();
    // The page keeps its content while it leaves.
    let shown = rememberLatest(view);
    AnimatedVisibility(
        open,
        (fade_in() + slide_in_horizontally(PAGE_WAY)).with_animation(LiquidMotion::smooth()),
        (fade_out() + slide_out_horizontally(PAGE_WAY)).with_animation(screen_fade()),
        move || {
            if let Some(view) = &shown {
                DiscussionPage(Arc::clone(view), deps, drop, max_width_dp, palette);
            }
        },
    );
}

#[composable]
fn DiscussionPage(
    view: Arc<Discussion>,
    deps: MessagePaneDeps,
    drop: MessagePaneDrop,
    max_width_dp: f32,
    palette: CrangramPalette,
) {
    let target = view.target;
    let group_chat = view
        .group_chat
        .unwrap_or(ChatId::Channel(target.channel_id));
    // The group becomes known while the page is open. The page stays.
    key(target, move || {
        ViewModelStoreOwner(move || {
            let discussion_vm = viewModel(target, move |scope| {
                DiscussionViewModel::new(scope, target, deps.services.get().telegram.clone())
            });
            let chat_vm = viewModel((target, group_chat), move |scope| {
                ChatViewModel::new_for_discussion(
                    scope,
                    target,
                    group_chat,
                    deps.services.get().telegram.clone(),
                    deps.messages.get(),
                )
            });
            DiscussionPane(
                Arc::clone(&view),
                group_chat,
                deps,
                drop,
                max_width_dp,
                palette,
                discussion_vm,
                chat_vm,
            );
        });
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "renders the full discussion conversation pane with shared chat/media/drop dependencies"
)]
#[composable]
fn DiscussionPane(
    view: Arc<Discussion>,
    group_chat: ChatId,
    deps: MessagePaneDeps,
    drop: MessagePaneDrop,
    max_width_dp: f32,
    palette: CrangramPalette,
    discussion_vm: Handle<DiscussionViewModel>,
    vm: Handle<ChatViewModel>,
) {
    let is_thread = view.target.post_id.is_some();
    let order = if is_thread {
        ReadingOrder::Down
    } else {
        ReadingOrder::Up
    };
    let root_chat = view
        .root_chat
        .unwrap_or(ChatId::Channel(view.target.channel_id));
    let busy = matches!(
        view.status,
        DiscussionStatus::Loading | DiscussionStatus::Sending
    );
    let can_send = view.posting == Posting::Allowed;
    let has_newer = view.has_newer;
    let sent = view.sent;

    let searching = vm.get().search_open().collectAsStateWithLifecycle().get();
    BackHandler(searching, move || vm.get().on_close_search(group_chat));
    let ui_state = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let composer_mode = vm.get().composer_mode().collectAsStateWithLifecycle().get();
    let highlighted_msg = vm
        .get()
        .highlighted_msg_id()
        .collectAsStateWithLifecycle()
        .get();
    let voice_speed = ui_state.messages.voice_playback_speed;
    let message_read_by = ui_state.messages.message_read_by;
    let recording = ui_state.recording;

    let draft_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let edit_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let last_edit = rememberMutableStateOf(|| None::<i64>);
    let composer_state = match &composer_mode {
        ComposerMode::Edit {
            message_id,
            original,
            ..
        } => {
            if last_edit.get_non_reactive() != Some(*message_id) {
                edit_state.set_text(original.clone());
                last_edit.set(Some(*message_id));
            }
            edit_state
        }
        ComposerMode::Normal | ComposerMode::Reply { .. } | ComposerMode::External(_) => {
            if last_edit.get_non_reactive().is_some() {
                last_edit.set(None);
            }
            draft_state
        }
    };

    let submitted = rememberMutableStateOf(|| {
        None::<(u64, u64, ComposerMode, crangram_client::SendDeliveryMode)>
    });
    // Set while the newest page loads for a reader who asked for it.
    let to_newest = rememberMutableStateOf(|| false);
    // Clear the comment composer only after Telegram acknowledges delivery while unchanged.
    let failed = matches!(view.status, DiscussionStatus::Failed(_));
    LaunchedEffect((sent, failed), async move |_| {
        if let Some((previous, revision, mode, delivery)) = submitted.get_non_reactive()
            && previous < sent
        {
            if draft_state.text_revision() == revision
                && vm.get().on_comment_confirmed(group_chat, &mode, delivery)
            {
                draft_state.edit(TextFieldBuffer::clear);
            }
            submitted.set(None);
            to_newest.set(has_newer);
        } else if failed {
            submitted.set(None);
        }
    });

    let selected_msg = rememberMutableStateOf(|| None::<MessageSelection>);
    let selected_ids = rememberMutableStateOf(SelectedIds::default);
    let revealed_spoilers = rememberMutableStateOf(BTreeSet::<i64>::new);
    let lightbox_photo = rememberMutableStateOf(|| None::<LightboxPhoto>);
    let show_emojis = rememberMutableStateOf(|| false);
    let show_attach = rememberMutableStateOf(|| false);
    let pane_drag_hover = rememberMutableStateOf(|| None::<DragHover>);
    let unseen_below = rememberMutableStateOf(|| 0_u32);
    let last_tail_id = rememberMutableStateOf(|| None::<i64>);
    let composer_focus = remember(FocusRef::new).with(Clone::clone);
    let list_state = rememberLazyListState();
    let trail = rememberReplyTrail(view.target, list_state);
    let page_target = trail.page_target();
    let drop_scope = rememberCoroutineScope();
    let global_drag_hover = rememberDragAndDropHover().value();

    let messages_arc: Arc<[ChatMessage]> = Arc::from(view.messages.as_slice());
    let root_arc: Arc<[ChatMessage]> = Arc::from(view.root_messages.as_slice());
    let tail_outgoing = messages_arc.last().is_some_and(|m| m.outgoing);
    let arrivals = remember(|| Rc::new(RefCell::new(Arrivals::default()))).with(Rc::clone);
    arrivals
        .borrow_mut()
        .observe(messages_arc.iter().map(|message| message.id));

    // The newest bubble. It keeps this id when the server confirms the message.
    let tail = messages_arc
        .last()
        .map(|message| arrivals.borrow().first_id(message.id));
    // The rest of a history comes page by page. Its messages did not arrive now.
    let paging = remember(|| Rc::new(Cell::new(has_newer))).with(Rc::clone);
    let from_page = paging.replace(has_newer) || page_target.is_some();
    LaunchedEffect(tail, async move |_| {
        let prev = last_tail_id.get_non_reactive();
        last_tail_id.set(tail);
        if prev.is_some() && prev != tail && !from_page && !searching {
            let total = list_state.total_items_count_non_reactive();
            if tail_outgoing || order.near_newest(list_state, total) {
                trail.show_row(order.newest_row(total), 0.0);
                unseen_below.set(0);
            } else {
                unseen_below.set(unseen_below.get_non_reactive().saturating_add(1));
            }
        }
    });

    let pending_text_val = drop
        .pending_text
        .get()
        .filter(|(target_chat, _)| *target_chat == group_chat)
        .map(|(_, text)| text);
    let cf_drop = composer_focus.clone();
    CollectFlow(
        (group_chat, pending_text_val.clone()),
        coroflow::flow(async move |emitter| {
            if let Some(text) = pending_text_val {
                emitter.emit(text).await;
            }
        }),
        move |text| {
            append_text_to_composer(composer_state, &text, &cf_drop);
            drop.pending_text.set(None);
        },
    );

    let accepts_paste = can_send && !searching;
    let paste_ctx = PasteContext {
        chat_id: group_chat,
        scope: drop_scope,
        composer_state,
        composer_focus: composer_focus.clone(),
        vm,
    };
    let paste_events_ctx = paste_ctx.clone();
    CollectEvents(
        rememberClipboardPastes(),
        (group_chat, accepts_paste, composer_state.id()),
        move |data| {
            if accepts_paste && !vm.get().chat_info_open() {
                let _ = handle_clipboard_payload(
                    data,
                    PasteOrigin::PlatformEvent,
                    ShortcutKind::NonNative,
                    &paste_events_ctx,
                );
            }
        },
    );

    let unhandled_paste_ctx = paste_ctx.clone();
    UnhandledKeyEvents(move |event| {
        if vm.get().chat_info_open() || deps.media_vm.get().state().value().active_video.is_some() {
            return false;
        }
        if searching {
            if event.type_() == KeyEventType::KeyDown && event.key() == Key::Escape {
                vm.get().on_close_search(group_chat);
                return true;
            }
            return false;
        }
        if accepts_paste
            && try_shortcut_paste(event, PasteOrigin::PaneShortcut, &unhandled_paste_ctx)
        {
            return true;
        }
        if can_send && try_format_shortcut(event, composer_state) {
            return true;
        }
        if event.type_() != KeyEventType::KeyDown || event.key() != Key::Escape {
            return false;
        }
        if !selected_ids.get_non_reactive().ids.is_empty() {
            selected_ids.set(SelectedIds::default());
            return true;
        }
        if lightbox_photo.get_non_reactive().is_some() {
            lightbox_photo.set(None);
            return true;
        }
        if selected_msg.get_non_reactive().is_some() {
            selected_msg.set(None);
            return true;
        }
        if vm.get().is_recording_voice() {
            vm.get().on_cancel_voice_recording();
            return true;
        }
        if !matches!(vm.get().composer_mode().value(), ComposerMode::Normal) {
            vm.get().on_clear_composer_mode();
            return true;
        }
        discussion_vm.get().on_action(DiscussionAction::Close);
        true
    });

    let now_unix = unix_time_secs() as i64;
    let history_avail = if view.has_older {
        HistoryAvailability::HasMore
    } else {
        HistoryAvailability::Exhausted
    };
    let mut entries = Vec::new();
    if is_thread {
        if root_arc.len() >= 2 && root_arc[0].grouped_id.is_some() {
            entries.push(DiscussionEntry::RootAlbum {
                count: root_arc.len(),
                first_msg_id: root_arc[0].id,
            });
        } else {
            for (idx, root_msg) in root_arc.iter().enumerate() {
                entries.push(DiscussionEntry::RootPost {
                    msg_index: idx,
                    msg_id: root_msg.id,
                });
            }
        }
        entries.push(DiscussionEntry::OriginalPost);
    }
    for item in build_timeline(&messages_arc, None, history_avail, now_unix, None) {
        entries.push(DiscussionEntry::Timeline(item));
    }
    entries.extend(Tail::of(&view).map(DiscussionEntry::Tail));
    let entries = Rc::new(entries);
    let total_items = entries.len();
    let has_older = view.has_older;
    let failed = matches!(view.status, DiscussionStatus::Failed(_));

    LaunchedEffect(
        (to_newest.get(), has_newer, failed, total_items),
        async move |_| {
            if to_newest.get_non_reactive() && (failed || !has_newer) {
                to_newest.set(false);
                unseen_below.set(0);
                if !failed {
                    // Other messages stand here now, so there is no way to glide along.
                    list_state.scroll_to_item(order.newest_row(total_items), 0.0);
                }
            }
        },
    );
    let on_newest = Rc::new(move || {
        if has_newer {
            to_newest.set(true);
            discussion_vm.get().on_action(DiscussionAction::Latest);
        } else {
            trail.show_row(order.newest_row(total_items), 0.0);
            unseen_below.set(0);
        }
    });

    // The end of the list that was asked for last, and the number of entries at that time.
    let asked = rememberMutableStateOf(|| None::<(ReadingOrder, usize)>);
    CollectFlow(
        (
            view.target,
            (has_older, has_newer),
            (busy, page_target),
            total_items,
        ),
        snapshotFlow(move || ReadingOrder::visible(list_state)).distinct_until_changed(),
        move |rows| {
            if unseen_below.get_non_reactive() > 0 && order.near_newest(list_state, total_items) {
                unseen_below.set(0);
            }
            if busy || failed || page_target.is_some() || to_newest.get_non_reactive() {
                return;
            }
            let (end, action) = if has_newer && order.wants_newer(rows, total_items) {
                (ReadingOrder::Down, DiscussionAction::Newer)
            } else if has_older && order.wants_older(rows, total_items) {
                (ReadingOrder::Up, DiscussionAction::Older)
            } else {
                return;
            };
            if asked.get_non_reactive() != Some((end, total_items)) {
                asked.set(Some((end, total_items)));
                discussion_vm.get().on_action(action);
            }
        },
    );

    let bubble_max_w = BubbleLook::current().widest(max_width_dp);
    let page_row = page_target.and_then(|id| {
        entries
            .iter()
            .position(|entry| match entry {
                DiscussionEntry::Timeline(item) => item.contains_message(id, &messages_arc),
                _ => false,
            })
            .map(|pos| order.swap(pos, total_items))
    });
    let page_entries = Rc::clone(&entries);
    let page_keys = Rc::clone(&arrivals);
    LaunchedEffect(
        (view.target, page_target, page_row, (busy, failed)),
        async move |_| {
            let Some(id) = page_target else { return };
            if let Some(row) = page_row {
                let highlight = trail.page_loaded(id, row, |key| {
                    let keys = page_keys.borrow();
                    page_entries
                        .iter()
                        .position(|item| item.stable_key(&keys) == key)
                        .map(|pos| order.swap(pos, total_items))
                });
                if highlight {
                    vm.get().on_highlight_message(id);
                }
            } else if !busy && trail.begin_page(id) {
                discussion_vm
                    .get()
                    .on_action(DiscussionAction::ShowReply(id));
            } else if failed {
                trail.page_failed();
            }
        },
    );
    let entries_jump = Rc::clone(&entries);
    let msgs_jump = Arc::clone(&messages_arc);
    let jump = move |reply_id: i64, origin| {
        if let Some(pos) = entries_jump.iter().position(|entry| match entry {
            DiscussionEntry::Timeline(item) => item.contains_message(reply_id, &msgs_jump),
            DiscussionEntry::RootPost { msg_id, .. } => {
                root_chat == group_chat && *msg_id == reply_id
            }
            _ => false,
        }) {
            let row = order.swap(pos, entries_jump.len());
            trail.request(reply_id, origin);
            trail.loaded(reply_id, row);
            vm.get().on_highlight_message(reply_id);
        } else if origin == JumpOrigin::Reply && reply_id > 0 && i32::try_from(reply_id).is_ok() {
            let first = list_state
                .first_visible_item_index_non_reactive()
                .min(total_items.saturating_sub(1));
            let source = (first..total_items)
                .chain((0..first).rev())
                .find_map(|row| entries_jump[order.swap(row, total_items)].page_id());
            if let Some(source) = source {
                trail.request_page(reply_id, source);
            }
        }
    };
    let track_jump = jump.clone();
    CollectFlow(
        (view.target, group_chat),
        deps.media_vm.get().comment_jumps(),
        move |(chat, id)| {
            if chat == group_chat {
                vm.get().on_close_search(group_chat);
                track_jump(id, JumpOrigin::Navigation);
            }
        },
    );

    let focus = view.search_focus;
    let focus_jump = jump.clone();
    LaunchedEffect(focus, async move |_| {
        if let Some(id) = focus {
            vm.get().on_thread_focus_shown(group_chat);
            focus_jump(id, JumpOrigin::Navigation);
        }
    });

    let msgs_up = Arc::clone(&messages_arc);
    let on_up_empty = Callback::new(move || {
        if let Some(target) = find_last_editable_outgoing(&msgs_up, group_chat) {
            vm.get().on_set_composer_mode(ComposerMode::Edit {
                message_id: target.id,
                original: crangram_client::format_mentions_as_markdown(
                    &target.text,
                    &target.entities,
                ),
                has_replaceable_media: target.can_replace_media(group_chat),
            });
        }
    });

    let source = selected_msg
        .get()
        .as_ref()
        .map(MessageSelection::chat)
        .or_else(|| selected_ids.get().chat)
        .unwrap_or(group_chat);
    let is_root = source == root_chat
        && (root_chat != group_chat
            || root_arc.iter().any(|post| match selected_msg.get() {
                Some(MessageSelection::Actions(_, id)) => post.id == id,
                Some(MessageSelection::Forward(_, ids)) => {
                    ids.iter().any(|id| post.id == i64::from(*id))
                }
                Some(MessageSelection::Delete(review)) => review.ids.contains(&post.id),
                None => selected_ids.get().contains(source, post.id),
            }));
    let scopes = vm
        .get()
        .deletion_scopes()
        .collectAsStateWithLifecycle()
        .get();
    let deletion = if is_root {
        crangram_client::MessageDeletionRights::default()
    } else {
        scopes.for_chat(group_chat)
    };
    let rows = if is_root { &root_arc } else { &messages_arc };
    let selection = currentSelection(selected_msg, selected_ids, source, rows);
    let action_message = match &selection {
        Some(MessageSelection::Actions(_, id)) => rows.iter().find(|m| m.id == *id).cloned(),
        _ => None,
    };

    let active_drop_hover = if can_send {
        pane_drag_hover
            .get()
            .or_else(|| global_drag_hover.filter(|hover| hover.position.is_none()))
    } else {
        None
    };

    let mut root_modifier = Modifier::empty()
        .fill_max_size()
        .test_tag("discussion-pane");
    if accepts_paste {
        root_modifier = root_modifier.on_preview_key_event(move |event| {
            !vm.get().chat_info_open()
                && try_shortcut_paste(event, PasteOrigin::FocusedComposer, &paste_ctx)
        });
    }
    if can_send {
        let cf_drop_target = composer_focus.clone();
        let drop_gate = drop.gate;
        let target_dnd = DragAndDropTarget::new()
            .on_entered(move |payload| {
                if let Some(hover) = payload.downcast_ref::<DragHover>() {
                    pane_drag_hover.set(Some(hover.clone()));
                }
            })
            .on_moved(move |payload, _| {
                if let Some(hover) = payload.downcast_ref::<DragHover>() {
                    pane_drag_hover.set(Some(hover.clone()));
                }
            })
            .on_exited(move |_| {
                pane_drag_hover.set(None);
            })
            .on_drop(move |payload, _| {
                pane_drag_hover.set(None);
                let Some(dropped) = payload.downcast_ref::<DroppedData>() else {
                    return false;
                };
                drop_gate.get().mark_handled();
                drop_gate.get().suppress_incoming(dropped.items.len());
                if !dropped.items.is_empty() {
                    send_dropped_items(
                        drop_scope,
                        group_chat,
                        dropped.items.clone(),
                        move |chat, name, mime, bytes| {
                            vm.get().on_send_attachment(chat, name, mime, bytes);
                        },
                    );
                } else if let Some(text) = dropped_text_payload(dropped) {
                    append_text_to_composer(composer_state, &text, &cf_drop_target);
                }
                true
            });
        root_modifier = root_modifier.drag_and_drop_target(target_dnd);
    }

    let send_override = Callback::new(move || {
        if busy || !vm.get().connection().value().can_submit_message() {
            return;
        }
        let text = composer_state.text();
        if text.trim().is_empty() {
            return;
        }
        let mode = vm.get().composer_mode().value();
        if !matches!(mode, ComposerMode::Edit { .. }) {
            submitted.set(Some((
                sent,
                draft_state.text_revision(),
                mode,
                vm.get().delivery_mode().value(),
            )));
        }
        if vm.get().on_submit_composer(group_chat, &text, None) {
            composer_state.edit(TextFieldBuffer::clear);
        }
    });

    let view_col = Arc::clone(&view);
    let entries_col = Rc::clone(&entries);
    let msgs_col = Arc::clone(&messages_arc);
    let root_col = Arc::clone(&root_arc);
    let composer_mode_col = composer_mode;
    let composer_focus_col = composer_focus;
    let on_up_col = on_up_empty;
    let jump_col = IdCallback::new(move |id| jump(id, JumpOrigin::Reply));
    let send_col = send_override;
    let drop_title = if view.title.is_empty() {
        "Discussion".to_owned()
    } else {
        view.title.clone()
    };

    let bottom_overlay_size = rememberMutableStateOf(|| cranpose::prelude::Size::ZERO);
    let insets = window_insets();
    let safe_top = insets.safe_area.top;
    let safe_bottom = insets.safe_area.bottom.max(insets.ime.bottom);
    let search_size = rememberMutableStateOf(|| cranpose::prelude::Size::ZERO);
    let top_chrome_h = safe_top
        + if searching {
            search_size.get().height
        } else {
            HEADER_HEIGHT
        };
    let bottom_chrome_h = bottom_overlay_size.get().height.max(safe_bottom);

    // The keyboard takes room at the bottom. A reader at the end of a thread stays there.
    let keyboard = insets.ime.bottom;
    let keyboard_before = remember(|| Rc::new(Cell::new(keyboard))).with(Rc::clone);
    let holds_end = !searching
        && order == ReadingOrder::Down
        && keyboard > keyboard_before.replace(keyboard)
        && !list_state.can_scroll_forward_non_reactive();
    LaunchedEffect(keyboard.to_bits(), async move |_| {
        if holds_end {
            list_state.scroll_to_item(order.newest_row(total_items), 0.0);
        }
    });

    Box(root_modifier, BoxSpec::new(), move || {
        crate::wallpaper::Wallpaper(palette);
        let view_hdr = Arc::clone(&view_col);
        let entries_list = Rc::clone(&entries_col);
        let arrivals_list = Rc::clone(&arrivals);
        let msgs_list = Arc::clone(&msgs_col);
        let root_list = Arc::clone(&root_col);
        let msgs_sel = if is_root {
            Arc::clone(&root_col)
        } else {
            Arc::clone(&msgs_col)
        };
        let mode_c = composer_mode_col.clone();
        let focus_c = composer_focus_col.clone();
        let up_c = on_up_col.clone();
        let jump_c = jump_col.clone();
        let send_c = send_col.clone();
        let newest_c = Rc::clone(&on_newest);

        Box(
            timeline_surface(Some(group_chat), top_chrome_h, bottom_chrome_h),
            BoxSpec::new(),
            move || {
                let entries_lazy = Rc::clone(&entries_list);
                let arrivals_lazy = Rc::clone(&arrivals_list);
                let msgs_lazy = Arc::clone(&msgs_list);
                let root_lazy = Arc::clone(&root_list);
                let jump_lazy = jump_c.clone();
                let on_newest = Rc::clone(&newest_c);

                LazyColumn(
                    Modifier::empty().fill_max_size(),
                    list_state,
                    LazyColumnSpec::new()
                        .reverse_layout(order == ReadingOrder::Up)
                        .content_padding(PaddingValues::new(
                            14.0,
                            top_chrome_h + 4.0,
                            14.0,
                            bottom_chrome_h + 6.0,
                        )),
                    move |scope| {
                        let ent_key = Rc::clone(&entries_lazy);
                        let arrivals_key = Rc::clone(&arrivals_lazy);
                        let arrivals_body = Rc::clone(&arrivals_lazy);
                        let ent_type = Rc::clone(&entries_lazy);
                        let ent_body = Rc::clone(&entries_lazy);
                        let msgs_body = Arc::clone(&msgs_lazy);
                        let root_body = Arc::clone(&root_lazy);
                        scope.items(
                            LazyItems::new(total_items)
                                .key(move |row| {
                                    ent_key[order.swap(row, total_items)]
                                        .stable_key(&arrivals_key.borrow())
                                })
                                .content_type(move |row| {
                                    ent_type[order.swap(row, total_items)].content_type()
                                }),
                            move |row| {
                                let entry = ent_body[order.swap(row, total_items)].clone();
                                match entry {
                                    DiscussionEntry::RootPost { msg_index, .. } => {
                                        let Some(msg) = root_body.get(msg_index).cloned() else {
                                            return;
                                        };
                                        let jump_msg = jump_lazy.clone();
                                        Box(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .padding_vertical(4.0),
                                            BoxSpec::new(),
                                            move || {
                                                MessageItemRow(
                                                    MessageRowData {
                                                        interrupted_edit: None,
                                                        chat_id: root_chat,
                                                        inbox_reply: false,
                                                        msg: msg.clone(),
                                                        is_group: false,
                                                        show_sender_avatar: false,
                                                        grouped_with_prev: false,
                                                        grouped_with_next: false,
                                                        highlighted: highlighted_msg
                                                            == Some(msg.id),
                                                        checked: selected_ids
                                                            .get()
                                                            .contains(root_chat, msg.id),
                                                        bubble_max_w,
                                                        media_vm: deps.media_vm,
                                                        voice_speed,
                                                        selected_msg,
                                                        selected_ids,
                                                        on_reply: None,
                                                        on_quick_react: None,
                                                    },
                                                    revealed_spoilers,
                                                    lightbox_photo,
                                                    jump_msg.clone(),
                                                    palette,
                                                    vm,
                                                );
                                            },
                                        );
                                    }
                                    DiscussionEntry::RootAlbum { count, .. } => {
                                        let slice = &root_body[..count.min(root_body.len())];
                                        let album_items: Arc<[ChatMessage]> = Arc::from(slice);
                                        let open_actions = IdCallback::new(move |msg_id| {
                                            if selected_ids.get_non_reactive().ids.is_empty() {
                                                selected_msg.set(Some(MessageSelection::Actions(
                                                    root_chat, msg_id,
                                                )));
                                            } else {
                                                toggle_selected_id(selected_ids, root_chat, msg_id);
                                            }
                                        });
                                        Box(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .padding_vertical(4.0),
                                            BoxSpec::new(),
                                            move || {
                                                MediaAlbumBubble(
                                                    AlbumBubbleData {
                                                        chat_id: root_chat,
                                                        items: Arc::clone(&album_items),
                                                        interrupted_edits: Arc::default(),
                                                        is_group: false,
                                                        grouped_with_prev: false,
                                                        grouped_with_next: false,
                                                        highlighted: false,
                                                        bubble_max_w,
                                                        media_vm: deps.media_vm,
                                                        on_open_actions: open_actions.clone(),
                                                    },
                                                    revealed_spoilers,
                                                    lightbox_photo,
                                                    palette,
                                                    vm,
                                                );
                                            },
                                        );
                                    }
                                    DiscussionEntry::OriginalPost => {
                                        Box(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .padding_vertical(4.0),
                                            BoxSpec::new().content_alignment(Alignment::CENTER),
                                            move || {
                                                PillButton(
                                                    "View original post".into(),
                                                    palette.accent_soft,
                                                    palette.accent_text,
                                                    Modifier::empty()
                                                        .test_tag("discussion-original-post"),
                                                    move || {
                                                        discussion_vm.get().on_action(
                                                            DiscussionAction::ShowOriginalPost,
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                    }
                                    DiscussionEntry::Tail(tail) => {
                                        TailRow(tail, is_thread, palette);
                                    }
                                    DiscussionEntry::Timeline(TimelineItem::LoadOlder) => {
                                        Box(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .padding_vertical(4.0),
                                            BoxSpec::new().content_alignment(Alignment::CENTER),
                                            move || {
                                                PillButtonEnabled(
                                                    "Load older".into(),
                                                    palette.surface,
                                                    palette.accent_text,
                                                    !busy,
                                                    Modifier::empty(),
                                                    move || {
                                                        discussion_vm
                                                            .get()
                                                            .on_action(DiscussionAction::Older);
                                                    },
                                                );
                                            },
                                        );
                                    }
                                    DiscussionEntry::Timeline(TimelineItem::DateDivider {
                                        label,
                                        ..
                                    }) => {
                                        CenteredPillDivider(label, palette);
                                    }
                                    DiscussionEntry::Timeline(
                                        TimelineItem::UnreadDivider | TimelineItem::Sponsored(_),
                                    ) => {}
                                    DiscussionEntry::Timeline(TimelineItem::Album {
                                        start_index,
                                        count,
                                        first_msg_id,
                                        last_msg_id,
                                        grouped_with_prev,
                                        grouped_with_next,
                                    }) => {
                                        let end = (start_index + count).min(msgs_body.len());
                                        let Some(slice) = msgs_body.get(start_index..end) else {
                                            return;
                                        };
                                        let arrives = slice.last().and_then(|last| {
                                            rememberEntrance(&arrivals_body, last)
                                        });
                                        let album_items: Arc<[ChatMessage]> = Arc::from(slice);
                                        let top_gap =
                                            BubbleLook::current().gap_before(grouped_with_prev);
                                        let is_highlighted = highlighted_msg.is_some_and(|id| {
                                            id >= first_msg_id && id <= last_msg_id
                                        });
                                        let is_selected = {
                                            let sel = selected_ids.get();
                                            slice.iter().any(|m| sel.contains(group_chat, m.id))
                                        };
                                        let on_open_actions = IdCallback::new(move |msg_id| {
                                            if !selected_ids.get_non_reactive().ids.is_empty() {
                                                toggle_selected_id(
                                                    selected_ids,
                                                    group_chat,
                                                    msg_id,
                                                );
                                            } else {
                                                selected_msg.set(Some(MessageSelection::Actions(
                                                    group_chat, msg_id,
                                                )));
                                                vm.get()
                                                    .on_load_message_read_by(group_chat, msg_id);
                                            }
                                        });
                                        Box(
                                            arriving(Modifier::empty(), arrives)
                                                .fill_max_width()
                                                .padding_each(0.0, top_gap, 0.0, 0.0),
                                            BoxSpec::new(),
                                            move || {
                                                MediaAlbumBubble(
                                                    AlbumBubbleData {
                                                        chat_id: group_chat,
                                                        items: Arc::clone(&album_items),
                                                        interrupted_edits: Arc::default(),
                                                        is_group: true,
                                                        grouped_with_prev,
                                                        grouped_with_next,
                                                        highlighted: is_highlighted || is_selected,
                                                        bubble_max_w,
                                                        media_vm: deps.media_vm,
                                                        on_open_actions: on_open_actions.clone(),
                                                    },
                                                    revealed_spoilers,
                                                    lightbox_photo,
                                                    palette,
                                                    vm,
                                                );
                                            },
                                        );
                                    }
                                    DiscussionEntry::Timeline(TimelineItem::Message {
                                        msg_index,
                                        grouped_with_prev,
                                        grouped_with_next,
                                        ..
                                    }) => {
                                        let Some(msg) = msgs_body.get(msg_index).cloned() else {
                                            return;
                                        };
                                        let top_gap =
                                            BubbleLook::current().gap_before(grouped_with_prev);
                                        let is_highlighted = highlighted_msg == Some(msg.id);
                                        let is_checked =
                                            selected_ids.get().contains(group_chat, msg.id);
                                        let arrives = rememberEntrance(&arrivals_body, &msg);
                                        let jump_msg = jump_lazy.clone();
                                        Box(
                                            arriving(Modifier::empty(), arrives)
                                                .fill_max_width()
                                                .padding_each(0.0, top_gap, 0.0, 0.0),
                                            BoxSpec::new(),
                                            move || {
                                                MessageItemRow(
                                                    MessageRowData {
                                                        interrupted_edit: None,
                                                        chat_id: group_chat,
                                                        inbox_reply: false,
                                                        msg: msg.clone(),
                                                        is_group: true,
                                                        show_sender_avatar: true,
                                                        grouped_with_prev,
                                                        grouped_with_next,
                                                        highlighted: is_highlighted || is_checked,
                                                        checked: is_checked,
                                                        bubble_max_w,
                                                        media_vm: deps.media_vm,
                                                        voice_speed,
                                                        selected_msg,
                                                        selected_ids,
                                                        on_reply: None,
                                                        on_quick_react: None,
                                                    },
                                                    revealed_spoilers,
                                                    lightbox_photo,
                                                    jump_msg.clone(),
                                                    palette,
                                                    vm,
                                                );
                                            },
                                        );
                                    }
                                }
                            },
                        );
                    },
                );
                CrangramVerticalScrollbar(
                    list_state,
                    palette,
                    Modifier::empty().align(Alignment::CENTER_END).padding_each(
                        0.0,
                        top_chrome_h,
                        0.0,
                        bottom_chrome_h,
                    ),
                );
                let rows = Rc::clone(&entries_list);
                let keys = Rc::clone(&arrivals_list);
                Box(
                    Modifier::empty().align(Alignment::BOTTOM_END).padding_each(
                        0.0,
                        0.0,
                        0.0,
                        bottom_chrome_h,
                    ),
                    BoxSpec::new(),
                    move || {
                        let on_newest = Rc::clone(&on_newest);
                        let rows = Rc::clone(&rows);
                        let keys = Rc::clone(&keys);
                        ScrollToBottomOverlay(
                            list_state,
                            order,
                            trail,
                            move |key| {
                                let arrivals = keys.borrow();
                                rows.iter()
                                    .position(|item| item.stable_key(&arrivals) == key)
                                    .map(|pos| order.swap(pos, rows.len()))
                            },
                            unseen_below.get(),
                            palette,
                            move || on_newest(),
                        );
                    },
                );
            },
        );

        ListVeil(list_state, ListGrows::Down, HeaderWords::title(safe_top));

        let view_top = Arc::clone(&view_hdr);
        Box(
            Modifier::empty()
                .fill_max_width()
                .align(Alignment::TOP_CENTER)
                .padding_each(0.0, safe_top, 0.0, 0.0),
            BoxSpec::new(),
            move || {
                if searching {
                    let results = view_top.search.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .padding_each(0.0, 0.0, 0.0, safe_bottom)
                            .report_size_state(search_size),
                        ColumnSpec::new(),
                        move || {
                            crate::chat_bars::InChatSearchBar(
                                group_chat,
                                results.clone(),
                                IdCallback::new(move |id| {
                                    discussion_vm
                                        .get()
                                        .on_action(DiscussionAction::ShowMatch(id));
                                }),
                                palette,
                                vm,
                            );
                        },
                    );
                    return;
                }
                DiscussionHeader(
                    Arc::clone(&view_top),
                    group_chat,
                    is_thread,
                    busy,
                    palette,
                    discussion_vm,
                    vm,
                );
            },
        );

        let view_bot = Arc::clone(&view_hdr);
        let draft_jump = jump_col.clone();
        let recording_bot = recording.clone();
        Column(
            Modifier::empty()
                .fill_max_width()
                .align(Alignment::BOTTOM_CENTER)
                .padding_each(
                    0.0,
                    if show_attach.get() { top_chrome_h } else { 0.0 },
                    0.0,
                    0.0,
                )
                .report_size_state(bottom_overlay_size),
            ColumnSpec::new(),
            move || {
                if searching && !recording_bot.recording_voice {
                    return;
                }
                let active_selection = selected_ids.get().ids;
                if !active_selection.is_empty() {
                    let selected_count = active_selection.len();
                    let copy_text = format_selected_copy_text(&msgs_sel, &active_selection);
                    let can_copy = !copy_text.is_empty();
                    let forward_ids: Vec<i32> = msgs_sel
                        .iter()
                        .filter(|m| active_selection.contains(&m.id))
                        .filter_map(|m| m.forward_id(source))
                        .collect();
                    let can_forward = !forward_ids.is_empty();
                    let review = crate::message_removal::Removal::prepare(
                        group_chat,
                        vm,
                        deletion,
                        msgs_sel.iter().filter(|m| active_selection.contains(&m.id)),
                    )
                    .filter(|review| review.ids.len() == selected_count);
                    let can_delete = review.is_some();
                    SelectionActionBar(
                        SelectionBarProps {
                            selected_count,
                            can_copy,
                            can_forward,
                            can_delete,
                            on_copy: Callback::new(move || {
                                clipboard_write_text(&copy_text);
                                selected_ids.set(SelectedIds::default());
                            }),
                            on_forward: Callback::new(move || {
                                selected_msg.set(Some(MessageSelection::Forward(
                                    source,
                                    forward_ids.clone(),
                                )));
                                selected_ids.set(SelectedIds::default());
                            }),
                            on_delete: Callback::new(move || {
                                selected_msg.set(review.clone().map(MessageSelection::Delete));
                            }),
                            on_cancel: Callback::new(move || {
                                selected_ids.set(SelectedIds::default());
                            }),
                        },
                        palette,
                    );
                } else if matches!(view_bot.posting, Posting::Unknown | Posting::Allowed) {
                    // The input is here from the start. It sends when Telegram has answered.
                    ComposerArea(
                        ComposerBindings {
                            chat_id: group_chat,
                            composer_state,
                            composer_mode: mode_c.clone(),
                            composer_focus: focus_c.clone(),
                            on_up_empty: up_c.clone(),
                            on_open_reply: draft_jump.clone(),
                            show_emojis,
                            show_attach,
                            recording: recording_bot.clone(),
                            input_placeholder: Cow::Borrowed(if is_thread {
                                "Add a comment…"
                            } else {
                                "Message…"
                            }),
                            input_test_tag: "discussion-input",
                            send_override: Some(send_c.clone()),
                            schedule_mode: ComposerScheduleMode::Disabled,
                        },
                        palette,
                        vm,
                    );
                } else {
                    DiscussionReadOnlyBar(
                        view_bot.posting == Posting::AfterJoining,
                        palette,
                        discussion_vm,
                    );
                }
            },
        );
        if let Some(hover) = active_drop_hover.clone() {
            DropZoneOverlay(drop_title.clone(), hover, palette);
        }
    });

    crate::forward_dialog::QuotePickerSlot(vm, deps.services, palette);
    if let Some(MessageSelection::Forward(_, ids)) = selection {
        crate::forward_dialog::ForwardDialog(source, ids, deps.services, palette, move || {
            selected_msg.set(None);
        });
    } else if let Some(MessageSelection::Delete(review)) = selection {
        crate::message_removal::RemovalDialog(
            review,
            deletion,
            selected_msg,
            selected_ids,
            palette,
            vm,
        );
    } else if let Some(msg) = action_message {
        MessageActionsDialog(
            MessageActionsContext {
                chat_id: source,
                deletion,
                msg,
                is_secret: false,
                can_post: !is_root && can_send,
                can_pin: !is_root && can_send,
                selected_msg,
                selected_ids,
                read_by: message_read_by,
            },
            palette,
            vm,
        );
    }

    if let Some(photo) = lightbox_photo.get() {
        let items =
            collect_discussion_gallery_items(root_chat, &root_arc, group_chat, &messages_arc);
        let target = (photo.chat, photo.message_id);
        MediaGalleryDialog(
            items,
            target,
            palette,
            Callback::new(move || lightbox_photo.set(None)),
            Some(vm),
        );
    }
}

#[composable]
fn DiscussionHeader(
    view: Arc<Discussion>,
    group_chat: ChatId,
    is_thread: bool,
    busy: bool,
    palette: CrangramPalette,
    discussion_vm: Handle<DiscussionViewModel>,
    vm: Handle<ChatViewModel>,
) {
    let heading = if is_thread {
        comments_label(view.total)
    } else if !view.title.is_empty() {
        view.title.clone()
    } else {
        "Discussion".to_owned()
    };
    let subtitle = if is_thread {
        view.title.clone()
    } else {
        "Linked discussion group".to_owned()
    };
    let avatar_name = if view.title.is_empty() {
        heading.clone()
    } else {
        view.title.clone()
    };
    let avatar_color = (group_chat.stable_key().unsigned_abs() % 8) as u8;
    let avatar_bytes = view.avatar_bytes.clone();
    let has_resolved_group = view.group_chat.is_some();

    Row(
        Modifier::empty()
            .fill_max_width()
            .height(HEADER_HEIGHT)
            .padding_symmetric(10.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty().test_tag("discussion-back-btn"),
                BoxSpec::new(),
                move || {
                    VectorIconButton(
                        IconKind::Back,
                        IconButtonSpec::compact(palette.surface, palette.text_primary, 36.0),
                        move || discussion_vm.get().on_action(DiscussionAction::Close),
                    );
                },
            );
            let hdr_title = heading.clone();
            let hdr_sub = subtitle.clone();
            let av_name = avatar_name.clone();
            let av_bytes = avatar_bytes.clone();
            // Between clear buttons the name stands on the background itself.
            let mut info_mod = Modifier::empty().weight(1.0);
            if !is_clear() {
                info_mod = crate::glass::panel(info_mod, 28.0, palette.sidebar_bg);
            }
            info_mod = info_mod.padding_symmetric(10.0, 2.0);
            if has_resolved_group {
                info_mod = info_mod.clickable(move |_: Point| {
                    vm.get().on_open_chat_info(group_chat);
                });
            }
            BoxWithConstraints(info_mod, move |scope| {
                const AVATAR: f32 = 36.0;
                const GAP: f32 = 10.0;
                let show_avatar = !is_thread || {
                    let count = cranpose::text::measure_text(
                        &cranpose::text::AnnotatedString::from(hdr_title.as_str()),
                        &text_style(15.5, FontWeight::BOLD, palette.text_primary),
                    );
                    count.width.ceil() + AVATAR + GAP <= scope.max_width().0
                };
                let hdr_title = hdr_title.clone();
                let hdr_sub = hdr_sub.clone();
                let av_name = av_name.clone();
                let av_bytes = av_bytes.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(GAP))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        if show_avatar {
                            Avatar(
                                av_name.clone(),
                                AvatarSpec {
                                    color_index: avatar_color,
                                    size: AVATAR,
                                    online: false,
                                    is_secret: false,
                                    ring_color: palette.sidebar_bg,
                                    cache_key: Some(format!(
                                        "disc-avatar-{}",
                                        group_chat.stable_key()
                                    )),
                                    image_bytes: av_bytes.clone(),
                                },
                                palette,
                            );
                        }
                        let t_col = hdr_title.clone();
                        let s_col = hdr_sub.clone();
                        Column(
                            Modifier::empty().weight(1.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                            move || {
                                TextWithOptions(
                                    t_col.clone(),
                                    Modifier::empty(),
                                    text_style(15.5, FontWeight::BOLD, palette.text_primary),
                                    single_line_options(),
                                );
                                if !s_col.is_empty() {
                                    TextWithOptions(
                                        s_col.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            12.0,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                        single_line_options(),
                                    );
                                }
                            },
                        );
                    },
                );
            });
            if view.root_id.is_some() && is_thread {
                crate::icons::VectorIconButtonWithModifier(
                    IconKind::Search,
                    IconButtonSpec::round(palette.surface, palette.text_primary, REFRESH_SIZE),
                    Modifier::empty()
                        .test_tag("discussion-search")
                        .content_description("Search comments"),
                    move || vm.get().on_open_search(group_chat),
                );
            }
            // Both states take the same room, so the title keeps its width.
            Box(
                Modifier::empty().size_points(REFRESH_SIZE, REFRESH_SIZE),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    if busy {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(32.0, 32.0),
                            palette.accent,
                            2.0,
                        );
                    } else {
                        crate::icons::VectorIconButtonWithModifier(
                            IconKind::Refresh,
                            IconButtonSpec::round(
                                palette.surface,
                                palette.text_primary,
                                REFRESH_SIZE,
                            ),
                            Modifier::empty().test_tag("discussion-refresh"),
                            move || discussion_vm.get().on_action(DiscussionAction::Refresh),
                        );
                    }
                },
            );
        },
    );
}

fn comments_label(count: usize) -> String {
    match count {
        0 => "Comments".to_owned(),
        1 => "1 comment".to_owned(),
        n => format!("{n} comments"),
    }
}

#[composable]
fn TailRow(tail: Tail, is_thread: bool, palette: CrangramPalette) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(14.0, 14.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedByAligned {
                spacing: 8.0,
                bias: 0.0,
            })
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let (text, colour) = match &tail {
                Tail::Loading => {
                    CircularProgressIndicator(
                        Modifier::empty().size_points(22.0, 22.0),
                        palette.accent,
                        2.0,
                    );
                    return;
                }
                Tail::Empty if is_thread => ("No comments yet".to_owned(), palette.text_muted),
                Tail::Empty => ("No messages yet".to_owned(), palette.text_muted),
                Tail::Failed(error) => {
                    VectorIcon(IconKind::Alert, palette.danger_red, 14.0);
                    (error.clone(), palette.danger_red)
                }
            };
            Text(
                text,
                Modifier::empty(),
                text_style(13.0, FontWeight::MEDIUM, colour),
            );
        },
    );
}

#[composable]
fn DiscussionReadOnlyBar(
    needs_join: bool,
    palette: CrangramPalette,
    discussion_vm: Handle<DiscussionViewModel>,
) {
    let insets = window_insets();
    let bottom_pad = insets.safe_area.bottom;
    crate::glass::FloatingBar(
        Modifier::empty().padding_each(0.0, 3.0, 0.0, bottom_pad + 4.0),
        "discussion-read-only-bar",
        palette,
        move || {
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(14.0, 10.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::Center)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if needs_join {
                        PillButton(
                            "Join Discussion Group".into(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty().test_tag("discussion-join-btn"),
                            move || discussion_vm.get().on_join_group(),
                        );
                    } else {
                        Text(
                            "You can read this discussion. Posting is unavailable.",
                            Modifier::empty(),
                            text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    }
                },
            );
        },
    );
}
