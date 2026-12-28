// Full-screen native Telegram conversation pane for a channel's linked discussion group or a single post's comments.

use std::{collections::BTreeSet, rc::Rc, sync::Arc};

use coroflow::FlowExt;
use crangram_client::{ChatId, ChatMessage, Discussion, DiscussionAction, DiscussionStatus};
use cranpose::{
    LaunchedEffect, TextFieldBuffer,
    clipboard_session::clipboard_write_text,
    prelude::{
        Alignment, AnimateScroll, Box, BoxSpec, CollectEvents, Column, ColumnSpec,
        DragAndDropTarget, DragHover, DroppedData, Key, KeyEventType, LazyColumn, LazyColumnSpec,
        LazyItems, LazyListScope, LinearArrangement, Modifier, PaddingValues, Point,
        PointerEventKind, Row, RowSpec, Text, TextFieldState, TextWithOptions, UnhandledKeyEvents,
        VerticalAlignment, composable, key, local_focus_manager, remember, rememberClipboardPastes,
        rememberDragAndDropHover, rememberLazyListState, rememberMutableStateOf, unix_time_secs,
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
    chat_bars::{SelectionActionBar, SelectionBarProps},
    composer_assist::try_format_shortcut,
    drop_handler::{
        DropZoneOverlay, append_text_to_composer, dropped_text_payload, send_dropped_items,
    },
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    media_album::{AlbumBubbleData, MediaAlbumBubble},
    media_gallery::{
        MediaGalleryDialog, PhotoSaveCallback, collect_discussion_gallery_items,
        single_photo_gallery_item,
    },
    message_content::LightboxPhoto,
    message_view::{
        CenteredPillDivider, ComposerArea, ComposerBindings, ComposerScheduleMode,
        HistoryAvailability, MessageActionsContext, MessageActionsDialog, MessageItemRow,
        MessagePaneDeps, MessagePaneDrop, MessageRowData, MessageSelection, ScrollToBottomOverlay,
        TimelineItem, build_timeline, find_last_editable_outgoing, format_selected_copy_text,
        toggle_selected_id,
    },
    paste_handler::{
        PasteContext, PasteOrigin, ShortcutKind, handle_clipboard_payload, try_shortcut_paste,
    },
    presentation::{ChatViewModel, ComposerMode, DiscussionViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, FocusRef, IdCallback, PillButton,
        PillButtonEnabled, glass_bar_modifier, single_line_options,
    },
};

#[derive(Clone)]
enum DiscussionEntry {
    RootPost { msg_index: usize, msg_id: i64 },
    RootAlbum { count: usize, first_msg_id: i64 },
    CommentsDivider { label: String },
    Timeline(TimelineItem),
}

impl DiscussionEntry {
    fn stable_key(&self) -> u64 {
        const MASK_58: u64 = (1_u64 << 58) - 1;
        match self {
            Self::RootPost { msg_id, .. } => ((msg_id.cast_unsigned() & MASK_58) << 3) | 6,
            Self::RootAlbum { first_msg_id, .. } => {
                ((first_msg_id.cast_unsigned() & MASK_58) << 3) | 7
            }
            Self::CommentsDivider { .. } => 8,
            Self::Timeline(item) => item.stable_key().wrapping_add(16),
        }
    }

    fn content_type(&self) -> u64 {
        match self {
            Self::RootPost { .. } => 20,
            Self::RootAlbum { .. } => 21,
            Self::CommentsDivider { .. } => 22,
            Self::Timeline(item) => item.content_type(),
        }
    }
}

#[composable]
pub(crate) fn DiscussionSlot(
    deps: MessagePaneDeps,
    drop: MessagePaneDrop,
    max_width_dp: f32,
    palette: CrangramPalette,
) {
    let Some(view) = deps
        .services
        .get()
        .telegram
        .discussion()
        .collectAsStateWithLifecycle()
        .get()
    else {
        return;
    };
    let target = view.target;
    let group_chat = view
        .group_chat
        .unwrap_or(ChatId::Channel(target.channel_id));
    key((target, group_chat), move || {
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
    let root_chat = view
        .root_chat
        .unwrap_or(ChatId::Channel(view.target.channel_id));
    let busy = matches!(
        view.status,
        DiscussionStatus::Loading | DiscussionStatus::Sending
    );
    let can_send = view.can_send;
    let needs_join = view.needs_join;
    let sent = view.sent;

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
        } => {
            if last_edit.get_non_reactive() != Some(*message_id) {
                edit_state.set_text(original.clone());
                last_edit.set(Some(*message_id));
            }
            edit_state
        }
        ComposerMode::Normal | ComposerMode::Reply { .. } => {
            if last_edit.get_non_reactive().is_some() {
                last_edit.set(None);
            }
            draft_state
        }
    };

    let submitted = rememberMutableStateOf(|| None::<(u64, u64)>);
    // Clear the comment composer only after Telegram acknowledges delivery while unchanged.
    LaunchedEffect(sent, async move |_| {
        if let Some((previous, revision)) = submitted.get_non_reactive()
            && previous < sent
        {
            if draft_state.text_revision() == revision {
                draft_state.edit(TextFieldBuffer::clear);
            }
            submitted.set(None);
        }
    });

    let selected_msg = rememberMutableStateOf(|| None::<MessageSelection>);
    let selected_ids = rememberMutableStateOf(BTreeSet::<i64>::new);
    let revealed_spoilers = rememberMutableStateOf(BTreeSet::<i64>::new);
    let lightbox_photo = rememberMutableStateOf(|| None::<LightboxPhoto>);
    let show_emojis = rememberMutableStateOf(|| false);
    let show_attach = rememberMutableStateOf(|| false);
    let pane_drag_hover = rememberMutableStateOf(|| None::<DragHover>);
    let unseen_below = rememberMutableStateOf(|| 0_u32);
    let last_tail_id = rememberMutableStateOf(|| 0_i64);
    let composer_focus = remember(FocusRef::new).with(Clone::clone);
    let list_state = rememberLazyListState();
    let drop_scope = rememberCoroutineScope();
    let global_drag_hover = rememberDragAndDropHover().value();

    let messages_arc: Arc<[ChatMessage]> = Arc::from(view.messages.as_slice());
    let root_arc: Arc<[ChatMessage]> = Arc::from(view.root_messages.as_slice());
    let max_msg_id = messages_arc.last().map_or(0, |m| m.id);
    let tail_outgoing = messages_arc.last().is_some_and(|m| m.outgoing);

    LaunchedEffect(max_msg_id, async move |_| {
        if max_msg_id <= 0 {
            return;
        }
        let prev = last_tail_id.get_non_reactive();
        last_tail_id.set(max_msg_id);
        if prev > 0 && prev != max_msg_id {
            if tail_outgoing || list_state.first_visible_item_index_non_reactive() <= 1 {
                list_state.animate_scroll_to_item(0, 0.0);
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
        (group_chat, can_send, composer_state.id()),
        move |data| {
            if can_send {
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
        if can_send && try_shortcut_paste(event, PasteOrigin::PaneShortcut, &unhandled_paste_ctx) {
            return true;
        }
        if can_send && try_format_shortcut(event, composer_state) {
            return true;
        }
        if event.type_() != KeyEventType::KeyDown || event.key() != Key::Escape {
            return false;
        }
        if !selected_ids.get_non_reactive().is_empty() {
            selected_ids.set(BTreeSet::new());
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
    let history_avail = if view.has_more {
        HistoryAvailability::HasMore
    } else {
        HistoryAvailability::Exhausted
    };
    let mut entries = Vec::new();
    if is_thread && !root_arc.is_empty() {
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
        let divider_label = match messages_arc.len() {
            0 => "Comments".to_owned(),
            1 => "1 comment".to_owned(),
            n => format!("{n} comments"),
        };
        entries.push(DiscussionEntry::CommentsDivider {
            label: divider_label,
        });
    }
    for item in build_timeline(&messages_arc, None, history_avail, now_unix) {
        entries.push(DiscussionEntry::Timeline(item));
    }
    let entries = Rc::new(entries);
    let total_items = entries.len();
    let has_more = view.has_more;

    let last_older_total = rememberMutableStateOf(|| None::<usize>);
    // Auto-fetch older comments once the user scrolls near the top of the reversed timeline.
    CollectFlow(
        (view.target, has_more, busy, total_items),
        snapshotFlow(move || {
            let first_vis = list_state.first_visible_item_index();
            let last_vis = list_state
                .with_layout_info(|info| info.visible_items_info.last().map(|item| item.index))
                .flatten();
            (first_vis, last_vis)
        })
        .distinct_until_changed(),
        move |(first_visible, last_visible)| {
            if first_visible == 0 && unseen_below.get_non_reactive() > 0 {
                unseen_below.set(0);
            }
            if has_more
                && !busy
                && first_visible > 0
                && total_items > 4
                && last_visible.is_some_and(|idx| idx.saturating_add(6) >= total_items)
                && last_older_total.get_non_reactive() != Some(total_items)
            {
                last_older_total.set(Some(total_items));
                discussion_vm.get().on_action(DiscussionAction::Older);
            }
        },
    );

    let focus_manager = local_focus_manager().current();
    let mut prev_disc_scroll: Option<(usize, i32)> = None;
    CollectFlow(
        view.target,
        snapshotFlow(move || {
            (
                list_state.first_visible_item_index(),
                list_state.first_visible_item_scroll_offset().round() as i32,
            )
        })
        .distinct_until_changed(),
        move |pos| {
            if let Some((prev_idx, prev_off)) = prev_disc_scroll.replace(pos)
                && (prev_idx != pos.0 || (prev_off - pos.1).abs() >= 6)
            {
                let _ = focus_manager.clear_focus();
            }
        },
    );

    let bubble_max_w = (max_width_dp * 0.78).clamp(220.0, 520.0);
    let entries_jump = Rc::clone(&entries);
    let msgs_jump = Arc::clone(&messages_arc);
    let on_jump_to_reply = IdCallback::new(move |reply_id: i64| {
        if let Some(pos) = entries_jump.iter().position(|entry| match entry {
            DiscussionEntry::Timeline(TimelineItem::Message { msg_id, .. }) => *msg_id == reply_id,
            DiscussionEntry::Timeline(TimelineItem::Album {
                start_index, count, ..
            }) => msgs_jump
                .get(*start_index..(*start_index + *count).min(msgs_jump.len()))
                .is_some_and(|slice| slice.iter().any(|m| m.id == reply_id)),
            DiscussionEntry::RootPost { msg_id, .. } => *msg_id == reply_id,
            _ => false,
        }) {
            let rev_idx = entries_jump.len() - 1 - pos;
            list_state.animate_scroll_to_item(rev_idx, 0.0);
            vm.get().on_highlight_message(reply_id);
        }
    });

    let msgs_up = Arc::clone(&messages_arc);
    let on_up_empty = Callback::new(move || {
        if let Some(target) = find_last_editable_outgoing(&msgs_up, group_chat) {
            vm.get().on_set_composer_mode(ComposerMode::Edit {
                message_id: target.id,
                original: target.text,
            });
        }
    });

    let selection = selected_msg.get();
    let action_message = match &selection {
        Some(MessageSelection::Actions(id)) => messages_arc
            .iter()
            .chain(root_arc.iter())
            .find(|m| m.id == *id)
            .cloned(),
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
    if can_send {
        root_modifier = root_modifier.on_preview_key_event(move |event| {
            try_shortcut_paste(event, PasteOrigin::FocusedComposer, &paste_ctx)
        });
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
        if busy {
            return;
        }
        let text = composer_state.text();
        if text.trim().is_empty() {
            return;
        }
        let is_edit = matches!(vm.get().composer_mode().value(), ComposerMode::Edit { .. });
        if !is_edit {
            submitted.set(Some((sent, draft_state.text_revision())));
        }
        if vm.get().on_submit_composer(group_chat, &text) {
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
    let jump_col = on_jump_to_reply;
    let send_col = send_override;
    let drop_title = if view.title.is_empty() {
        "Discussion".to_owned()
    } else {
        view.title.clone()
    };

    Box(root_modifier, BoxSpec::new(), move || {
        let view_hdr = Arc::clone(&view_col);
        let entries_list = Rc::clone(&entries_col);
        let msgs_list = Arc::clone(&msgs_col);
        let root_list = Arc::clone(&root_col);
        let msgs_sel = Arc::clone(&msgs_col);
        let mode_c = composer_mode_col.clone();
        let focus_c = composer_focus_col.clone();
        let up_c = on_up_col.clone();
        let jump_c = jump_col.clone();
        let send_c = send_col.clone();

        Column(
            Modifier::empty().fill_max_size(),
            ColumnSpec::new(),
            move || {
                DiscussionHeader(
                    Arc::clone(&view_hdr),
                    group_chat,
                    is_thread,
                    busy,
                    palette,
                    discussion_vm,
                    vm,
                );
                // Fallback compact post pill when opened without hydrated root ChatMessage (e.g. preview fixtures).
                if is_thread
                    && root_list.is_empty()
                    && let Some(preview) = &view_hdr.post
                {
                    let text = preview.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .background(palette.accent_soft)
                            .padding_symmetric(14.0, 8.0),
                        BoxSpec::new(),
                        move || {
                            TextWithOptions(
                                text.clone(),
                                Modifier::empty(),
                                text_style(13.0, FontWeight::MEDIUM, palette.accent_text),
                                single_line_options(),
                            );
                        },
                    );
                }

                DiscussionStatusStrip(Arc::clone(&view_hdr), is_thread, palette);

                let entries_box = Rc::clone(&entries_list);
                let msgs_box = Arc::clone(&msgs_list);
                let root_box = Arc::clone(&root_list);
                let jump_box = jump_c.clone();

                Box(
                    Modifier::empty()
                        .fill_max_width()
                        .weight(1.0)
                        .clip_to_bounds()
                        .pointer_input(group_chat, move |pointer_scope| async move {
                            pointer_scope
                                .await_pointer_event_scope(|await_scope| async move {
                                    loop {
                                        let ev = await_scope.await_pointer_event().await;
                                        if ev.kind == PointerEventKind::Down {
                                            let _ = focus_manager.clear_focus();
                                        }
                                    }
                                })
                                .await;
                        }),
                    BoxSpec::new(),
                    move || {
                        let entries_lazy = Rc::clone(&entries_box);
                        let msgs_lazy = Arc::clone(&msgs_box);
                        let root_lazy = Arc::clone(&root_box);
                        let jump_lazy = jump_box.clone();

                        LazyColumn(
                            Modifier::empty().fill_max_size(),
                            list_state,
                            LazyColumnSpec::new()
                                .reverse_layout(true)
                                .content_padding(PaddingValues::symmetric(14.0, 8.0)),
                            move |scope| {
                                let ent_key = Rc::clone(&entries_lazy);
                                let ent_type = Rc::clone(&entries_lazy);
                                let ent_body = Rc::clone(&entries_lazy);
                                let msgs_body = Arc::clone(&msgs_lazy);
                                let root_body = Arc::clone(&root_lazy);
                                scope.items(
                                    LazyItems::new(total_items)
                                        .key(move |rev_idx| {
                                            ent_key[total_items - 1 - rev_idx].stable_key()
                                        })
                                        .content_type(move |rev_idx| {
                                            ent_type[total_items - 1 - rev_idx].content_type()
                                        }),
                                    move |rev_idx| {
                                        let entry = ent_body[total_items - 1 - rev_idx].clone();
                                        match entry {
                                            DiscussionEntry::RootPost { msg_index, .. } => {
                                                let Some(msg) = root_body.get(msg_index).cloned()
                                                else {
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
                                                                chat_id: root_chat,
                                                                msg: msg.clone(),
                                                                is_group: true,
                                                                grouped_with_prev: false,
                                                                grouped_with_next: false,
                                                                highlighted: highlighted_msg
                                                                    == Some(msg.id),
                                                                checked: false,
                                                                bubble_max_w,
                                                                media_vm: deps.media_vm,
                                                                voice_speed,
                                                                selected_msg,
                                                                selected_ids,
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
                                                let slice =
                                                    &root_body[..count.min(root_body.len())];
                                                let album_items: Arc<[ChatMessage]> =
                                                    Arc::from(slice);
                                                let open_actions = IdCallback::new(move |msg_id| {
                                                    selected_msg.set(Some(
                                                        MessageSelection::Actions(msg_id),
                                                    ));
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
                                                                is_group: true,
                                                                grouped_with_prev: false,
                                                                grouped_with_next: false,
                                                                highlighted: false,
                                                                bubble_max_w,
                                                                media_vm: deps.media_vm,
                                                                on_open_actions: open_actions
                                                                    .clone(),
                                                            },
                                                            revealed_spoilers,
                                                            lightbox_photo,
                                                            palette,
                                                            vm,
                                                        );
                                                    },
                                                );
                                            }
                                            DiscussionEntry::CommentsDivider { label } => {
                                                CenteredPillDivider(
                                                    label,
                                                    palette.accent_soft,
                                                    palette.accent_text,
                                                );
                                            }
                                            DiscussionEntry::Timeline(TimelineItem::LoadOlder) => {
                                                Box(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .padding_vertical(4.0),
                                                    BoxSpec::new()
                                                        .content_alignment(Alignment::CENTER),
                                                    move || {
                                                        PillButtonEnabled(
                                                            "Load older".into(),
                                                            palette.surface,
                                                            palette.accent_text,
                                                            !busy,
                                                            Modifier::empty(),
                                                            move || {
                                                                discussion_vm.get().on_action(
                                                                    DiscussionAction::Older,
                                                                );
                                                            },
                                                        );
                                                    },
                                                );
                                            }
                                            DiscussionEntry::Timeline(
                                                TimelineItem::DateDivider { label, .. },
                                            ) => {
                                                CenteredPillDivider(
                                                    label,
                                                    palette.sidebar_bg,
                                                    palette.text_secondary,
                                                );
                                            }
                                            DiscussionEntry::Timeline(
                                                TimelineItem::UnreadDivider,
                                            ) => {}
                                            DiscussionEntry::Timeline(TimelineItem::Album {
                                                start_index,
                                                count,
                                                first_msg_id,
                                                last_msg_id,
                                                grouped_with_prev,
                                                grouped_with_next,
                                            }) => {
                                                let end =
                                                    (start_index + count).min(msgs_body.len());
                                                let Some(slice) = msgs_body.get(start_index..end)
                                                else {
                                                    return;
                                                };
                                                let album_items: Arc<[ChatMessage]> =
                                                    Arc::from(slice);
                                                let top_gap =
                                                    if grouped_with_prev { 2.0 } else { 6.0 };
                                                let is_highlighted =
                                                    highlighted_msg.is_some_and(|id| {
                                                        id >= first_msg_id && id <= last_msg_id
                                                    });
                                                let is_selected = {
                                                    let sel = selected_ids.get();
                                                    slice.iter().any(|m| sel.contains(&m.id))
                                                };
                                                let on_open_actions =
                                                    IdCallback::new(move |msg_id| {
                                                        if !selected_ids
                                                            .get_non_reactive()
                                                            .is_empty()
                                                        {
                                                            toggle_selected_id(
                                                                selected_ids,
                                                                msg_id,
                                                            );
                                                        } else {
                                                            selected_msg.set(Some(
                                                                MessageSelection::Actions(msg_id),
                                                            ));
                                                            vm.get().on_load_message_read_by(
                                                                group_chat, msg_id,
                                                            );
                                                        }
                                                    });
                                                Box(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .padding_each(0.0, top_gap, 0.0, 0.0),
                                                    BoxSpec::new(),
                                                    move || {
                                                        MediaAlbumBubble(
                                                            AlbumBubbleData {
                                                                chat_id: group_chat,
                                                                items: Arc::clone(&album_items),
                                                                is_group: true,
                                                                grouped_with_prev,
                                                                grouped_with_next,
                                                                highlighted: is_highlighted
                                                                    || is_selected,
                                                                bubble_max_w,
                                                                media_vm: deps.media_vm,
                                                                on_open_actions: on_open_actions
                                                                    .clone(),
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
                                                let Some(msg) = msgs_body.get(msg_index).cloned()
                                                else {
                                                    return;
                                                };
                                                let top_gap =
                                                    if grouped_with_prev { 2.0 } else { 6.0 };
                                                let is_highlighted =
                                                    highlighted_msg == Some(msg.id);
                                                let is_checked =
                                                    selected_ids.get().contains(&msg.id);
                                                let jump_msg = jump_lazy.clone();
                                                Box(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .padding_each(0.0, top_gap, 0.0, 0.0),
                                                    BoxSpec::new(),
                                                    move || {
                                                        MessageItemRow(
                                                            MessageRowData {
                                                                chat_id: group_chat,
                                                                msg: msg.clone(),
                                                                is_group: true,
                                                                grouped_with_prev,
                                                                grouped_with_next,
                                                                highlighted: is_highlighted
                                                                    || is_checked,
                                                                checked: is_checked,
                                                                bubble_max_w,
                                                                media_vm: deps.media_vm,
                                                                voice_speed,
                                                                selected_msg,
                                                                selected_ids,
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
                            Modifier::empty().align(Alignment::CENTER_END),
                        );
                        ScrollToBottomOverlay(list_state, unseen_below, 0, palette);
                    },
                );

                let active_selection = selected_ids.get();
                if !active_selection.is_empty() {
                    let selected_count = active_selection.len();
                    let copy_text = format_selected_copy_text(&msgs_sel, &active_selection);
                    let can_copy = !copy_text.is_empty();
                    let forward_ids: Vec<i32> = msgs_sel
                        .iter()
                        .filter(|m| active_selection.contains(&m.id))
                        .filter_map(|m| m.forward_id(group_chat))
                        .collect();
                    let can_forward = !forward_ids.is_empty();
                    let delete_ids: Vec<i64> = msgs_sel
                        .iter()
                        .filter(|m| active_selection.contains(&m.id) && (can_send || m.outgoing))
                        .map(|m| m.id)
                        .collect();
                    let can_delete = !delete_ids.is_empty();
                    SelectionActionBar(
                        SelectionBarProps {
                            selected_count,
                            can_copy,
                            can_forward,
                            can_delete,
                            on_copy: Callback::new(move || {
                                clipboard_write_text(&copy_text);
                                selected_ids.set(BTreeSet::new());
                            }),
                            on_forward: Callback::new(move || {
                                selected_msg
                                    .set(Some(MessageSelection::Forward(forward_ids.clone())));
                                selected_ids.set(BTreeSet::new());
                            }),
                            on_delete: Callback::new(move || {
                                vm.get().on_delete_messages(group_chat, delete_ids.clone());
                                selected_ids.set(BTreeSet::new());
                            }),
                            on_cancel: Callback::new(move || {
                                selected_ids.set(BTreeSet::new());
                            }),
                        },
                        palette,
                    );
                } else if can_send {
                    ComposerArea(
                        ComposerBindings {
                            chat_id: group_chat,
                            composer_state,
                            composer_mode: mode_c.clone(),
                            composer_focus: focus_c.clone(),
                            on_up_empty: up_c.clone(),
                            show_emojis,
                            show_attach,
                            recording,
                            input_placeholder: if is_thread {
                                "Add a comment…"
                            } else {
                                "Message…"
                            },
                            input_test_tag: "discussion-input",
                            send_override: Some(send_c.clone()),
                            schedule_mode: ComposerScheduleMode::Disabled,
                        },
                        palette,
                        vm,
                    );
                } else {
                    DiscussionReadOnlyBar(
                        view_hdr.status == DiscussionStatus::Ready,
                        needs_join,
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

    if let Some(MessageSelection::Forward(ids)) = selection {
        crate::forward_dialog::ForwardDialog(group_chat, ids, deps.services, palette, move || {
            selected_msg.set(None);
        });
    } else if let Some(msg) = action_message {
        let is_root = root_arc.iter().any(|r| r.id == msg.id);
        let action_chat = if is_root { root_chat } else { group_chat };
        MessageActionsDialog(
            MessageActionsContext {
                chat_id: action_chat,
                msg,
                is_secret: false,
                can_post: !is_root && can_send,
                selected_msg,
                selected_ids,
                read_by: message_read_by,
            },
            palette,
            vm,
        );
    }

    if let Some(photo) = lightbox_photo.get() {
        let mut items =
            collect_discussion_gallery_items(root_chat, &root_arc, group_chat, &messages_arc);
        let target = (photo.chat, photo.message_id);
        if !items.iter().any(|it| (it.chat, it.message_id) == target) {
            items = vec![single_photo_gallery_item(
                photo.chat,
                photo.message_id,
                photo.bytes,
                view.title.clone(),
                photo.caption,
            )];
        }
        MediaGalleryDialog(
            items,
            target,
            palette,
            Callback::new(move || lightbox_photo.set(None)),
            Some(PhotoSaveCallback::new(move |c, id| {
                vm.get().on_export_media(c, id);
            })),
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
        let count = view.messages.len();
        if count > 0 {
            format!(
                "{count} {}",
                if count == 1 { "comment" } else { "comments" }
            )
        } else {
            "Comments".to_owned()
        }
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
            let mut info_mod =
                crate::glass::panel(Modifier::empty().weight(1.0), 28.0, palette.sidebar_bg)
                    .padding_symmetric(10.0, 6.0);
            if has_resolved_group {
                info_mod = info_mod.clickable(move |_: Point| {
                    vm.get().on_open_chat_info(group_chat);
                });
            }
            Row(
                info_mod,
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Avatar(
                        av_name.clone(),
                        AvatarSpec {
                            color_index: avatar_color,
                            size: 36.0,
                            online: false,
                            is_secret: false,
                            ring_color: palette.sidebar_bg,
                            cache_key: Some(format!("disc-avatar-{}", group_chat.stable_key())),
                            image_bytes: av_bytes.clone(),
                        },
                        palette,
                    );
                    let t_col = hdr_title.clone();
                    let s_col = hdr_sub.clone();
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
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
                                    text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                                    single_line_options(),
                                );
                            }
                        },
                    );
                },
            );
            if busy {
                CircularProgressIndicator(
                    Modifier::empty().size_points(32.0, 32.0),
                    palette.accent,
                    2.0,
                );
            } else {
                crate::icons::VectorIconButtonWithModifier(
                    IconKind::Refresh,
                    IconButtonSpec::round(palette.surface, palette.text_primary, 42.0),
                    Modifier::empty().test_tag("discussion-refresh"),
                    move || discussion_vm.get().on_action(DiscussionAction::Refresh),
                );
            }
        },
    );
}

#[composable]
fn DiscussionStatusStrip(view: Arc<Discussion>, is_thread: bool, palette: CrangramPalette) {
    match &view.status {
        DiscussionStatus::Loading | DiscussionStatus::Sending => {
            let text = if matches!(view.status, DiscussionStatus::Sending) {
                "Sending…"
            } else {
                "Loading…"
            };
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.sidebar_bg)
                    .padding_symmetric(14.0, 6.0),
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
                        text,
                        Modifier::empty(),
                        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                },
            );
        }
        DiscussionStatus::Failed(error) => {
            let err = error.clone();
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.danger_soft)
                    .padding_symmetric(14.0, 7.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Alert, palette.danger_red, 14.0);
                    Text(
                        err.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                    );
                },
            );
        }
        DiscussionStatus::Ready if view.messages.is_empty() => {
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .padding_symmetric(16.0, 10.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        if is_thread {
                            "No comments yet"
                        } else {
                            "No messages yet"
                        },
                        Modifier::empty(),
                        text_style(13.0, FontWeight::MEDIUM, palette.text_muted),
                    );
                },
            );
        }
        DiscussionStatus::Ready => {}
    }
}

#[composable]
fn DiscussionReadOnlyBar(
    ready: bool,
    needs_join: bool,
    palette: CrangramPalette,
    discussion_vm: Handle<DiscussionViewModel>,
) {
    if !ready {
        return;
    }
    let insets = window_insets();
    let bottom_pad = insets.safe_area.bottom;
    Column(
        glass_bar_modifier(Modifier::empty().fill_max_width(), 0.0, palette)
            .padding_each(0.0, 0.0, 0.0, bottom_pad),
        ColumnSpec::new(),
        move || {
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .height(1.0)
                    .background(palette.divider),
                BoxSpec::new(),
                || {},
            );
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
