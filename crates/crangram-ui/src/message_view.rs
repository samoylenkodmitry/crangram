// Conversation timeline pane with reversed layout, grouping, dividers, popovers, drafts, and composer.

mod draft_review;
pub(crate) mod interrupted_edit;
mod saved_sheet;
mod unconfirmed_message;
mod voice_delivery;

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use coroflow::FlowExt;
use crangram_client::{
    ForumTopicLayout,
    client::DraftTarget,
    model::{
        ChatId, ChatMessage, DeliveryState, DialogSummary, MessageAttachment, MessagePinAction,
        MessageReadByState, SendDeliveryMode,
    },
};
use crangram_voip::protocol::CallMedia;
use cranpose::{
    AnimatedContent, AnimatedVisibility, BackHandler, LaunchedEffect, MutableState,
    clipboard_session::clipboard_write_text,
    liquid::LiquidMotion,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, CollectEvents, Color, Column, ColumnSpec,
        CornerRadii, DragAndDropTarget, DragHover, DroppedData, HapticFeedback,
        HorizontalAlignment, ImeAction, Key, KeyEventType, LazyColumn, LazyColumnSpec, LazyItems,
        LazyListScope, LazyListState, LinearArrangement, Modifier, PaddingValues, Point,
        PointerEventKind, Rect, RoundedCornerShape, Row, RowSpec, Size, SwipeDismissDirection,
        SwipeDismissSide, SwipeToDismiss, SwipeToDismissSpec, Text, TextFieldState,
        TextWithOptions, UnhandledKeyEvents, VerticalAlignment, composable, fade_in, fade_out, key,
        local_focus_manager, local_haptics, remember, rememberClipboardPastes,
        rememberDragAndDropHover, rememberLazyListState, rememberMutableStateOf,
        rich_clipboard_supported, scale_in, scale_out, slide_in_vertically, slide_out_vertically,
        unix_time_secs, window_insets,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec, DialogWithFadingScrim, FlowRow, FlowSpec},
};
use cranpose_animation::animate_float_as_state_with_initial;
use cranpose_coroflow::{
    CollectFlow, Handle, LifecycleResumeEffect, StateFlowCollect, rememberCoroutineScope,
    snapshotFlow, viewModel,
};

use crate::{
    arrivals::Arrivals,
    bubble_avatar::ListAvatar,
    bubble_look::BubbleLook,
    chat_bars::{
        InChatSearchBar, PinPermissions, PinnedMessageBanner, SelectionActionBar, SelectionBarProps,
    },
    chat_menu::{Callee, ChatMenu, ChatMenuButton, UnmuteBar, UnmuteButton},
    chat_translation::{ChatTranslation, TranslateArrivals},
    composer_assist::{ComposerAutocompleteBar, ComposerFormatStrip, try_format_shortcut},
    data::{AppServices, RecordingSlice},
    drop_handler::{
        DropZoneOverlay, append_text_to_composer, dropped_text_payload, send_dropped_items,
    },
    effects_dice_emoji_ui::EffectPickerSource,
    expression_picker::ExpressionPickerPanel,
    forum_topics::{CoveredEdges, ForumTopicsModel, ForumTopicsPage},
    glass::BubbleColumn,
    header_blur::{HeaderWords, ListGrows, ListVeil},
    icons::{
        BrandMark, IconButtonSpec, IconKind, VectorIcon, VectorIconButton,
        VectorIconButtonWithModifier,
    },
    line_icons::LineIcon,
    list_actions::ActionChip,
    live_glass::is_clear,
    media_album::{AlbumBubbleData, MediaAlbumBubble},
    media_gallery::{MediaGalleryDialog, collect_gallery_items},
    message_content::{
        AttachmentContext, AttachmentView, LightboxPhoto, MessageMetaRow, ReactionsStrip,
        RichMessageBody, TimeAtEnd, VoiceMeta, rememberFirstReactions,
    },
    message_selection::{MessageSelection, SelectedIds, currentSelection, toggle_selected_id},
    microphone_control::rememberMicrophoneControl,
    motion::{
        Entrance, TypingDots, Unfolding, arriving, colour_shift, entering, floating, popping,
        rememberLatest, rememberTouch, ring_colour,
    },
    paste_handler::{
        PasteContext, PasteOrigin, ShortcutKind, handle_clipboard_payload, trigger_menu_paste,
        try_shortcut_paste,
    },
    presentation::{
        AppMessages, AttachmentKind, ChatViewModel, ComposerMode, ForumPage, MediaPlayerViewModel,
    },
    quiet_tap::QuietTap as _,
    reading_order::ReadingOrder,
    reply_trail::{JumpOrigin, ReplyTrail, rememberReplyTrail},
    theme::{CrangramPalette, text_style},
    tide::{Splash, local_tide},
    topic_layout_sheet::TopicLayoutSheet,
    topic_tabs::{OpenTopic, TopicTabs},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, FocusRef, GlassHairline,
        GlassVerticalDivider, IdCallback, InputFieldSpec, PillButton, PillButtonEnabled, PulseDot,
        StyledTextField, day_bucket, format_compact_u32, format_date_divider, format_duration,
        format_ttl, glass_modal_modifier, single_line_options,
    },
};

const GROUP_WINDOW_SECS: i32 = 300;
const DRAFT_SAVE_DEBOUNCE: Duration = Duration::from_secs(1);
const READ_RECEIPT_DEBOUNCE: Duration = Duration::from_millis(450);

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct MessagePaneDeps {
    pub(crate) services: Handle<AppServices>,
    pub(crate) messages: Handle<AppMessages>,
    pub(crate) media_vm: Handle<MediaPlayerViewModel>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct MessagePaneDrop {
    pub(crate) incoming: Handle<crate::presentation::IncomingShareViewModel>,
    pub(crate) pending_text: MutableState<Option<(ChatId, String)>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct MessagePaneLayout {
    pub(crate) show_back: bool,
    pub(crate) auto_focus_composer: bool,
    pub(crate) max_width_dp: f32,
}

#[derive(Clone)]
pub(crate) enum TimelineItem {
    Sponsored(Arc<crangram_client::SponsoredCard>),
    LoadOlder,
    DateDivider {
        day: i64,
        label: String,
    },
    UnreadDivider,
    Message {
        msg_index: usize,
        msg_id: i64,
        content_kind: u64,
        grouped_with_prev: bool,
        grouped_with_next: bool,
    },
    Album {
        start_index: usize,
        count: usize,
        first_msg_id: i64,
        last_msg_id: i64,
        grouped_with_prev: bool,
        grouped_with_next: bool,
    },
}

const MASK_58: u64 = (1_u64 << 58) - 1;

impl TimelineItem {
    /// A message keeps the key under which its bubble first appeared.
    pub(crate) fn stable_key(&self, arrivals: &Arrivals) -> u64 {
        match self {
            Self::LoadOlder => 1,
            Self::UnreadDivider => 2,
            Self::Sponsored(card) => {
                use std::hash::{DefaultHasher, Hash, Hasher};
                let mut hash = DefaultHasher::new();
                card.key.hash(&mut hash);
                ((hash.finish() & MASK_58) << 3) | 6
            }
            Self::DateDivider { day, .. } => ((day.cast_unsigned() & MASK_58) << 3) | 3,
            Self::Message { msg_id, .. } => {
                ((arrivals.first_id(*msg_id).cast_unsigned() & MASK_58) << 3) | 4
            }
            Self::Album { first_msg_id, .. } => ((first_msg_id.cast_unsigned() & MASK_58) << 3) | 5,
        }
    }

    /// Album IDs need not be consecutive. Only a member of the album can select its row.
    pub(crate) fn contains_message(&self, id: i64, messages: &[ChatMessage]) -> bool {
        match self {
            Self::Message { msg_id, .. } => *msg_id == id,
            Self::Album {
                start_index, count, ..
            } => messages
                .get(*start_index..(*start_index + *count))
                .is_some_and(|slice| slice.iter().any(|m| m.id == id)),
            _ => false,
        }
    }

    pub(crate) fn content_type(&self) -> u64 {
        match self {
            Self::LoadOlder => 1,
            Self::DateDivider { .. } => 2,
            Self::UnreadDivider => 3,
            Self::Message { content_kind, .. } => 4 + *content_kind,
            Self::Album { .. } => 12,
            Self::Sponsored(_) => 13,
        }
    }
}

fn is_album_eligible(msg: &ChatMessage) -> bool {
    !msg.is_service
        && msg.grouped_id.is_some()
        && matches!(
            msg.attachment,
            Some(MessageAttachment::Photo { .. } | MessageAttachment::Video { .. })
        )
}

fn message_content_kind(msg: &ChatMessage) -> u64 {
    if msg.is_service {
        return 0;
    }
    match msg.attachment {
        None => 1,
        Some(MessageAttachment::Photo { .. }) => 2,
        Some(MessageAttachment::Video { .. }) => 3,
        Some(MessageAttachment::VoiceNote { .. }) => 4,
        Some(MessageAttachment::Document { .. } | MessageAttachment::Audio { .. }) => 5,
        Some(_) => 6,
    }
}

fn can_group(prev: &ChatMessage, next: &ChatMessage) -> bool {
    !prev.is_service
        && !next.is_service
        && prev.outgoing == next.outgoing
        && prev.sender_name == next.sender_name
        && day_bucket(prev.date) == day_bucket(next.date)
        && (next.date - prev.date).abs() <= GROUP_WINDOW_SECS
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HistoryAvailability {
    HasMore,
    Exhausted,
}

pub(crate) struct HistorySlots<'a> {
    history: &'a crangram_client::SponsoredHistory,
    start: i64,
    needed: usize,
    next: usize,
}

impl<'a> HistorySlots<'a> {
    fn new(history: &'a crangram_client::SponsoredHistory, start: i64) -> Self {
        Self {
            history,
            start,
            needed: history.first_after_posts.get(),
            next: 0,
        }
    }

    // Count whole posts, including an album as one unit. Never count local echoes or service events.
    fn after(&mut self, post: &ChatMessage) -> Option<TimelineItem> {
        if post.is_service || post.id < self.start || self.next == self.history.cards.len() {
            return None;
        }
        self.needed -= 1;
        if self.needed != 0 {
            return None;
        }
        let card = Arc::clone(&self.history.cards[self.next]);
        self.next += 1;
        self.needed = self.history.posts_between.get();
        Some(TimelineItem::Sponsored(card))
    }
}

pub(crate) fn build_timeline(
    messages: &[ChatMessage],
    first_unread_id: Option<i64>,
    history: HistoryAvailability,
    now_unix: i64,
    mut slots: Option<HistorySlots<'_>>,
) -> Vec<TimelineItem> {
    if messages.is_empty() {
        return Vec::new();
    }
    let mut items = Vec::with_capacity(messages.len() + 4);
    if history == HistoryAvailability::HasMore {
        items.push(TimelineItem::LoadOlder);
    }
    let mut prev_day: Option<i64> = None;
    let mut unread_inserted = false;

    let mut idx = 0usize;
    while idx < messages.len() {
        let msg = &messages[idx];
        let day = day_bucket(msg.date);
        let new_day = prev_day != Some(day);
        if new_day {
            items.push(TimelineItem::DateDivider {
                day,
                label: format_date_divider(msg.date, now_unix),
            });
            prev_day = Some(day);
        }
        if !unread_inserted && first_unread_id == Some(msg.id) {
            items.push(TimelineItem::UnreadDivider);
            unread_inserted = true;
        }
        let follows_offer = matches!(items.last(), Some(TimelineItem::Sponsored(_)));
        if let Some(group_id) = msg.grouped_id.filter(|_| is_album_eligible(msg)) {
            let mut end = idx + 1;
            while end < messages.len() && end - idx < 10 {
                let candidate = &messages[end];
                if candidate.grouped_id == Some(group_id)
                    && is_album_eligible(candidate)
                    && candidate.outgoing == msg.outgoing
                    && day_bucket(candidate.date) == day
                {
                    end += 1;
                } else {
                    break;
                }
            }
            if end - idx >= 2 {
                let last_msg = &messages[end - 1];
                let offer = slots
                    .as_mut()
                    .filter(|_| end < messages.len())
                    .and_then(|s| s.after(msg));
                let grouped_with_prev = !new_day
                    && !follows_offer
                    && idx > 0
                    && first_unread_id != Some(msg.id)
                    && can_group(&messages[idx - 1], msg);
                let grouped_with_next = offer.is_none()
                    && end < messages.len()
                    && first_unread_id != Some(messages[end].id)
                    && can_group(last_msg, &messages[end]);
                items.push(TimelineItem::Album {
                    start_index: idx,
                    count: end - idx,
                    first_msg_id: msg.id,
                    last_msg_id: last_msg.id,
                    grouped_with_prev,
                    grouped_with_next,
                });
                items.extend(offer);
                idx = end;
                continue;
            }
        }
        let offer = slots
            .as_mut()
            .filter(|_| idx + 1 < messages.len())
            .and_then(|s| s.after(msg));
        let grouped_with_prev = !new_day
            && !follows_offer
            && idx > 0
            && first_unread_id != Some(msg.id)
            && can_group(&messages[idx - 1], msg);
        let grouped_with_next = offer.is_none()
            && idx + 1 < messages.len()
            && first_unread_id != Some(messages[idx + 1].id)
            && can_group(msg, &messages[idx + 1]);
        items.push(TimelineItem::Message {
            msg_index: idx,
            msg_id: msg.id,
            content_kind: message_content_kind(msg),
            grouped_with_prev,
            grouped_with_next,
        });
        items.extend(offer);
        idx += 1;
    }
    items
}

pub(crate) fn find_last_editable_outgoing(
    messages: &[ChatMessage],
    chat_id: ChatId,
) -> Option<ChatMessage> {
    if chat_id.is_secret() {
        return None;
    }
    messages
        .iter()
        .rev()
        .find(|m| m.outgoing && !m.is_service && !m.text.is_empty())
        .cloned()
}

fn field_with_cursor_at_end(text: &str) -> TextFieldState {
    let field = TextFieldState::new(text);
    if !text.is_empty() {
        field.edit(cranpose::TextFieldBuffer::place_cursor_at_end);
    }
    field
}

pub(crate) fn format_selected_copy_text(
    messages: &[ChatMessage],
    selected: &BTreeSet<i64>,
) -> String {
    let picked: Vec<_> = messages
        .iter()
        .filter(|m| selected.contains(&m.id))
        .filter_map(|message| {
            message
                .clipboard_text()
                .map(|body| (&message.sender_name, body))
        })
        .collect();
    let multiple = picked.len() > 1;
    picked
        .into_iter()
        .map(|(sender, body)| {
            if multiple && !sender.is_empty() {
                format!("{sender}: {body}")
            } else {
                body
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[composable]
fn DraftEffects(target: DraftTarget, draft: TextFieldState, vm: Handle<ChatViewModel>) {
    let initial = remember(|| draft.text_revision()).with(|revision| *revision);
    let saved = rememberMutableStateOf(|| initial);
    let persist = move || {
        let revision = draft.text_revision();
        if saved.get() != revision {
            vm.get().on_save_draft(target, draft.text());
            saved.set(revision);
        }
    };
    let field = draft.id();
    // A quote can change on another device without a text edit.
    CollectFlow(
        field,
        vm.get()
            .ui_state()
            .filter_map(move |state| {
                (state.active_chat == Some(target.chat)
                    && state.draft_target(target.chat) == target)
                    .then_some((
                        state.messages.active_draft_reply,
                        state.messages.active_draft_external,
                    ))
            })
            .distinct_until_changed(),
        move |_| vm.get().on_draft_reply_changed(target),
    );
    // A remote edit may arrive while the local save is still debouncing.
    // Only a clean editor follows the server. Local deletions count as edits.
    CollectFlow(
        field,
        vm.get()
            .ui_state()
            .filter_map(move |state| {
                if state.active_chat != Some(target.chat)
                    || state.draft_target(target.chat) != target
                {
                    return None;
                }
                state.draft_text(target).map(str::to_owned)
            })
            .distinct_until_changed(),
        move |text| {
            if draft.text_revision() == saved.get_non_reactive()
                && draft.with_text(|current| current != text)
            {
                draft.set_text(text);
                saved.set(draft.text_revision());
            }
        },
    );
    LifecycleResumeEffect(field, move |lifecycle| {
        lifecycle.on_pause_or_dispose(persist)
    });
    CollectFlow(
        field,
        snapshotFlow(move || draft.text_revision())
            .skip_while(move |revision| *revision == initial)
            .debounce(DRAFT_SAVE_DEBOUNCE),
        move |revision| {
            if revision == draft.text_revision() {
                persist();
            }
        },
    );
    CollectFlow(field, vm.get().scheduled_send(), move |status| {
        if vm
            .get()
            .on_schedule_result(target, status, (field, draft.text_revision()))
        {
            draft.edit(|buf| buf.clear());
        }
    });
    CollectFlow(
        field,
        snapshotFlow(move || draft.text_revision()),
        move |revision| {
            if revision != saved.get() && revision == draft.text_revision() {
                draft.with_text(|text| {
                    vm.get()
                        .on_composer_edited(target.chat, text, unix_time_secs() as i64);
                });
            }
        },
    );
}

// The timeline draws behind both glass overlays. Only a press in its exposed area
// should dismiss a focused field in the header or composer.
pub(crate) fn timeline_surface(chat: Option<ChatId>, top: f32, bottom: f32) -> Modifier {
    let surface = Modifier::empty().fill_max_size().clip_to_bounds();
    let Some(chat) = chat else {
        return surface;
    };
    let focus = local_focus_manager().current();
    surface.pointer_input(
        (chat, top.to_bits(), bottom.to_bits()),
        move |pointer| async move {
            pointer
                .await_pointer_event_scope(|events| async move {
                    loop {
                        let event = events.await_pointer_event().await;
                        if event.kind == PointerEventKind::Down
                            && (top..events.size().height - bottom).contains(&event.position.y)
                        {
                            let _ = focus.clear_focus();
                        }
                    }
                })
                .await;
        },
    )
}

#[composable]
pub(crate) fn MessagePane(
    chat_id: ChatId,
    deps: MessagePaneDeps,
    drop: MessagePaneDrop,
    layout: MessagePaneLayout,
    palette: CrangramPalette,
    modifier: Modifier,
) {
    let services = deps.services;
    let messages = deps.messages;
    let media_vm = deps.media_vm;
    let vm = viewModel(chat_id, move |scope| {
        ChatViewModel::new(
            scope,
            chat_id,
            services.get().telegram.clone(),
            messages.get(),
        )
    });
    crate::payment_receipt::ReceiptDialog(chat_id, vm, palette);
    crate::checkout::ReviewDialog(chat_id, vm, palette);
    let drop_scope = rememberCoroutineScope();
    let pane_drag_hover = rememberMutableStateOf(|| None::<DragHover>);
    let global_drag_hover = rememberDragAndDropHover().value();
    let state = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let composer_mode = vm.get().composer_mode().collectAsStateWithLifecycle().get();
    let highlighted_msg = vm
        .get()
        .highlighted_msg_id()
        .collectAsStateWithLifecycle()
        .get();
    let translate = Arc::new(
        vm.get()
            .transcribe_translate()
            .collectAsStateWithLifecycle()
            .get(),
    );
    let translation = ChatTranslation::of(chat_id, &state.messages.active_messages, &translate);
    let translations_disabled = translate.active_chat_translations_disabled;
    TranslateArrivals(
        chat_id,
        Arc::clone(&state.messages.active_messages),
        translate,
        vm,
    );

    let target = state.draft_target(chat_id);
    let draft = key(target, || {
        let initial = state.draft_text(target).unwrap_or_default();
        let field = remember(|| field_with_cursor_at_end(initial)).with(|s| *s);
        DraftEffects(target, field, vm);
        field
    });
    let contact_policy = state.contact_policy(chat_id);
    let replies_inbox = contact_policy == crangram_client::ContactPolicy::Replies;
    let private_text = state.messages.private_text;
    let dialog = state.dialog;
    // Editing must never change the draft, its selection or its undo history.
    let composer_state = match &composer_mode {
        ComposerMode::Edit {
            message_id,
            original,
            ..
        } => key(*message_id, || {
            remember(|| field_with_cursor_at_end(original)).with(|s| *s)
        }),
        ComposerMode::Normal | ComposerMode::Reply { .. } | ComposerMode::External(_) => draft,
    };

    let selected_msg = rememberMutableStateOf(|| None::<MessageSelection>);
    let selected_ids = rememberMutableStateOf(SelectedIds::default);
    let deletion = vm
        .get()
        .deletion_scopes()
        .collectAsStateWithLifecycle()
        .get()
        .for_chat(chat_id);
    let selection = currentSelection(
        selected_msg,
        selected_ids,
        chat_id,
        &state.messages.active_messages,
    );
    let action_message = if let Some(MessageSelection::Actions(_, id)) = selection {
        state
            .messages
            .active_messages
            .iter()
            .find(|msg| msg.id == id)
            .cloned()
    } else {
        None
    };
    let lightbox_photo = rememberMutableStateOf(|| None::<LightboxPhoto>);
    let revealed_spoilers = rememberMutableStateOf(BTreeSet::<i64>::new);
    let show_emojis = rememberMutableStateOf(|| false);
    let show_attach = rememberMutableStateOf(|| false);
    let search_open = vm.get().search_open().collectAsStateWithLifecycle().get();
    CollectFlow(chat_id, messages.get().events(), move |event| match event {
        crate::presentation::AppEvent::SearchInChat(target_chat) if target_chat == chat_id => {
            vm.get().on_open_search(chat_id);
        }
        crate::presentation::AppEvent::ApplyAiComposedText(edited) => {
            composer_state.set_text(&edited);
        }
        _ => {}
    });
    let unseen_below = rememberMutableStateOf(|| 0_u32);
    let last_marked = rememberMutableStateOf(|| None::<(DraftTarget, i64)>);
    let last_tail_id = rememberMutableStateOf(|| None::<(ChatId, i64)>);
    let last_jumped_id = rememberMutableStateOf(|| None);
    let anchored_unread = rememberMutableStateOf(|| false);
    let composer_focus = remember(FocusRef::new).with(Clone::clone);
    let list_state = rememberLazyListState();
    let trail = rememberReplyTrail(target, list_state);
    // Each topic opens at its end.
    let last_target = remember(|| Cell::new(target));
    if last_target.with(|last| last.replace(target)) != target {
        list_state.scroll_to_item(0, 0.0);
    }

    let discussion_open = services
        .get()
        .telegram
        .discussion()
        .collectAsStateWithLifecycle()
        .get()
        .is_some();
    let profile_open = services
        .get()
        .telegram
        .chat_info()
        .collectAsStateWithLifecycle()
        .get()
        .is_some();
    let conversation_visible = !discussion_open && !profile_open;
    let is_active = state.active_chat == Some(chat_id);
    let forum_page = vm.get().forum_page().collectAsStateWithLifecycle().get();
    let forum_paging = state.messages.forum_paging;
    let in_forum = is_active
        && (state.messages.forum_manage.posting_restriction.is_some()
            || !state.messages.forum_topics.is_empty()
            || forum_paging != crangram_client::ForumPaging::Complete);
    let topics_open = in_forum && forum_page == ForumPage::Topics;
    let topic_notice = state
        .messages
        .forum_manage
        .posting_restriction
        .filter(|_| is_active);
    let can_post = topic_notice.is_none()
        && contact_policy.can_send()
        && dialog.as_ref().is_none_or(|d| d.can_post);
    // A rich paste can send an attachment immediately, even without a focused editor.
    let accepts_paste =
        is_active && can_post && conversation_visible && !topics_open && !search_open;
    let auto_focus = layout.auto_focus_composer && accepts_paste;
    let cf_launch = composer_focus.clone();
    CollectFlow(
        (chat_id, auto_focus, composer_state.id()),
        coroflow::flow(async move |emitter| {
            if auto_focus {
                emitter.emit(()).await;
            }
        }),
        move |()| cf_launch.request_focus(),
    );

    let pending_text_val = drop
        .pending_text
        .get()
        .filter(|(target_chat, _)| *target_chat == chat_id)
        .map(|(_, text)| text);
    let cf_drop = composer_focus.clone();
    CollectFlow(
        (chat_id, pending_text_val.clone()),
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
        chat_id,
        scope: drop_scope,
        composer_state,
        composer_focus: composer_focus.clone(),
        vm,
    };

    let paste_events_ctx = paste_ctx.clone();
    CollectEvents(
        rememberClipboardPastes(),
        (chat_id, accepts_paste, composer_state.id()),
        move |data| {
            if accepts_paste && !vm.get().chat_dialog_open() {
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
        if vm.get().chat_dialog_open()
            || vm.get().chat_info_open()
            || media_vm.get().state().value().active_video.is_some()
        {
            return false;
        }
        if event.type_() == KeyEventType::KeyDown
            && event.key() == Key::F
            && (event.modifiers().meta || event.modifiers().ctrl)
        {
            vm.get().on_toggle_search(chat_id);
            return true;
        }
        if accepts_paste
            && try_shortcut_paste(event, PasteOrigin::PaneShortcut, &unhandled_paste_ctx)
        {
            return true;
        }
        if event.type_() != KeyEventType::KeyDown || event.key() != Key::Escape {
            return false;
        }
        if !selected_ids.get_non_reactive().ids.is_empty() {
            selected_ids.set(SelectedIds::default());
            return true;
        }
        if search_open {
            vm.get().on_close_search(chat_id);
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
        false
    });

    let msgs_slice = state.messages;
    let saved_chat = is_active && msgs_slice.saved_chat == Some(chat_id);
    let saved_browser = msgs_slice.saved_browser;
    let messages_arc = msgs_slice.active_messages;
    let edits_for_list = msgs_slice.interrupted_edits;
    let is_group = replies_inbox || matches!(chat_id, ChatId::Group(_) | ChatId::Channel(_));
    let is_broadcast_channel = dialog.as_ref().is_some_and(|d| d.is_channel);
    let show_group_avatars = is_group && !is_broadcast_channel;
    let is_secret = chat_id.is_secret();
    let secret_info = msgs_slice.active_secret_info;
    let history_loading = msgs_slice.history_loading;
    let history_error = msgs_slice.history_error;
    let has_more_history = msgs_slice.has_more_history && history_error.is_none();
    let first_unread_id = msgs_slice.first_unread_id;
    let read_inbox_max_id = msgs_slice.read_inbox_max_id;
    let voice_speed = msgs_slice.voice_playback_speed;
    let pinned_messages = msgs_slice.pinned_messages;
    let pinned_list = msgs_slice.pinned_list;
    let can_pin = pinned_list.can_pin && !is_secret && !replies_inbox;
    let in_chat_search = msgs_slice.in_chat_search;
    let jump_target_id = msgs_slice.jump_target_message_id;
    let jump_media_time = msgs_slice.jump_media_time;
    let message_read_by = msgs_slice.message_read_by;
    let unread_alerts = msgs_slice.unread_alerts;
    // Keep the topic position while the message timeline occupies the pane.
    let topic_lists = crate::topic_pages::rememberTopicLists();
    let forum_topics = msgs_slice.forum_topics;
    let forum_manage = msgs_slice.forum_manage;
    let forum_topic_layout = msgs_slice.forum_topic_layout;
    let active_forum_topic_id = msgs_slice.active_forum_topic_id;
    let group_ephemeral = vm
        .get()
        .group_ephemeral()
        .collectAsStateWithLifecycle()
        .get();
    let has_pinned_entry = !is_secret
        && !topics_open
        && (!pinned_messages.is_empty()
            || pinned_list.total_count > 0
            || pinned_list.error.is_some()
            || matches!(
                pinned_list.phase,
                crangram_client::SearchPhase::Failed | crangram_client::SearchPhase::Offline
            ));
    let selected_day = vm
        .get()
        .history_calendar()
        .collectAsStateWithLifecycle()
        .get();
    if let Some(day) = selected_day {
        crate::schedule_picker::HistoryCalendar(
            crate::calendar_days::CalendarOwner::Chat(chat_id, vm),
            day,
            palette,
            move || vm.get().on_history_calendar(None),
            move |chosen| vm.get().on_jump_to_day(chat_id, chosen),
        );
    }
    let topic_layouts_open = vm
        .get()
        .topic_layouts_open()
        .collectAsStateWithLifecycle()
        .get();
    if in_forum && topic_layouts_open {
        TopicLayoutSheet(forum_topic_layout, palette, vm);
    }
    let pinned_list_open = vm
        .get()
        .pinned_list_open()
        .collectAsStateWithLifecycle()
        .get();
    let in_topic = in_forum && !topics_open;
    BackHandler(
        in_topic && !search_open && selected_day.is_none() && !pinned_list_open,
        move || {
            vm.get().on_show_topics(chat_id);
        },
    );
    BackHandler(
        search_open && selected_day.is_none() && !pinned_list_open,
        move || {
            vm.get().on_close_search(chat_id);
        },
    );
    let unread_count = dialog.as_ref().map_or(0, |d| d.unread_count);
    let max_msg_id = messages_arc.last().map_or(0, |m| m.id);
    let tail_outgoing = messages_arc.last().is_some_and(|m| m.outgoing);

    let arrivals = remember(|| Rc::new(RefCell::new(Arrivals::default()))).with(Rc::clone);
    let arrived = if is_active && !history_loading {
        arrivals
            .borrow_mut()
            .observe(messages_arc.iter().map(|message| message.id))
    } else {
        0
    };
    // The newest bubble. It keeps this id when the server confirms the message.
    let tail = messages_arc
        .last()
        .map(|message| arrivals.borrow().first_id(message.id));
    let tide = local_tide();
    let opening_tide = tide.clone();
    LaunchedEffect(chat_id, async move |_| {
        if let Some(tide) = opening_tide {
            tide.swell();
        }
    });

    // Track new messages arriving while scrolled up vs near bottom.
    LaunchedEffect((chat_id, is_active, tail), async move |_| {
        let Some(tail) = tail.filter(|_| is_active) else {
            return;
        };
        let prev = last_tail_id.get_non_reactive();
        last_tail_id.set(Some((chat_id, tail)));
        if let Some((prev_chat_id, prev_id)) = prev
            && prev_chat_id == chat_id
            && prev_id != tail
        {
            if arrived > 0
                && let Some(tide) = &tide
            {
                tide.splash(if tail_outgoing {
                    Splash::Sent
                } else {
                    Splash::Received
                });
            }
            if tail_outgoing || list_state.first_visible_item_index_non_reactive() <= 1 {
                trail.show_row(0, 0.0);
                unseen_below.set(0);
            } else {
                unseen_below.set(unseen_below.get_non_reactive().saturating_add(1));
            }
        }
    });

    let now_unix = unix_time_secs() as i64;
    let history_avail = if has_more_history || history_loading {
        HistoryAvailability::HasMore
    } else {
        HistoryAvailability::Exhausted
    };
    let offer = msgs_slice
        .sponsored
        .filter(|card| card.key.chat == chat_id && is_active && !topics_open);
    let channel = offer
        .as_ref()
        .filter(|card| matches!(card.key.chat, ChatId::Channel(_)));
    // A different connection restarts the gesture inside the lazy column.
    let reveal = channel.map(|card| {
        key(card.key.clone(), || {
            let shown = rememberMutableStateOf(|| false);
            remember(move || {
                Rc::new(crate::sponsored::Reveal {
                    list: list_state,
                    shown,
                })
            })
            .with(Rc::clone)
        })
    });
    let slots = msgs_slice.sponsored_history.as_ref().and_then(|batch| {
        if !is_active
            || !is_broadcast_channel
            || topics_open
            || active_forum_topic_id.is_some()
            || batch.cards.is_empty()
            || batch.cards.iter().any(|card| card.key.chat != chat_id)
        {
            return None;
        }
        let start = messages_arc.iter().find(|m| m.id > 0 && !m.is_service)?.id;
        // Keep existing placements attached to the same posts when older pages arrive.
        let start = key(chat_id, || remember(move || start).with(|value| *value));
        Some(HistorySlots::new(batch, start))
    });
    let mut rows = build_timeline(
        &messages_arc,
        first_unread_id,
        history_avail,
        now_unix,
        slots,
    );
    if let Some(card) = channel
        && reveal.as_ref().is_some_and(|edge| edge.shown.get())
    {
        rows.push(TimelineItem::Sponsored(Arc::clone(card)));
        LaunchedEffect(card.key.clone(), async move |_| {
            list_state.scroll_to_item(0, 0.);
        });
    }
    let bot_offer = offer.filter(|card| matches!(card.key.chat, ChatId::User(_)) && !search_open);
    let timeline = Rc::new(rows);
    let total_items = timeline.len();

    // When opening a chat with many unread messages, anchor near the first unread divider
    // rather than jumping straight to the bottom and marking everything read.
    let unread_anchor_rev_idx = if unread_count > 0 {
        timeline
            .iter()
            .position(|item| matches!(item, TimelineItem::UnreadDivider))
            .or_else(|| {
                first_unread_id.and_then(|target| {
                    timeline.iter().position(|item| match item {
                        TimelineItem::Message { msg_id, .. } => *msg_id == target,
                        TimelineItem::Album {
                            first_msg_id,
                            last_msg_id,
                            ..
                        } => target >= *first_msg_id && target <= *last_msg_id,
                        _ => false,
                    })
                })
            })
            .map(|pos| total_items - 1 - pos)
    } else {
        None
    };
    LaunchedEffect(
        (chat_id, is_active, history_loading, unread_anchor_rev_idx),
        async move |_| {
            if !is_active || history_loading || total_items == 0 {
                return;
            }
            if anchored_unread.get_non_reactive() {
                return;
            }
            anchored_unread.set(true);
            if let Some(rev_idx) = unread_anchor_rev_idx
                && rev_idx > 4
            {
                list_state.scroll_to_item(rev_idx.saturating_sub(3), 0.0);
            }
        },
    );

    // Viewport-based debounced read receipts: only advance read_inbox_max_id for messages
    // actually visible in the viewport after a brief dwell.
    let timeline_read = Rc::clone(&timeline);
    let is_reading = is_active && !topics_open && conversation_visible;
    let stale = msgs_slice.stale_paid_previews;
    if is_reading
        && !history_loading
        && !stale.is_empty()
        && vm
            .get()
            .connection()
            .collectAsStateWithLifecycle()
            .get()
            .can_submit_message()
    {
        let rows = Rc::clone(&timeline);
        CollectFlow(
            (target, total_items, max_msg_id, Arc::clone(&stale)),
            snapshotFlow(move || {
                list_state
                    .with_layout_info(|info| {
                        info.visible_items_info
                            .iter()
                            .filter_map(|item| {
                                if item.offset + item.size <= info.viewport_start_offset
                                    || item.offset >= info.viewport_end_offset
                                {
                                    return None;
                                }
                                let index = total_items.checked_sub(item.index + 1)?;
                                let TimelineItem::Message { msg_id, .. } = rows.get(index)? else {
                                    return None;
                                };
                                stale.contains(msg_id).then_some(*msg_id)
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            })
            .distinct_until_changed()
            .filter(|ids| !ids.is_empty()),
            move |ids| vm.get().on_paid_previews_visible(ids),
        );
    }
    CollectFlow(
        (
            target,
            is_reading,
            history_loading,
            total_items,
            max_msg_id,
            read_inbox_max_id,
        ),
        snapshotFlow(move || {
            if !is_reading || history_loading || total_items == 0 {
                return None::<i64>;
            }
            list_state
                .with_layout_info(|info| {
                    let vis_start = info.viewport_start_offset + 8.0;
                    let vis_end = info.viewport_end_offset - 8.0;
                    let mut max_vis_id = 0_i64;
                    for item in &info.visible_items_info {
                        let item_end = item.offset + item.size;
                        if item_end <= vis_start || item.offset >= vis_end {
                            continue;
                        }
                        if item.index >= total_items {
                            continue;
                        }
                        let fwd_idx = total_items - 1 - item.index;
                        let candidate_id = match timeline_read.get(fwd_idx) {
                            Some(TimelineItem::Message { msg_id, .. }) => *msg_id,
                            Some(TimelineItem::Album { last_msg_id, .. }) => *last_msg_id,
                            _ => 0,
                        };
                        if candidate_id > 0
                            && candidate_id <= i64::from(i32::MAX)
                            && candidate_id > max_vis_id
                        {
                            max_vis_id = candidate_id;
                        }
                    }
                    (max_vis_id > 0).then_some(max_vis_id)
                })
                .flatten()
        })
        .distinct_until_changed()
        .debounce(READ_RECEIPT_DEBOUNCE),
        move |max_vis_opt| {
            let Some(max_vis_id) = max_vis_opt else {
                return;
            };
            let last_sent = last_marked
                .get_non_reactive()
                .filter(|(marked, _)| *marked == target)
                .map_or(0, |(_, id)| id);
            let floor = read_inbox_max_id.max(last_sent);
            if max_vis_id > floor {
                last_marked.set(Some((target, max_vis_id)));
                vm.get().on_mark_read(chat_id, max_vis_id);
            }
        },
    );

    let last_older_total = rememberMutableStateOf(|| None::<(DraftTarget, usize)>);
    // Auto-fetch older messages when scrolling close to the top of the reversed timeline,
    // using the actual last visible item index rather than only the first visible index.
    CollectFlow(
        (
            target,
            is_reading,
            has_more_history,
            is_secret,
            history_loading,
            total_items,
        ),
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
            if is_reading
                && has_more_history
                && !is_secret
                && !history_loading
                && first_visible > 0
                && total_items > 4
                && last_visible.is_some_and(|idx| idx.saturating_add(6) >= total_items)
                && last_older_total.get_non_reactive() != Some((target, total_items))
            {
                last_older_total.set(Some((target, total_items)));
                vm.get().on_load_older();
            }
        },
    );

    let bubble_max_w = BubbleLook::current().widest(layout.max_width_dp);
    let msgs_for_reply = Arc::clone(&messages_arc);
    let msgs_for_list = Arc::clone(&messages_arc);
    let msgs_for_gallery = Arc::clone(&messages_arc);
    let messages_for_up = messages_arc;
    let timeline_for_reply = Rc::clone(&timeline);

    let on_up_empty = Callback::new(move || {
        if let Some(target) = find_last_editable_outgoing(&messages_for_up, chat_id) {
            vm.get().on_set_composer_mode(ComposerMode::Edit {
                message_id: target.id,
                original: crangram_client::format_mentions_as_markdown(
                    &target.text,
                    &target.entities,
                ),
                has_replaceable_media: target.can_replace_media(chat_id),
            });
        }
    });

    let jump = move |id, origin| {
        trail.request(id, origin);
        if let Some(pos) = timeline_for_reply
            .iter()
            .position(|item| item.contains_message(id, &msgs_for_reply))
        {
            vm.get().on_show_messages();
            trail.loaded(id, timeline_for_reply.len() - 1 - pos);
            vm.get().on_highlight_message(id);
        } else {
            vm.get().on_jump_to_message(chat_id, id);
        }
    };
    let navigate = jump.clone();
    let on_jump_to_reply = IdCallback::new(move |id| jump(id, JumpOrigin::Reply));
    let on_navigate = IdCallback::new(move |id| navigate(id, JumpOrigin::Navigation));

    // When JumpToMessage loads an older history window containing the target, scroll & highlight it.
    // A replacement history window can contain a different post at the same list length.
    let jump_index = jump_target_id.and_then(|target| {
        timeline
            .iter()
            .position(|item| item.contains_message(target, &msgs_for_list))
            .map(|pos| timeline.len() - 1 - pos)
    });
    LaunchedEffect(
        (chat_id, jump_target_id, jump_media_time, jump_index),
        async move |_| {
            let Some(target) = jump_target_id else {
                last_jumped_id.set(None);
                return;
            };
            if last_jumped_id.get_non_reactive() == Some((target, jump_media_time)) {
                return;
            }
            if let Some(rev_idx) = jump_index {
                last_jumped_id.set(Some((target, jump_media_time)));
                if let Some(at) = jump_media_time {
                    media_vm.get().on_linked_playback(chat_id, target, at);
                }
                trail.loaded(target, rev_idx);
                vm.get().on_jump_handled(chat_id, target);
            }
        },
    );

    let secret_ttl = secret_info.as_ref().map_or(0, |s| s.ttl_seconds);
    let pending_secret = dialog.as_ref().is_some_and(|d| d.pending_secret_request);
    let is_muted = dialog.as_ref().is_some_and(|d| d.muted);
    let recording = state.recording;
    let has_discussion = msgs_slice.has_discussion;
    let chat_title = dialog
        .as_ref()
        .map_or_else(String::new, |d| d.title.clone());
    let active_drop_hover = if can_post {
        pane_drag_hover
            .get()
            .or_else(|| global_drag_hover.filter(|hover| hover.position.is_none()))
    } else {
        None
    };

    let mut root_modifier = modifier.fill_max_height();
    if accepts_paste {
        root_modifier = root_modifier.on_preview_key_event(move |event| {
            !vm.get().chat_dialog_open()
                && try_shortcut_paste(event, PasteOrigin::FocusedComposer, &paste_ctx)
        });
    }
    if can_post {
        let cf_drop = composer_focus.clone();
        let target = DragAndDropTarget::new()
            .on_entered(move |payload| {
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
                if vm.get().chat_dialog_open() {
                    return false;
                }
                if !dropped.items.is_empty() {
                    send_dropped_items(
                        drop_scope,
                        dropped.items.clone(),
                        vm.get().dropped_files(chat_id),
                    );
                } else if let Some(text) = dropped_text_payload(dropped) {
                    append_text_to_composer(composer_state, &text, &cf_drop);
                }
                true
            });
        root_modifier = root_modifier.drag_and_drop_target(target);
    }

    let topic_name = forum_topics
        .iter()
        .find(|topic| in_topic && Some(topic.id) == active_forum_topic_id)
        .map(|topic| topic.title.clone());
    let topic_title = in_topic.then(|| {
        topic_name
            .clone()
            .unwrap_or_else(|| "All messages".to_owned())
    });

    // The tabs name the open topic, so the header keeps the name of the forum.
    let has_topic_tabs =
        in_topic && !search_open && forum_topic_layout != ForumTopicLayout::VerticalList;
    let open_topic = active_forum_topic_id.map_or(OpenTopic::All, OpenTopic::Topic);

    let pane_size = rememberMutableStateOf(|| Size::ZERO);
    let top_overlay_size = rememberMutableStateOf(|| Size::ZERO);
    let bottom_overlay_size = rememberMutableStateOf(|| Size::ZERO);
    let insets = window_insets();
    let safe_top = insets.safe_area.top;
    let safe_bottom = insets.safe_area.bottom.max(insets.ime.bottom);
    let top_chrome_h = top_overlay_size.get().height.max(safe_top);
    let bottom_chrome_h = bottom_overlay_size.get().height.max(safe_bottom);

    let pane_height = pane_size.get().height;
    let header_place = if search_open && pane_height > 0.0 {
        Modifier::empty().height_in(0.0, (pane_height - safe_bottom).max(0.0))
    } else {
        Modifier::empty()
    };
    let pinned_for_dialog = Arc::clone(&pinned_messages);
    let pinned_list_for_dialog = pinned_list.clone();
    let jump_for_dialog = on_navigate.clone();
    let pane = rememberMutableStateOf(|| Rect::EMPTY);
    let visible =
        is_reading && !search_open && selection.is_none() && lightbox_photo.get().is_none();
    let area = crate::sponsored::Viewport {
        pane,
        top: top_chrome_h,
        bottom: bottom_chrome_h,
        visible,
    };
    let root_modifier = root_modifier
        .report_size_state(pane_size)
        .report_window_rect_state(pane);
    Box(root_modifier, BoxSpec::new(), move || {
        let paid_title = dialog
            .as_ref()
            .filter(|peer| {
                peer.id == chat_id
                    && !peer.title.is_empty()
                    && (private_text.sending
                        || private_text.quote.is_some_and(|q| q.recipient == chat_id))
            })
            .map(|peer| peer.title.clone());
        let dialog_col = dialog.clone();
        let timeline_col = Rc::clone(&timeline);
        let msgs_col = Arc::clone(&msgs_for_list);
        let edits_col = Arc::clone(&edits_for_list);
        let pinned_col = Arc::clone(&pinned_messages);
        let pinned_list_col = pinned_list.clone();
        let unread_alerts_col = unread_alerts.clone();
        let forum_topics_page = Arc::clone(&forum_topics);
        let topics_col = Arc::clone(&forum_topics);
        let topic_name = topic_name.clone();
        let forum_manage_page = forum_manage.clone();
        let group_ephemeral_top = Arc::clone(&group_ephemeral);
        let topic_title = topic_title.clone();
        let history_error = history_error.clone();
        let search_col = in_chat_search.clone();
        let jump_col = on_navigate.clone();
        let composer_mode_col = composer_mode.clone();
        let composer_focus_col = composer_focus.clone();
        let on_up_col = on_up_empty.clone();

        let timeline_view = Rc::clone(&timeline_col);
        let reveal = reveal.clone();
        let msgs_box = Arc::clone(&msgs_col);
        let edits_box = Arc::clone(&edits_col);
        let jump_cb = on_jump_to_reply.clone();
        let arrivals_box = Rc::clone(&arrivals);

        Box(
            timeline_surface(
                conversation_visible.then_some(chat_id),
                top_chrome_h,
                bottom_chrome_h,
            ),
            BoxSpec::new(),
            move || {
                if topics_open {
                    ForumTopicsPage(
                        chat_id,
                        ForumTopicsModel {
                            topics: Arc::clone(&forum_topics_page),
                            paging: forum_paging,
                            manage: forum_manage_page.clone(),
                            layout: forum_topic_layout,
                        },
                        topic_lists,
                        CoveredEdges {
                            top: top_chrome_h,
                            bottom: bottom_chrome_h,
                        },
                        palette,
                        vm,
                    );
                    return;
                }
                let tl = Rc::clone(&timeline_view);
                let msgs_view = Arc::clone(&msgs_box);
                let edits_view = Arc::clone(&edits_box);
                let jump_inner = jump_cb.clone();
                let arrivals_view = Rc::clone(&arrivals_box);
                let history = move || {
                    LazyColumn(
                        Modifier::empty().fill_max_size(),
                        list_state,
                        LazyColumnSpec::new().reverse_layout(true).content_padding(
                            PaddingValues::new(
                                12.0,
                                top_chrome_h + 4.0,
                                12.0,
                                bottom_chrome_h + 6.0,
                            ),
                        ),
                        move |scope| {
                            let tl_key = Rc::clone(&tl);
                            let tl_type = Rc::clone(&tl);
                            let tl_body = Rc::clone(&tl);
                            let msgs_body = Arc::clone(&msgs_view);
                            let edits_body = Arc::clone(&edits_view);
                            let arrivals_body = Rc::clone(&arrivals_view);
                            let arrivals_key = Rc::clone(&arrivals_view);
                            scope.items(
                                LazyItems::new(total_items)
                                    .key(move |rev_idx| {
                                        tl_key[total_items - 1 - rev_idx]
                                            .stable_key(&arrivals_key.borrow())
                                    })
                                    .content_type(move |rev_idx| {
                                        tl_type[total_items - 1 - rev_idx].content_type()
                                    }),
                                move |rev_idx| {
                                    let item = tl_body[total_items - 1 - rev_idx].clone();
                                    match item {
                                        TimelineItem::Sponsored(card) => {
                                            crate::sponsored::Sponsor(card, area, palette, vm);
                                        }
                                        TimelineItem::LoadOlder => {
                                            LoadOlderRow(history_loading, palette, vm);
                                        }
                                        TimelineItem::DateDivider { label, day } => {
                                            let pill =
                                                crangram_client::HistoryDay::from_unix_days(day)
                                                    .map_or_else(Modifier::empty, |date| {
                                                        Modifier::empty()
                                                            .test_tag("history-day")
                                                            .content_description("Jump to date")
                                                            .clickable(move |_: Point| {
                                                                vm.get().on_history_calendar(Some(
                                                                    date,
                                                                ));
                                                            })
                                                    });
                                            PillDivider(pill, label, palette);
                                        }
                                        TimelineItem::UnreadDivider => {
                                            UnreadDividerRow(palette);
                                        }
                                        TimelineItem::Album {
                                            start_index,
                                            count,
                                            first_msg_id,
                                            last_msg_id,
                                            grouped_with_prev,
                                            grouped_with_next,
                                        } => {
                                            let end = (start_index + count).min(msgs_body.len());
                                            let Some(slice) = msgs_body.get(start_index..end)
                                            else {
                                                return;
                                            };
                                            let arrives = slice.last().and_then(|last| {
                                                rememberEntrance(&arrivals_body, last)
                                            });
                                            let album_items: Arc<[ChatMessage]> = Arc::from(slice);
                                            let album_edits = Arc::clone(&edits_body);
                                            let top_gap =
                                                BubbleLook::current().gap_before(grouped_with_prev);
                                            let is_highlighted =
                                                highlighted_msg.is_some_and(|id| {
                                                    id >= first_msg_id && id <= last_msg_id
                                                });
                                            let is_selected = {
                                                let sel = selected_ids.get();
                                                slice.iter().any(|m| sel.contains(chat_id, m.id))
                                            };
                                            let on_open_actions = IdCallback::new(move |msg_id| {
                                                if !selected_ids.get_non_reactive().ids.is_empty() {
                                                    toggle_selected_id(
                                                        selected_ids,
                                                        chat_id,
                                                        msg_id,
                                                    );
                                                } else {
                                                    selected_msg.set(Some(
                                                        MessageSelection::Actions(chat_id, msg_id),
                                                    ));
                                                    if is_group && !is_secret {
                                                        vm.get().on_load_message_read_by(
                                                            chat_id, msg_id,
                                                        );
                                                    }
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
                                                            chat_id,
                                                            items: Arc::clone(&album_items),
                                                            interrupted_edits: Arc::clone(
                                                                &album_edits,
                                                            ),
                                                            is_group,
                                                            grouped_with_prev,
                                                            grouped_with_next,
                                                            highlighted: is_highlighted
                                                                || is_selected,
                                                            bubble_max_w,
                                                            media_vm,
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
                                        TimelineItem::Message {
                                            msg_index,
                                            grouped_with_prev,
                                            grouped_with_next,
                                            ..
                                        } => {
                                            let Some(msg) = msgs_body.get(msg_index).cloned()
                                            else {
                                                return;
                                            };
                                            let top_gap =
                                                BubbleLook::current().gap_before(grouped_with_prev);
                                            let is_highlighted = highlighted_msg == Some(msg.id);
                                            let interrupted_edit = edits_body
                                                .iter()
                                                .find(|e| e.message_id == msg.id)
                                                .cloned();
                                            let is_checked =
                                                selected_ids.get().contains(chat_id, msg.id);
                                            let jump_msg = jump_inner.clone();
                                            let arrives = rememberEntrance(&arrivals_body, &msg);
                                            let on_reply = (can_post
                                                && !msg.is_service
                                                && !msg.delivery.can_recover())
                                            .then(|| {
                                                let reply_id = msg.id;
                                                let preview_reply = msg.reply_label();
                                                Callback::new(move || {
                                                    vm.get().on_set_composer_mode(
                                                        ComposerMode::Reply {
                                                            message_id: reply_id,
                                                            preview: preview_reply.clone().into(),
                                                        },
                                                    );
                                                })
                                            });
                                            let on_quick_react = (!is_secret
                                                && !replies_inbox
                                                && !msg.is_service
                                                && !msg.delivery.can_recover()
                                                && msg.id > 0
                                                && msg.id <= i64::from(i32::MAX))
                                            .then(|| {
                                                let react_id = msg.id;
                                                Callback::new(move || {
                                                    let reactions = vm.get().reactions().value();
                                                    if reactions.active_chat_reactions.is_disabled()
                                                    {
                                                        return;
                                                    }
                                                    let reaction =
                                                        reactions.catalog.default_reaction;
                                                    vm.get().on_toggle_reaction(
                                                        chat_id, react_id, reaction,
                                                    );
                                                })
                                            });
                                            Box(
                                                arriving(Modifier::empty(), arrives)
                                                    .fill_max_width()
                                                    .padding_each(0.0, top_gap, 0.0, 0.0),
                                                BoxSpec::new(),
                                                move || {
                                                    MessageItemRow(
                                                        MessageRowData {
                                                            interrupted_edit: interrupted_edit
                                                                .clone(),
                                                            chat_id,
                                                            msg: msg.clone(),
                                                            is_group,
                                                            show_sender_avatar: show_group_avatars,
                                                            inbox_reply: replies_inbox
                                                                && !msg.outgoing
                                                                && !msg.is_service
                                                                && msg.sender_id != Some(chat_id),
                                                            grouped_with_prev: !replies_inbox
                                                                && grouped_with_prev,
                                                            grouped_with_next: !replies_inbox
                                                                && grouped_with_next,
                                                            highlighted: is_highlighted
                                                                || is_checked,
                                                            checked: is_checked,
                                                            bubble_max_w,
                                                            media_vm,
                                                            voice_speed,
                                                            selected_msg,
                                                            selected_ids,
                                                            on_reply: on_reply.clone(),
                                                            on_quick_react: on_quick_react.clone(),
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
                };
                if let Some(connection) = reveal.clone() {
                    cranpose::NestedScroll(connection, history);
                } else {
                    history();
                }
                if search_open {
                    return;
                }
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
                let rows = Rc::clone(&timeline_view);
                let keys = Rc::clone(&arrivals_box);
                let alerts_box = unread_alerts_col.clone();
                Column(
                    Modifier::empty().align(Alignment::BOTTOM_END).padding_each(
                        0.0,
                        0.0,
                        0.0,
                        bottom_chrome_h,
                    ),
                    ColumnSpec::new().horizontal_alignment(HorizontalAlignment::End),
                    move || {
                        crate::unread_alerts_overlay::UnreadAlertsOverlay(
                            chat_id,
                            alerts_box.clone(),
                            palette,
                            vm,
                        );
                        let rows = Rc::clone(&rows);
                        let keys = Rc::clone(&keys);
                        ScrollToBottomOverlay(
                            list_state,
                            ReadingOrder::Up,
                            trail,
                            move |key| {
                                let arrivals = keys.borrow();
                                rows.iter()
                                    .rev()
                                    .position(|item| item.stable_key(&arrivals) == key)
                            },
                            unseen_below.get().max(unread_count),
                            palette,
                            move || {
                                trail.show_row(0, 0.0);
                                unseen_below.set(0);
                            },
                        );
                    },
                );
            },
        );

        crate::message_effect::MessageEffectOverlay(chat_id, vm);
        // The forum scaffold measures its own controls together with the chat header.
        if !topics_open {
            ListVeil(list_state, ListGrows::Up, HeaderWords::title(safe_top));
        }

        let topics_top = Arc::clone(&topics_col);
        let translation = translation.clone();
        let bot_offer = bot_offer.clone();
        Column(
            header_place
                .clone()
                .fill_max_width()
                .align(Alignment::TOP_CENTER)
                .report_size_state(top_overlay_size)
                .padding_each(0.0, safe_top, 0.0, 0.0),
            ColumnSpec::new(),
            move || {
                ChatHeader(
                    chat_id,
                    dialog_col.clone(),
                    ChatHeaderFlags {
                        has_discussion,
                        secret_ttl,
                        show_back: layout.show_back || in_topic,
                        search_open,
                        width: layout.max_width_dp,
                        topics_open,
                        in_forum,
                        has_pinned: has_pinned_entry,
                        translations_disabled,
                        translation: translation.clone(),
                    },
                    topic_title.clone().filter(|_| !has_topic_tabs),
                    palette,
                    vm,
                );
                if let Some(card) = bot_offer.as_ref() {
                    crate::sponsored::Sponsor(
                        Arc::clone(card),
                        crate::sponsored::Viewport {
                            top: safe_top,
                            ..area
                        },
                        palette,
                        vm,
                    );
                }
                if has_topic_tabs && forum_topic_layout == ForumTopicLayout::TopTabs {
                    TopicTabs(
                        chat_id,
                        Arc::clone(&topics_top),
                        open_topic,
                        "topic-top-tabs",
                        palette,
                        vm,
                    );
                }
                if saved_chat && !search_open {
                    saved_sheet::SavedButton(vm, palette);
                }
                if is_group && !topics_open && !group_ephemeral_top.temporary_posts.is_empty() {
                    crate::private_ephemeral_banner::PrivateBotResponsesBanner(
                        chat_id,
                        group_ephemeral_top.temporary_posts.clone(),
                        palette,
                        vm,
                    );
                }
                let last_error = rememberLatest(history_error.clone());
                Unfolding(history_error.is_some(), move || {
                    let Some(message) = last_error.clone() else {
                        return;
                    };
                    Row(
                        crate::glass::panel(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_symmetric(14.0, 4.0),
                            22.0,
                            palette.surface,
                        )
                        .padding_symmetric(12.0, 8.0),
                        RowSpec::new()
                            .vertical_alignment(VerticalAlignment::CenterVertically)
                            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            Box(
                                Modifier::empty()
                                    .size_points(28.0, 28.0)
                                    .background(Color::from_rgba_u8(245, 166, 35, 36))
                                    .rounded_corners(14.0),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    VectorIcon(IconKind::Alert, palette.warning_amber, 16.0);
                                },
                            );
                            Text(
                                message.clone(),
                                Modifier::empty().weight(1.0),
                                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            );
                            Text(
                                "Retry",
                                Modifier::empty()
                                    .test_tag("retry-history")
                                    .clickable(move |_: Point| vm.get().on_retry_history())
                                    .padding_symmetric(6.0, 4.0),
                                text_style(14.0, FontWeight::SEMI_BOLD, palette.accent_text),
                            );
                            VectorIconButton(
                                IconKind::Close,
                                IconButtonSpec::compact(
                                    Color::TRANSPARENT,
                                    palette.text_secondary,
                                    28.0,
                                ),
                                move || vm.get().on_dismiss_history_error(),
                            );
                        },
                    );
                });
                let search_results = search_col.clone();
                let search_jump = jump_col.clone();
                Unfolding(search_open, move || {
                    InChatSearchBar(
                        chat_id,
                        search_results.clone(),
                        search_jump.clone(),
                        palette,
                        vm,
                    );
                });
                let has_pins = !pinned_col.is_empty()
                    && !pinned_list_col.banner_dismissed
                    && !topics_open
                    && !search_open;
                let pins = rememberLatest(has_pins.then(|| Arc::clone(&pinned_col)));
                let pin_total = pinned_list_col.total_count;
                let pin_jump = jump_col.clone();
                Unfolding(has_pins, move || {
                    let Some(pins) = pins.clone() else {
                        return;
                    };
                    let permissions = if can_pin {
                        PinPermissions::CanUnpin
                    } else {
                        PinPermissions::ReadOnly
                    };
                    PinnedMessageBanner(
                        chat_id,
                        pins,
                        pin_total,
                        permissions,
                        pin_jump.clone(),
                        palette,
                        vm,
                    );
                });
                if pending_secret && let ChatId::Secret(secret_id) = chat_id {
                    PendingSecretRequestBanner(secret_id, palette, vm);
                }
            },
        );

        let draft_jump = on_jump_to_reply.clone();
        let recording_col = recording.clone();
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
                if topics_open || search_open {
                    return;
                }
                if has_topic_tabs && forum_topic_layout == ForumTopicLayout::BottomStrip {
                    TopicTabs(
                        chat_id,
                        Arc::clone(&topics_col),
                        open_topic,
                        "topic-bottom-tabs",
                        palette,
                        vm,
                    );
                }
                let active_selection = selected_ids.get().ids;
                if !active_selection.is_empty() {
                    let selected_count = active_selection.len();
                    let copy_text = format_selected_copy_text(&msgs_col, &active_selection);
                    let can_copy = !copy_text.is_empty();
                    let forward_ids: Vec<i32> = msgs_col
                        .iter()
                        .filter(|m| active_selection.contains(&m.id))
                        .filter_map(|m| m.forward_id(chat_id))
                        .collect();
                    let can_forward = !forward_ids.is_empty();
                    let review = crate::message_removal::Removal::prepare(
                        chat_id,
                        vm,
                        deletion,
                        msgs_col.iter().filter(|m| active_selection.contains(&m.id)),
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
                                    chat_id,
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
                } else if let Some(title) = &paid_title
                    && matches!(composer_mode_col, ComposerMode::Normal)
                {
                    crate::paid_text::PrivateTextBar(
                        draft,
                        title,
                        private_text,
                        safe_bottom,
                        palette,
                        vm,
                    );
                } else if !contact_policy.can_send() {
                    ContactBar(contact_policy, palette, vm);
                } else if let Some(reason) = topic_notice {
                    TopicNotice(reason, chat_id, palette, vm);
                } else if !can_post && !pending_secret {
                    Unfolding(is_muted, move || UnmuteBar(chat_id, palette, vm));
                } else {
                    ComposerArea(
                        ComposerBindings {
                            chat_id,
                            composer_state,
                            composer_mode: composer_mode_col.clone(),
                            composer_focus: composer_focus_col.clone(),
                            on_up_empty: on_up_col.clone(),
                            on_open_reply: draft_jump.clone(),
                            show_emojis,
                            show_attach,
                            recording: recording_col.clone(),
                            input_placeholder: topic_name
                                .clone()
                                .map_or(Cow::Borrowed("Message…"), |topic| {
                                    Cow::Owned(format!("Message {topic}"))
                                }),
                            input_test_tag: "composer",
                            send_override: None,
                            schedule_mode: ComposerScheduleMode::Enabled,
                        },
                        palette,
                        vm,
                    );
                }
            },
        );
        if let Some(hover) = active_drop_hover.clone() {
            DropZoneOverlay(chat_title.clone(), hover, palette);
        }
    });

    if saved_chat && let Some(browser) = saved_browser {
        saved_sheet::SavedSheet(browser, vm, palette);
    }
    if pinned_list_open {
        crate::pinned_sheet::PinnedMessagesDialog(
            chat_id,
            pinned_for_dialog,
            pinned_list_for_dialog,
            jump_for_dialog,
            Callback::new(move || vm.get().on_close_pinned_list()),
            palette,
            vm,
        );
    }

    crate::star_reaction::ReviewSlot(chat_id, vm, palette);
    crate::forward_dialog::QuotePickerSlot(vm, services, palette);
    if let Some(MessageSelection::Forward(_, ids)) = selection {
        crate::forward_dialog::ForwardDialog(chat_id, ids, services, palette, move || {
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
                chat_id,
                deletion,
                msg,
                is_secret,
                can_post,
                can_pin,
                selected_msg,
                selected_ids,
                read_by: message_read_by,
            },
            palette,
            vm,
        );
    }

    if let Some(photo) = lightbox_photo.get() {
        let items = collect_gallery_items(chat_id, &msgs_for_gallery);
        let target = (photo.chat, photo.message_id);
        MediaGalleryDialog(
            items,
            target,
            palette,
            Callback::new(move || lightbox_photo.set(None)),
            Some(vm),
        );
    }

    if let Some(viewer) = vm
        .get()
        .ephemeral_viewer()
        .collectAsStateWithLifecycle()
        .get()
    {
        crate::ephemeral_media_view::EphemeralMediaViewerModal(viewer, palette, vm);
    }
}

#[composable]
fn LoadOlderRow(loading: bool, palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    Box(
        Modifier::empty().fill_max_width().padding_vertical(4.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if loading {
                Row(
                    Modifier::empty()
                        .background(palette.sidebar_bg)
                        .rounded_corners(12.0)
                        .padding_symmetric(12.0, 5.0),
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
                            "Loading older messages…",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    },
                );
            } else {
                Box(
                    Modifier::empty()
                        .height_in(30.0, f32::INFINITY)
                        .background(palette.surface)
                        .rounded_corners(10.0)
                        .clickable(move |_: Point| vm.get().on_load_older())
                        .padding_symmetric(12.0, 5.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            "Load older messages",
                            Modifier::empty(),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn CenteredPillDivider(label: String, palette: CrangramPalette) {
    PillDivider(Modifier::empty(), label, palette);
}

#[composable]
fn PillDivider(modifier: Modifier, label: String, palette: CrangramPalette) {
    // Clear glass leaves the words on the background itself.
    let (place, style) = if is_clear() {
        (
            modifier,
            text_style(15.5, FontWeight::MEDIUM, palette.text_primary),
        )
    } else {
        (
            crate::glass::panel(modifier, 12.0, palette.sidebar_bg),
            text_style(11.5, FontWeight::SEMI_BOLD, palette.text_secondary),
        )
    };
    Box(
        Modifier::empty().fill_max_width().padding_vertical(5.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let label_box = label.clone();
            let style = style.clone();
            Box(
                place.clone().padding_symmetric(12.0, 3.0),
                BoxSpec::new(),
                move || {
                    Text(label_box.clone(), Modifier::empty(), style.clone());
                },
            );
        },
    );
}

#[composable]
fn UnreadDividerRow(palette: CrangramPalette) {
    Box(
        Modifier::empty().fill_max_width().padding_vertical(4.0),
        BoxSpec::new(),
        move || {
            Row(
                crate::glass::panel(
                    Modifier::empty().fill_max_width(),
                    13.0,
                    palette.accent_soft,
                )
                .padding_symmetric(12.0, 4.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::Center)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Unread messages",
                        Modifier::empty(),
                        text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
        },
    );
}

#[composable]
pub(crate) fn ScrollToBottomOverlay(
    list_state: LazyListState,
    order: ReadingOrder,
    trail: ReplyTrail,
    locate: impl Fn(u64) -> Option<usize> + Clone + 'static,
    badge: u32,
    palette: CrangramPalette,
    on_newest: impl Fn() + Clone + 'static,
) {
    let returning = trail.can_return();
    let away = returning || order.away_from_newest(list_state);
    let on_arrow = move || {
        if !trail.restore(&locate) {
            on_newest();
        }
    };
    Box(
        Modifier::empty()
            .align(Alignment::BOTTOM_END)
            .padding_each(0.0, 0.0, 14.0, 14.0),
        BoxSpec::new(),
        move || {
            let on_arrow = on_arrow.clone();
            AnimatedVisibility(
                away,
                (fade_in() + scale_in(0.3)).with_animation(LiquidMotion::bouncy()),
                (fade_out() + scale_out(0.3)).with_animation(colour_shift()),
                move || ScrollToBottomFab(returning, badge, palette, on_arrow.clone()),
            );
        },
    );
}

#[composable]
fn ScrollToBottomFab(
    returning: bool,
    badge: u32,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let click = Rc::new(on_click);
    Box(
        Modifier::empty().size_points(48.0, 54.0),
        BoxSpec::new().content_alignment(Alignment::BOTTOM_CENTER),
        move || {
            let c = Rc::clone(&click);
            Box(
                crate::glass::panel(
                    Modifier::empty()
                        .size_points(44.0, 44.0)
                        .test_tag("scroll-to-newest")
                        .content_description(if returning {
                            "Return to reply"
                        } else {
                            "Go to newest message"
                        }),
                    22.0,
                    palette.sidebar_bg,
                )
                .clickable(move |_: Point| c()),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    VectorIcon(
                        if returning {
                            IconKind::Reply
                        } else {
                            IconKind::ArrowDown
                        },
                        palette.text_primary,
                        20.0,
                    );
                },
            );
            if badge > 0 {
                Box(
                    popping(
                        entering(
                            Modifier::empty().align(Alignment::TOP_CENTER),
                            Entrance::Pop,
                        ),
                        badge,
                    )
                    .background(palette.accent)
                    .rounded_corners(10.0)
                    .padding_symmetric(6.0, 1.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            format_compact_u32(badge),
                            Modifier::empty(),
                            text_style(10.5, FontWeight::BOLD, palette.text_on_accent),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
fn TopicNotice(
    reason: &'static str,
    chat: ChatId,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let bottom = window_insets().safe_area.bottom;
    Row(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_each(12.0, 6.0, 12.0, bottom + 8.0),
            23.0,
            palette.surface,
        )
        .test_tag("forum-posting-restriction")
        .padding_symmetric(14.0, 10.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                reason,
                Modifier::empty().weight(1.0),
                text_style(14.0, FontWeight::MEDIUM, palette.text_primary),
            );
            PillButton(
                "Choose topic".into(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().test_tag("forum-choose-topic"),
                move || vm.get().on_show_topics(chat),
            );
        },
    );
}

#[composable]
fn ContactBar(
    policy: crangram_client::ContactPolicy,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    use crangram_client::ContactPolicy;
    let Some(reason) = policy.restriction() else {
        return;
    };
    let bottom = window_insets().safe_area.bottom;
    Row(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_each(12.0, 6.0, 12.0, bottom + 8.0),
            23.0,
            palette.surface,
        )
        .test_tag("contact-policy")
        .padding_symmetric(14.0, 10.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                reason.clone(),
                Modifier::empty().weight(1.0),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            if !matches!(policy, ContactPolicy::Checking | ContactPolicy::Replies) {
                let label = if policy == ContactPolicy::Unavailable {
                    "Retry"
                } else {
                    "Check again"
                };
                PillButton(
                    label.to_string(),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty().test_tag("contact-policy-retry"),
                    move || vm.get().on_refresh_contact_policy(),
                );
            }
        },
    );
}

#[composable]
fn PendingSecretRequestBanner(secret_id: i32, palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.secret_soft)
            .padding_symmetric(12.0, 9.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(IconKind::Lock, palette.secret_text, 16.0);
            Text(
                "Incoming Secret Chat request",
                Modifier::empty().weight(1.0),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.secret_text),
            );
            PillButton(
                "Decline".to_string(),
                palette.surface_elevated,
                palette.danger_red,
                Modifier::empty(),
                move || vm.get().on_decline_secret_chat(secret_id),
            );
            PillButton(
                "Accept".to_string(),
                palette.secret_green,
                palette.text_on_accent,
                Modifier::empty(),
                move || vm.get().on_accept_secret_chat(secret_id),
            );
        },
    );
}

#[composable]
pub(crate) fn EmptyChatPlaceholder(modifier: Modifier, palette: CrangramPalette) {
    let drag_hovering = rememberDragAndDropHover().value().is_some();
    let label = if drag_hovering {
        "Drop files or text onto a chat in the sidebar to send"
    } else {
        "Select a chat to start messaging"
    };
    let bg = if drag_hovering {
        palette.accent_soft
    } else {
        palette.sidebar_bg
    };
    let fg = if drag_hovering {
        palette.accent_text
    } else {
        palette.text_secondary
    };
    Box(
        modifier.fill_max_height(),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let mut card =
                glass_modal_modifier(Modifier::empty().width_in(260.0, 360.0), 22.0, palette)
                    .padding_symmetric(28.0, 24.0);
            if drag_hovering {
                card = card.background(bg).rounded_corners(22.0).border(
                    1.5,
                    palette.accent,
                    RoundedCornerShape::uniform(22.0),
                );
            }
            Column(
                card,
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(12.0))
                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                move || {
                    Box(floating(Modifier::empty()), BoxSpec::new(), || {
                        BrandMark(64.0);
                    });
                    Text(
                        "CranGram",
                        Modifier::empty(),
                        text_style(20.0, FontWeight::BOLD, palette.text_primary),
                    );
                    Text(
                        label,
                        Modifier::empty(),
                        text_style(13.5, FontWeight::MEDIUM, fg),
                    );
                    if !drag_hovering {
                        Row(
                            Modifier::empty().padding_each(0.0, 4.0, 0.0, 0.0),
                            RowSpec::new()
                                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                .vertical_alignment(VerticalAlignment::CenterVertically),
                            move || {
                                for hint in ["⌘K Search", "Drop or paste media"] {
                                    Box(
                                        Modifier::empty()
                                            .background(palette.surface)
                                            .rounded_corners(10.0)
                                            .padding_symmetric(10.0, 4.0),
                                        BoxSpec::new(),
                                        move || {
                                            Text(
                                                hint,
                                                Modifier::empty(),
                                                text_style(
                                                    11.5,
                                                    FontWeight::MEDIUM,
                                                    palette.text_muted,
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
}

/// The sizes of the name in the header, and of the picture beside it.
#[derive(Clone, Copy, PartialEq)]
struct HeaderSizes {
    title: f32,
    subtitle: f32,
    avatar: f32,
    button: f32,
}

impl HeaderSizes {
    fn roomy() -> Self {
        if is_clear() {
            Self {
                title: 22.0,
                subtitle: 16.0,
                avatar: 46.0,
                button: 48.0,
            }
        } else {
            Self {
                title: 15.0,
                subtitle: 12.0,
                avatar: 38.0,
                button: 42.0,
            }
        }
    }

    fn compact() -> Self {
        let (title, subtitle) = if is_clear() {
            (17.0, 13.0)
        } else {
            (15.0, 12.0)
        };
        Self {
            title,
            subtitle,
            avatar: 32.0,
            button: 42.0,
        }
    }
}

#[derive(Clone, PartialEq)]
struct ChatHeaderFlags {
    has_discussion: bool,
    secret_ttl: i32,
    show_back: bool,
    search_open: bool,
    topics_open: bool,
    in_forum: bool,
    has_pinned: bool,
    translations_disabled: bool,
    translation: Option<ChatTranslation>,
    width: f32,
}

#[composable]
fn ChatHeader(
    chat_id: ChatId,
    dialog: Option<DialogSummary>,
    flags: ChatHeaderFlags,
    topic_title: Option<String>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let has_discussion = flags.has_discussion;
    let secret_ttl = flags.secret_ttl;
    let show_back = flags.show_back;
    let search_open = flags.search_open;
    let is_secret = chat_id.is_secret();
    let name = dialog
        .as_ref()
        .map_or_else(|| "Conversation".to_string(), |d| d.title.clone());
    // A topic takes the title. The name of its forum goes under it.
    let forum = topic_title.is_some().then(|| name.clone());
    let in_topic = flags.in_forum && !flags.topics_open;
    let title = topic_title.unwrap_or_else(|| name.clone());
    let typing = dialog.as_ref().and_then(|d| d.activity_label.clone());
    let is_typing = typing.is_some();
    let subtitle = typing
        .clone()
        .or(forum)
        .or_else(|| dialog.as_ref().and_then(|d| d.secret_status.clone()))
        .or_else(|| {
            dialog
                .as_ref()
                .map(|d| d.status_subtitle.clone())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| {
            if is_secret {
                "End-to-end encrypted".to_string()
            } else if dialog.as_ref().is_some_and(|d| d.online) {
                "online".to_string()
            } else {
                "cloud chat".to_string()
            }
        });
    let subtitle_color = if typing.is_some() || dialog.as_ref().is_some_and(|d| d.online) {
        palette.accent_text
    } else if is_secret {
        palette.secret_text
    } else {
        palette.text_secondary
    };
    let verified = dialog.as_ref().is_some_and(|d| d.verified);
    let avatar_color = dialog.as_ref().map_or(5, |d| d.avatar_color);
    let avatar_bytes = dialog.as_ref().and_then(|d| d.avatar_bytes.clone());
    let online = dialog.as_ref().is_some_and(|d| d.online);
    let is_muted = dialog.as_ref().is_some_and(|d| d.muted);
    // A muted channel has a whole bar for it under its posts.
    let has_unmute = is_muted && dialog.as_ref().is_some_and(|d| d.can_post);
    let callee = dialog
        .as_ref()
        .filter(|dialog| dialog.supports_calls)
        .and_then(|dialog| match chat_id {
            ChatId::User(user_id) => Some(Callee {
                user_id,
                access_hash: dialog.access_hash,
                name: title.clone(),
            }),
            _ => None,
        });

    // Reserve the actual text and touch targets before placing optional actions.
    let measure = |label: &str, size, weight| {
        cranpose::text::measure_text(
            &cranpose::text::AnnotatedString::from(label),
            &text_style(size, weight, palette.text_primary),
        )
        .width
        .ceil()
    };
    let sizes = HeaderSizes::roomy();
    let hit = IconButtonSpec::round(palette.surface, palette.text_primary, sizes.button).hit_size;
    let buttons = if show_back { 3.0 } else { 2.0 };
    let mut title_width = measure(&title, sizes.title, FontWeight::BOLD);
    if verified {
        title_width += 16.0 + 5.0;
    }
    if is_secret {
        title_width += 12.0 + 5.0;
        if secret_ttl > 0 {
            title_width += measure(&format_ttl(secret_ttl), 10.5, FontWeight::SEMI_BOLD) + 30.0;
        }
    }
    let text_width = title_width.max(measure(&subtitle, sizes.subtitle, FontWeight::MEDIUM));
    let available = flags.width - 2.0 * 10.0 - buttons * (hit + 6.0);
    let compact = available < (flags.width * 0.5).max(2.0 * 9.0 + sizes.avatar + 8.0 + text_width);
    let sizes = if compact {
        HeaderSizes::compact()
    } else {
        sizes
    };
    let avatar = sizes.avatar;
    let (edge, gap, inset, spacing) = if compact {
        (6.0, 4.0, 6.0, 6.0)
    } else {
        (10.0, 6.0, 9.0, 8.0)
    };
    let mut free = flags.width
        - 2.0 * edge
        - buttons * (hit + gap)
        - 2.0 * inset
        - avatar
        - spacing
        - text_width;
    let mut reserve = |width| {
        if free < width {
            return false;
        }
        free -= width;
        true
    };
    let security_inline = is_secret && reserve(hit + gap);
    let discussion = match chat_id {
        ChatId::Channel(id) if has_discussion => Some(id),
        _ => None,
    };
    let discuss_inline = discussion.is_some()
        && reserve(measure("Discuss", 12.5, FontWeight::SEMI_BOLD) + 22.0 + gap);
    let voice_inline = callee.is_some() && reserve(hit + gap);
    let video_inline = voice_inline && reserve(hit + gap);
    let has_unmute = has_unmute && reserve(34.0 + spacing);

    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(edge, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(gap))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if show_back {
                VectorIconButtonWithModifier(
                    IconKind::Back,
                    IconButtonSpec::round(palette.surface, palette.text_primary, sizes.button),
                    Modifier::empty().test_tag("chat-back"),
                    move || {
                        if in_topic {
                            vm.get().on_show_topics(chat_id);
                        } else {
                            vm.get().on_back();
                        }
                    },
                );
            }
            let title_info = title.clone();
            let name_info = name.clone();
            let sub_info = subtitle.clone();
            let avatar_info = avatar_bytes.clone();
            let place = Modifier::empty().weight(1.0);
            // Between clear buttons the name stands on the background itself.
            let place = if is_clear() && !is_secret {
                place
            } else {
                let tint = if is_secret {
                    palette.secret_soft
                } else {
                    palette.sidebar_bg
                };
                crate::glass::panel(place, 28.0, tint)
            };
            Row(
                place
                    .test_tag("chat-header-info")
                    .clickable(move |_: Point| vm.get().on_open_chat_info(chat_id))
                    .padding_symmetric(inset, 6.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(spacing))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Avatar(
                        name_info.clone(),
                        AvatarSpec {
                            color_index: avatar_color,
                            size: avatar,
                            online,
                            is_secret,
                            ring_color: palette.sidebar_bg,
                            cache_key: Some(format!("avatar-chat-{}", chat_id.stable_key())),
                            image_bytes: avatar_info.clone(),
                        },
                        palette,
                    );
                    let title_col = title_info.clone();
                    let sub_col = sub_info.clone();
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                        move || {
                            let title_inner = title_col.clone();
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    if is_secret {
                                        VectorIcon(IconKind::Lock, palette.secret_text, 12.0);
                                    }
                                    TextWithOptions(
                                        title_inner.clone(),
                                        Modifier::empty().weight(1.0),
                                        text_style(
                                            sizes.title,
                                            FontWeight::BOLD,
                                            palette.text_primary,
                                        ),
                                        single_line_options(),
                                    );
                                    if verified {
                                        Box(
                                            Modifier::empty()
                                                .size_points(16.0, 16.0)
                                                .background(palette.accent)
                                                .rounded_corners(8.0),
                                            BoxSpec::new().content_alignment(Alignment::CENTER),
                                            move || {
                                                VectorIcon(
                                                    IconKind::Check,
                                                    palette.text_on_accent,
                                                    10.0,
                                                );
                                            },
                                        );
                                    }
                                    if is_secret && secret_ttl > 0 {
                                        Row(
                                            Modifier::empty()
                                                .background(palette.surface_elevated)
                                                .rounded_corners(8.0)
                                                .padding_symmetric(6.0, 2.0),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(3.0),
                                                )
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                VectorIcon(
                                                    IconKind::Flame,
                                                    palette.warning_amber,
                                                    10.0,
                                                );
                                                Text(
                                                    format_ttl(secret_ttl),
                                                    Modifier::empty(),
                                                    text_style(
                                                        10.5,
                                                        FontWeight::SEMI_BOLD,
                                                        palette.warning_amber,
                                                    ),
                                                );
                                            },
                                        );
                                    }
                                },
                            );
                            let sub_line = sub_col.clone();
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    if is_typing {
                                        TypingDots(subtitle_color);
                                    }
                                    AnimatedContent(
                                        sub_line.clone(),
                                        |_, _| {
                                            (fade_in() + slide_in_vertically(0.7)).together_with(
                                                fade_out() + slide_out_vertically(-0.7),
                                            )
                                        },
                                        move |line| {
                                            TextWithOptions(
                                                line,
                                                Modifier::empty(),
                                                text_style(
                                                    sizes.subtitle,
                                                    FontWeight::MEDIUM,
                                                    subtitle_color,
                                                ),
                                                single_line_options(),
                                            );
                                        },
                                    );
                                },
                            );
                        },
                    );
                    if has_unmute {
                        UnmuteButton(chat_id, palette, vm);
                    }
                },
            );
            if let Some(channel_id) = discussion.filter(|_| discuss_inline) {
                Box(
                    crate::glass::panel(
                        Modifier::empty().height_in(36.0, f32::INFINITY),
                        18.0,
                        palette.surface,
                    )
                    .clickable(move |_: Point| vm.get().on_open_discussion(channel_id, None))
                    .padding_symmetric(11.0, 6.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        TextWithOptions(
                            "Discuss",
                            Modifier::empty(),
                            text_style(12.5, FontWeight::SEMI_BOLD, palette.accent_text),
                            single_line_options(),
                        );
                    },
                );
            }
            Box(
                Modifier::empty().test_tag("chat-search-btn"),
                BoxSpec::new(),
                move || {
                    VectorIconButton(
                        IconKind::Search,
                        IconButtonSpec::round(
                            if search_open {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            if search_open {
                                palette.accent_text
                            } else {
                                palette.text_primary
                            },
                            sizes.button,
                        ),
                        move || vm.get().on_toggle_search(chat_id),
                    );
                },
            );
            if let Some(callee) = callee.as_ref().filter(|_| voice_inline).cloned() {
                CallButton(callee, CallMedia::Audio, palette, vm);
            }
            if let Some(callee) = callee.as_ref().filter(|_| video_inline).cloned() {
                CallButton(callee, CallMedia::Video, palette, vm);
            }
            if security_inline {
                VectorIconButton(
                    IconKind::Shield,
                    IconButtonSpec::round(palette.secret_soft, palette.secret_text, 36.0),
                    move || vm.get().on_open_secret_sheet(),
                );
            }
            ChatMenuButton(
                ChatMenu {
                    chat: chat_id,
                    is_muted,
                    translations_disabled: flags.translations_disabled,
                    translation: flags.translation.clone(),
                    history: !flags.topics_open,
                    topics: flags.in_forum,
                    pinned: flags.has_pinned,
                    discussion: discussion.filter(|_| !discuss_inline),
                    security: is_secret && !security_inline,
                    audio: callee.as_ref().filter(|_| !voice_inline).cloned(),
                    video: callee.as_ref().filter(|_| !video_inline).cloned(),
                },
                sizes.button,
                palette,
                vm,
            );
        },
    );
}

#[composable]
fn CallButton(
    callee: Callee,
    media: CallMedia,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let icon = match media {
        CallMedia::Audio => IconKind::Phone,
        CallMedia::Video => IconKind::Video,
    };
    VectorIconButton(
        icon,
        IconButtonSpec::round(palette.surface, palette.accent_text, 36.0),
        move || {
            vm.get().on_start_call(
                callee.user_id,
                callee.access_hash,
                callee.name.clone(),
                media,
            );
        },
    );
}

#[derive(Clone, PartialEq)]
pub(crate) struct MessageRowData {
    pub(crate) interrupted_edit: Option<crangram_client::InterruptedEdit>,
    pub(crate) chat_id: ChatId,
    pub(crate) msg: ChatMessage,
    pub(crate) is_group: bool,
    pub(crate) show_sender_avatar: bool,
    pub(crate) inbox_reply: bool,
    pub(crate) grouped_with_prev: bool,
    pub(crate) grouped_with_next: bool,
    pub(crate) highlighted: bool,
    pub(crate) checked: bool,
    pub(crate) bubble_max_w: f32,
    pub(crate) media_vm: Handle<MediaPlayerViewModel>,
    pub(crate) voice_speed: f32,
    pub(crate) selected_msg: MutableState<Option<MessageSelection>>,
    pub(crate) selected_ids: MutableState<SelectedIds>,
    pub(crate) on_reply: Option<Callback>,
    pub(crate) on_quick_react: Option<Callback>,
}

#[composable]
pub(crate) fn MessageItemRow(
    data: MessageRowData,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    lightbox_photo: MutableState<Option<LightboxPhoto>>,
    on_jump_to_reply: IdCallback,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if data.msg.is_service {
        CenteredPillDivider(data.msg.text, palette);
        return;
    }
    let unconfirmed = data.msg.outgoing && data.msg.delivery.can_recover();
    let selecting = !data.selected_ids.get().ids.is_empty();
    let Some(on_reply) = data.on_reply.clone().filter(|_| !unconfirmed && !selecting) else {
        MessageItemRowContent(
            data,
            revealed_spoilers,
            lightbox_photo,
            on_jump_to_reply,
            palette,
            vm,
        );
        return;
    };
    let haptics = local_haptics().current();
    let spec = SwipeToDismissSpec::new()
        .with_direction(SwipeDismissDirection::EndToStart)
        .with_threshold_fraction(0.18)
        .with_max_offset_fraction(0.24)
        .with_confirm_dismiss(move |side| {
            if side == SwipeDismissSide::End {
                haptics.perform(HapticFeedback::ImpactLight);
                on_reply.call();
            }
            false
        })
        .with_background(move |_side| {
            Box(
                Modifier::empty()
                    .fill_max_size()
                    .padding_each(0.0, 0.0, 12.0, 0.0),
                BoxSpec::new().content_alignment(Alignment::CENTER_END),
                move || {
                    Box(
                        Modifier::empty()
                            .size_points(34.0, 34.0)
                            .background(palette.accent_soft)
                            .rounded_corners(17.0),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            VectorIcon(IconKind::Reply, palette.accent_text, 16.0);
                        },
                    );
                },
            );
        });
    SwipeToDismiss(
        Modifier::empty().fill_max_width(),
        spec,
        || {},
        move || {
            MessageItemRowContent(
                data.clone(),
                revealed_spoilers,
                lightbox_photo,
                on_jump_to_reply.clone(),
                palette,
                vm,
            );
        },
    );
}

/// Who sent a message.
#[derive(Clone, PartialEq)]
struct Sender {
    message_id: i64,
    id: Option<ChatId>,
    name: String,
}

/// The picture of a sender, or its empty place beside the other messages of that sender.
#[composable]
fn SenderAvatar(
    sender: Sender,
    is_shown: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let look = BubbleLook::current();
    let size = look.avatar;
    Box(
        Modifier::empty()
            .padding_each(0.0, 0.0, 8.0, if look.is_drop { 0.0 } else { 2.0 })
            .size_points(size, size),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if !is_shown {
                return;
            }
            let colour = sender.id.map_or_else(
                || sender.message_id.unsigned_abs(),
                |id| id.stable_key().unsigned_abs(),
            ) % 8;
            let mut place = Modifier::empty().rounded_corners(size * 0.5);
            if let Some(id) = sender.id {
                place = place.clickable(move |_: Point| vm.get().on_open_chat_info(id));
            }
            let name = sender.name.clone();
            Box(
                place,
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    ListAvatar(
                        name.clone(),
                        AvatarSpec {
                            color_index: colour as u8,
                            size,
                            online: false,
                            is_secret: false,
                            ring_color: palette.sidebar_bg,
                            cache_key: None,
                            image_bytes: None,
                        },
                        palette,
                    );
                },
            );
        },
    );
}

#[composable]
fn MessageItemRowContent(
    data: MessageRowData,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    lightbox_photo: MutableState<Option<LightboxPhoto>>,
    on_jump_to_reply: IdCallback,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let selected_msg = data.selected_msg;
    let selected_ids = data.selected_ids;
    let quick_react = data.on_quick_react.clone();
    let haptics = local_haptics().current();

    let outgoing = data.msg.outgoing;
    let unconfirmed = outgoing && data.msg.delivery.can_recover();
    let msg_id = data.msg.id;
    let bubble_bg = if outgoing {
        palette.bubble_out
    } else {
        palette.bubble_in
    };
    let meta_color = if outgoing {
        palette.bubble_out_meta
    } else {
        palette.text_muted
    };
    let layout = crate::glass::BubbleLayout {
        outgoing,
        grouped_with_prev: data.grouped_with_prev,
        seed: crate::drop_seed::DropSeed::of(msg_id),
    };
    let delivery_icon = match data.msg.delivery {
        DeliveryState::Pending => IconKind::Clock,
        DeliveryState::Sent => IconKind::Check,
        DeliveryState::Read => IconKind::DoubleCheck,
        DeliveryState::Failed | DeliveryState::UploadPaused | DeliveryState::Unconfirmed => {
            IconKind::Alert
        }
    };
    let look = BubbleLook::current();
    let delivery_color = match data.msg.delivery {
        DeliveryState::Failed | DeliveryState::UploadPaused | DeliveryState::Unconfirmed => {
            palette.danger_red
        }
        DeliveryState::Read if look.is_drop => palette.accent_text,
        _ => meta_color,
    };
    let bubble_max_w = data.bubble_max_w;
    let chat_id = data.chat_id;
    let is_group = data.is_group;
    let inbox_reply = data.inbox_reply;
    let grouped_with_prev = data.grouped_with_prev;
    let highlighted = data.highlighted;
    let checked = data.checked;
    let media_vm = data.media_vm;
    let voice_speed = data.voice_speed;

    let show_sender_avatar = !outgoing
        && data.show_sender_avatar
        && data.msg.comments.is_none()
        && data.msg.views.is_none()
        && !data.msg.sender_name.is_empty();
    let is_channel_feed = is_group && !data.show_sender_avatar;
    let show_channel_forward = !outgoing
        && !data.msg.protected
        && (is_channel_feed || data.msg.comments.is_some() || data.msg.views.is_some())
        && data.msg.forward_id(chat_id).is_some();
    let channel_fwd_id = data.msg.forward_id(chat_id);
    let ring = ring_colour(highlighted.then_some(palette.accent), palette.accent);
    let first_reactions = rememberFirstReactions(&data.msg.reactions);
    let effective_max_w = if show_sender_avatar || show_channel_forward {
        look.widest_beside_avatar(bubble_max_w)
    } else {
        bubble_max_w
    };

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(layout.arrangement())
            .vertical_alignment(if look.is_drop && show_sender_avatar {
                VerticalAlignment::Top
            } else {
                VerticalAlignment::Bottom
            }),
        move || {
            let msg_outer = data.msg.clone();
            let edit_outer = data.interrupted_edit.clone();

            let jump = on_jump_to_reply.clone();

            if show_sender_avatar {
                // The picture stands by the name in clear glass, else by the last message.
                let is_shown = if look.is_drop {
                    !data.grouped_with_prev
                } else {
                    !data.grouped_with_next
                };
                SenderAvatar(
                    Sender {
                        message_id: msg_id,
                        id: msg_outer.sender_id,
                        name: msg_outer.sender_name.clone(),
                    },
                    is_shown,
                    palette,
                    vm,
                );
            }

            let first_column = Rc::clone(&first_reactions);
            let quick_react_col = quick_react.clone();
            let haptics_col = Arc::clone(&haptics);
            Column(
                Modifier::empty().width_in(64.0, effective_max_w),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(3.0))
                    .horizontal_alignment(layout.alignment()),
                move || {
                    let msg_body = msg_outer.clone();
                    let edit_body = edit_outer.clone();
                    let first_body = Rc::clone(&first_column);
                    let jump_reply = jump.clone();

                    let bubble_mod = layout.surface(bubble_bg, ring);
                    let bubble_focus = local_focus_manager().current();
                    let on_single_click = move |_: Point| {
                        if unconfirmed {
                            return;
                        }
                        let _ = bubble_focus.clear_focus();
                        if !selected_ids.get_non_reactive().ids.is_empty() {
                            toggle_selected_id(selected_ids, chat_id, msg_id);
                        } else {
                            selected_msg.set(Some(MessageSelection::Actions(chat_id, msg_id)));
                        }
                    };
                    let selecting = !selected_ids.get().ids.is_empty();
                    let bubble_mod = if !unconfirmed
                        && !selecting
                        && let Some(on_react) = quick_react_col.clone()
                    {
                        let haptics_tap = Arc::clone(&haptics_col);
                        bubble_mod.combined_clickable(on_single_click, move |_: Point| {
                            haptics_tap.perform(HapticFeedback::ImpactLight);
                            on_react.call();
                        })
                    } else {
                        bubble_mod.clickable(on_single_click)
                    };
                    let reactions = look.is_drop.then(|| msg_outer.reactions.clone());
                    let first_strip = Rc::clone(&first_column);
                    BubbleColumn(
                        bubble_mod.padding_symmetric(look.side, look.over),
                        ColumnSpec::new()
                            .vertical_arrangement(LinearArrangement::SpacedBy(look.line_gap)),
                        move || {
                            let meta = VoiceMeta {
                                time_label: msg_body.time_label.clone(),
                                edited: msg_body.edited,
                                ttl_remaining_secs: msg_body.ttl_remaining_secs,
                                views: msg_body.views,
                                post_author: msg_body.post_author.clone(),
                                outgoing,
                                delivery_icon,
                                delivery_color,
                                meta_color,
                            };
                            let c08_state = vm
                                .get()
                                .effects_dice_emoji()
                                .collectAsStateWithLifecycle()
                                .get();
                            let effect = c08_state
                                .active_chat_message_effects
                                .iter()
                                .find(|(id, _)| *id == msg_id)
                                .map(|&(_, effect_id)| {
                                    let emoticon = c08_state
                                        .available_effects
                                        .iter()
                                        .find(|item| item.id == effect_id)
                                        .map_or_else(
                                            || "✨".to_owned(),
                                            |item| item.emoticon.clone(),
                                        );
                                    crate::effects_dice_emoji_ui::MessageEffectBadgeData {
                                        chat: chat_id,
                                        message_id: msg_id,
                                        effect_id,
                                        emoticon,
                                    }
                                });
                            let inline_voice_meta = effect.is_none()
                                && msg_body.text.is_empty()
                                && matches!(
                                    msg_body.attachment,
                                    Some(MessageAttachment::VoiceNote { .. })
                                );
                            if checked {
                                Row(
                                    Modifier::empty(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        VectorIcon(IconKind::Check, palette.accent_text, 12.0);
                                        Text(
                                            "Selected",
                                            Modifier::empty(),
                                            text_style(
                                                11.0,
                                                FontWeight::SEMI_BOLD,
                                                palette.accent_text,
                                            ),
                                        );
                                    },
                                );
                            }
                            if !outgoing
                                && is_group
                                && !grouped_with_prev
                                && !msg_body.sender_name.is_empty()
                            {
                                let mut sender_mod = Modifier::empty();
                                if let Some(target_sender) = msg_body.sender_id {
                                    sender_mod = sender_mod
                                        .test_tag(format!("msg-sender-{msg_id}"))
                                        .clickable(move |_: Point| {
                                            vm.get().on_open_chat_info(target_sender);
                                        });
                                }
                                Text(
                                    msg_body.sender_name.clone(),
                                    sender_mod,
                                    text_style(look.name, FontWeight::BOLD, palette.accent_text),
                                );
                            }
                            if let Some(fwd) = &msg_body.forwarded_from {
                                let mut fwd_mod = Modifier::empty();
                                if let Some(target_fwd) = msg_body.forwarded_from_chat {
                                    fwd_mod = fwd_mod
                                        .test_tag(format!("msg-forwarded-{msg_id}"))
                                        .clickable(move |_: Point| {
                                            vm.get().on_open_chat_info(target_fwd);
                                        });
                                }
                                Text(
                                    format!("Forwarded from {fwd}"),
                                    fwd_mod,
                                    text_style(
                                        11.5,
                                        FontWeight::MEDIUM,
                                        if outgoing {
                                            palette.bubble_out_forwarded
                                        } else {
                                            palette.accent_text
                                        },
                                    ),
                                );
                            }
                            if let Some(reply) = &msg_body.reply_preview {
                                let reply_id = msg_body.reply_to_id;
                                let j = jump_reply.clone();
                                let reply_bg = if outgoing {
                                    palette.bubble_out_reply_bg
                                } else {
                                    palette.code_bg
                                };
                                let reply_bar = if outgoing {
                                    palette.bubble_out_reply_bar
                                } else {
                                    palette.accent_text
                                };
                                let reply_fg = if outgoing {
                                    palette.bubble_out_meta
                                } else {
                                    palette.text_secondary
                                };
                                let mut reply_mod =
                                    Modifier::empty().background(reply_bg).rounded_corners(8.0);
                                if let Some(source) = &reply.source {
                                    if source.message_id.is_some() {
                                        reply_mod = reply_mod
                                            .test_tag(format!("quoted-source-{msg_id}"))
                                            .content_description(format!(
                                                "Open original from {}",
                                                source.author
                                            ))
                                            .clickable(move |_: Point| {
                                                vm.get().on_open_quote(chat_id, msg_id);
                                            });
                                    }
                                } else if let Some(target_id) = reply_id {
                                    reply_mod =
                                        reply_mod.clickable(move |_: Point| j.call(target_id));
                                }
                                let reply = reply.clone();
                                Row(
                                    reply_mod.padding_symmetric(8.0, 5.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        Box(
                                            Modifier::empty()
                                                .size_points(2.5, 22.0)
                                                .background(reply_bar)
                                                .rounded_corners(1.5),
                                            BoxSpec::new(),
                                            || {},
                                        );
                                        let excerpt = reply.clone();
                                        Column(
                                            Modifier::empty().weight(1.0),
                                            ColumnSpec::new(),
                                            move || {
                                                if let Some(source) = &excerpt.source {
                                                    TextWithOptions(
                                                        source.author.clone(),
                                                        Modifier::empty(),
                                                        text_style(
                                                            12.5,
                                                            FontWeight::SEMI_BOLD,
                                                            reply_bar,
                                                        ),
                                                        single_line_options(),
                                                    );
                                                }
                                                let reply_text = if let Some(todo_id) =
                                                    excerpt.todo_item_id
                                                {
                                                    let live_msgs = vm
                                                        .get()
                                                        .ui_state()
                                                        .collectAsStateWithLifecycle()
                                                        .read(|st| {
                                                            Arc::clone(&st.messages.active_messages)
                                                        });
                                                    crate::checklist_item_actions::resolve_checklist_reply_label(
                                                        &live_msgs,
                                                        reply_id,
                                                        todo_id,
                                                        &excerpt.text,
                                                    )
                                                } else {
                                                    excerpt.text.to_string()
                                                };
                                                let reply_text_mod =
                                                    if let Some(todo_id) = excerpt.todo_item_id {
                                                        Modifier::empty().test_tag(format!(
                                                            "reply-todo-link-{msg_id}-{todo_id}"
                                                        ))
                                                    } else {
                                                        Modifier::empty()
                                                    };
                                                TextWithOptions(
                                                    reply_text,
                                                    reply_text_mod,
                                                    text_style(12.5, FontWeight::NORMAL, reply_fg),
                                                    single_line_options(),
                                                );
                                            },
                                        );
                                    },
                                );
                            }
                            let inner_reactions = if look.is_drop {
                                &[]
                            } else {
                                msg_body.reactions.as_slice()
                            };
                            let text_first = matches!(&msg_body.attachment,Some(MessageAttachment::WebPage{layout,..}) if !layout.above);
                            if text_first && !msg_body.text.is_empty() {
                                RichMessageBody(
                                    chat_id,
                                    &msg_body,
                                    revealed_spoilers,
                                    palette,
                                    vm,
                                    media_vm,
                                    None,
                                );
                            }
                            let local_document = msg_body.local_document();
                            if let Some(attachment) = msg_body.attachment.clone() {
                                AttachmentView(
                                    AttachmentContext {
                                        local_document,
                                        can_save: msg_body.can_save_attachment(),
                                        forwarded: msg_body.forwarded_from.is_some()
                                            || msg_body.forwarded_from_chat.is_some(),
                                        chat: chat_id,
                                        message_id: msg_id,
                                        sent_date: i64::from(msg_body.date),
                                        outgoing,
                                        max_width: effective_max_w,
                                        lightbox: lightbox_photo,
                                        media_vm,
                                        voice_speed,
                                        voice_meta: inline_voice_meta.then(|| meta.clone()),
                                    },
                                    attachment,
                                    palette,
                                    vm,
                                );
                            }
                            let time_ends_text = look.is_drop
                                && !text_first
                                && !msg_body.text.is_empty()
                                && msg_body.comments.is_none()
                                && effect.is_none();
                            if !text_first && !msg_body.text.is_empty() {
                                RichMessageBody(
                                    chat_id,
                                    &msg_body,
                                    revealed_spoilers,
                                    palette,
                                    vm,
                                    media_vm,
                                    time_ends_text.then(|| meta.clone()),
                                );
                            }
                            if !chat_id.is_secret()
                                && msg_body.attachment.is_none()
                                && crangram_client::is_interactive_emoji(&msg_body.text)
                            {
                                let glyph = msg_body.text.trim().to_owned();
                                let active_play = vm
                                    .get()
                                    .ui_state()
                                    .collectAsStateWithLifecycle()
                                    .read(|st| st.messages.interactive_emoji.clone())
                                    .filter(|p| p.chat == chat_id && p.message_id == msg_id);
                                let reduced_motion =
                                    cranpose::prelude::local_accessibility_options()
                                        .current()
                                        .reduce_motion;
                                let play_for_row = active_play;
                                Row(
                                    Modifier::empty().fill_max_width().padding_vertical(2.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        let g = glyph.clone();
                                        PillButton(
                                            format!("{g} Play Effect"),
                                            palette.surface_elevated,
                                            palette.accent_text,
                                            Modifier::empty()
                                                .test_tag(format!("interactive-emoji-{msg_id}")),
                                            move || {
                                                vm.get().on_trigger_interactive_emoji(
                                                    chat_id,
                                                    msg_id,
                                                    g.clone(),
                                                );
                                            },
                                        );
                                        if let Some(play) = play_for_row.clone() {
                                            let motion_tag = if reduced_motion {
                                                "Reduced motion"
                                            } else {
                                                "Full motion"
                                            };
                                            let sync_tag = if play.seen_by_peer {
                                                " · Watched together"
                                            } else if play.from_peer {
                                                " · Synced from peer"
                                            } else {
                                                ""
                                            };
                                            Text(
                                                format!(
                                                    "Playing ×{} ({motion_tag}{sync_tag})",
                                                    play.tap_count
                                                ),
                                                Modifier::empty().test_tag(format!(
                                                    "interactive-emoji-effect-{msg_id}"
                                                )),
                                                text_style(
                                                    11.5,
                                                    FontWeight::SEMI_BOLD,
                                                    palette.accent_text,
                                                ),
                                            );
                                        }
                                    },
                                );
                            }
                            if let Some(guest_attr) = vm
                                .get()
                                .bot_management()
                                .collectAsStateWithLifecycle()
                                .get()
                                .guest_reply_for(chat_id, msg_id)
                                .cloned()
                            {
                                Text(
                                    format!("Guest bot reply · {}", guest_attr.label),
                                    Modifier::empty()
                                        .padding_each(0.0, 2.0, 0.0, 2.0)
                                        .test_tag(format!("guest-bot-reply-badge-{msg_id}")),
                                    text_style(11.0, FontWeight::SEMI_BOLD, palette.accent_text),
                                );
                            }
                            if let Some(fc) = msg_body.fact_check.clone() {
                                crate::fact_check_card::FactCheckCard(
                                    chat_id, msg_id, fc, palette, vm,
                                );
                            }
                            let eligibility = if crangram_client::attachment_supports_transcription(
                                msg_body.attachment.as_ref(),
                            ) {
                                crate::transcribe_translate_ui::TranscriptionEligibility::Eligible
                            } else {
                                crate::transcribe_translate_ui::TranscriptionEligibility::Ineligible
                            };
                            crate::transcribe_translate_ui::MessageTranscribeTranslateSlot(
                                chat_id,
                                msg_id,
                                eligibility,
                                palette,
                                vm,
                            );
                            let rich_docs = vm
                                .get()
                                .rich_documents()
                                .collectAsStateWithLifecycle()
                                .get();
                            if let Some(summary) = rich_docs
                                .active_chat_summaries
                                .iter()
                                .find(|s| s.message_id == msg_id)
                            {
                                crate::rich_documents_ui::RichDocumentBubbleChip(
                                    chat_id,
                                    summary.clone(),
                                    palette,
                                    vm,
                                );
                            }
                            let bot_keyboards = vm
                                .get()
                                .bot_inline_keyboards()
                                .collectAsStateWithLifecycle()
                                .get();
                            if let Some((_, kb)) =
                                bot_keyboards.iter().find(|(id, _)| *id == msg_id)
                            {
                                let bot_state =
                                    vm.get().bot_chat().collectAsStateWithLifecycle().get();
                                let in_flight =
                                    bot_state.callback_in_flight == Some((chat_id, msg_id));
                                crate::bot_interactions_ui::MessageInlineKeyboardView(
                                    chat_id,
                                    msg_id,
                                    kb.clone(),
                                    in_flight,
                                    palette,
                                    vm,
                                );
                            }
                            if let Some(burst) = c08_state
                                .active_reaction_bursts
                                .iter()
                                .find(|b| b.chat == chat_id && b.message_id == msg_id)
                            {
                                crate::effects_dice_emoji_ui::ReactionBurstBadge(
                                    msg_id,
                                    burst.emoji.clone(),
                                    palette,
                                );
                            }
                            if msg_body.text.trim().is_empty() && msg_body.attachment.is_none() {
                                Text(
                                    "Message unavailable",
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            }
                            if let Some(edit) = &edit_body {
                                key((chat_id, msg_id), || {
                                    interrupted_edit::EditRecovery(edit.clone(), palette, vm);
                                });
                            }
                            if unconfirmed {
                                key((chat_id, msg_id), || {
                                    unconfirmed_message::UnconfirmedMessage(
                                        chat_id,
                                        msg_id,
                                        msg_body.delivery,
                                        local_document,
                                        palette,
                                        vm,
                                    );
                                });
                            }
                            if inbox_reply {
                                PillButton(
                                    "View in chat".into(),
                                    palette.accent_soft,
                                    palette.accent_text,
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag(format!("view-in-chat-{msg_id}")),
                                    move || vm.get().on_view_in_chat(chat_id, msg_id),
                                );
                            }
                            let wide_bubble = unconfirmed
                                || edit_body.is_some()
                                || msg_body.attachment.is_some()
                                || msg_body.text.chars().count() > 28
                                || msg_body.reply_preview.is_some();
                            if let (ChatId::Channel(channel_id), Some(info), Ok(post_id)) =
                                (chat_id, msg_body.comments, i32::try_from(msg_id))
                            {
                                if !inner_reactions.is_empty() {
                                    ReactionsStrip(
                                        chat_id,
                                        msg_id,
                                        inner_reactions.to_vec(),
                                        Rc::clone(&first_body),
                                        palette,
                                        vm,
                                    );
                                }
                                crate::comment_footer::CommentFooter(
                                    channel_id,
                                    post_id,
                                    info.count,
                                    palette,
                                    vm,
                                    (!inline_voice_meta).then_some(meta),
                                    Modifier::empty(),
                                );
                            } else if !inner_reactions.is_empty()
                                && inner_reactions.len() <= 3
                                && effect.is_none()
                                && !inline_voice_meta
                                && wide_bubble
                            {
                                let rx = inner_reactions.to_vec();
                                let first_row = Rc::clone(&first_body);
                                let meta_row = meta;
                                Row(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .padding_each(0.0, 2.0, 0.0, 0.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        ReactionsStrip(
                                            chat_id,
                                            msg_id,
                                            rx.clone(),
                                            Rc::clone(&first_row),
                                            palette,
                                            vm,
                                        );
                                        MessageMetaRow(meta_row.clone(), palette);
                                    },
                                );
                            } else {
                                if !inline_voice_meta && !time_ends_text {
                                    if let Some(badge) = effect {
                                        crate::effects_dice_emoji_ui::MessageEffectBadge(
                                            badge,
                                            meta,
                                            wide_bubble,
                                            palette,
                                            vm,
                                        );
                                    } else if wide_bubble {
                                        TimeAtEnd(meta, palette);
                                    } else {
                                        MessageMetaRow(meta, palette);
                                    }
                                }
                                if !inner_reactions.is_empty() {
                                    ReactionsStrip(
                                        chat_id,
                                        msg_id,
                                        inner_reactions.to_vec(),
                                        Rc::clone(&first_body),
                                        palette,
                                        vm,
                                    );
                                }
                            }
                        },
                    );
                    if let Some(reactions) = reactions {
                        ReactionsStrip(chat_id, msg_id, reactions, first_strip, palette, vm);
                    }
                },
            );

            if show_channel_forward && let Some(fwd_id) = channel_fwd_id {
                Box(
                    Modifier::empty().padding_each(6.0, 0.0, 0.0, 4.0),
                    BoxSpec::new(),
                    move || {
                        VectorIconButton(
                            IconKind::Forward,
                            IconButtonSpec::compact(palette.surface, palette.text_primary, 32.0),
                            move || {
                                selected_msg
                                    .set(Some(MessageSelection::Forward(chat_id, vec![fwd_id])));
                            },
                        );
                    },
                );
            }
        },
    );
}

#[derive(Clone, PartialEq)]
pub(crate) struct MessageActionsContext {
    pub(crate) chat_id: ChatId,
    pub(crate) deletion: crangram_client::MessageDeletionRights,
    pub(crate) msg: ChatMessage,
    pub(crate) is_secret: bool,
    pub(crate) can_post: bool,
    pub(crate) can_pin: bool,
    pub(crate) selected_msg: MutableState<Option<MessageSelection>>,
    pub(crate) selected_ids: MutableState<SelectedIds>,
    pub(crate) read_by: Option<MessageReadByState>,
}

#[composable]
pub(crate) fn MessageActionsDialog(
    ctx: MessageActionsContext,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let chat_id = ctx.chat_id;
    let msg = ctx.msg;
    let is_secret = ctx.is_secret;
    let can_post = ctx.can_post;
    let can_pin = ctx.can_pin;
    let deletion = ctx.deletion;
    let selected_msg = ctx.selected_msg;
    let selected_ids = ctx.selected_ids;
    let read_by = ctx
        .read_by
        .filter(|rb| rb.chat == chat_id && rb.message_id == msg.id);
    let can_check_read_by = outgoing_group_read_by_supported(chat_id, &msg);
    let msg_id = msg.id;
    let forward_id = msg.forward_id(chat_id);
    let preview_reply = msg.reply_label();
    let outgoing = msg.outgoing;
    let msg_is_pinned = msg.pinned;

    let scroll = remember(|| cranpose::prelude::ScrollState::new(0.0)).with(|s| *s);
    let reactions = remember(|| cranpose::prelude::ScrollState::new(0.0)).with(|s| *s);
    let show_all_reactions = rememberMutableStateOf(|| false);
    let reactions_slice = vm.get().reactions().collectAsStateWithLifecycle().get();
    let allowed_reactions = if is_secret {
        crangram_client::AllowedReactions::None
    } else {
        reactions_slice.active_chat_reactions.clone()
    };
    let star_post = matches!(chat_id, ChatId::Channel(_)) && msg_id > 0 && !msg.is_service;
    LaunchedEffect((chat_id, msg_id), async move |_| {
        if star_post {
            vm.get()
                .star_approval
                .act(crangram_client::StarAction::Check(chat_id));
        }
    });
    let can_send_stars = star_post && reactions_slice.stars.available == Some(chat_id);
    let reaction_catalog = reactions_slice.catalog.clone();
    let quick_options = reaction_catalog.quick_bar_for(&allowed_reactions, 6);
    let participants_view = reactions_slice
        .message_reactions
        .filter(|v| v.chat == chat_id && v.message_id == msg.id);
    let can_view_reactions =
        !is_secret && msg.reactions.iter().any(|item| !item.is_paid()) && msg_id > 0;
    let safe = window_insets().safe_area;
    let can_copy = !msg.protected;
    let preview = Rc::new(msg);
    let shown = animate_float_as_state_with_initial(0.0, 1.0, colour_shift(), "message actions");
    DialogWithFadingScrim(
        DialogSpec::default().with_window_insets(false),
        Color::from_rgba_u8(0, 10, 28, 110),
        move || shown.get(),
        move |_| {
            vm.get().on_clear_message_read_by();
            vm.get().on_clear_message_reactions();
            selected_msg.set(None);
        },
        move || {
            let preview_reply = preview_reply.clone();
            let read_by = read_by.clone();
            let preview = Rc::clone(&preview);
            let allowed_reactions = allowed_reactions.clone();
            let reaction_catalog = reaction_catalog.clone();
            let quick_options = quick_options.clone();
            let participants_view = participants_view.clone();
            Box(
                crate::list_actions::action_backdrop(),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Box(
                        Modifier::empty().fill_max_size().quiet_tap(move |_| {
                            vm.get().on_clear_message_read_by();
                            vm.get().on_clear_message_reactions();
                            selected_msg.set(None);
                        }),
                        BoxSpec::new(),
                        || {},
                    );
                    let preview = Rc::clone(&preview);
                    let pr = preview_reply.clone();
                    let rb_panel = read_by.clone();
                    let allowed_col = allowed_reactions.clone();
                    let catalog_col = reaction_catalog.clone();
                    let quick_col = quick_options.clone();
                    let participants_col = participants_view.clone();
                    Column(
                        Modifier::empty()
                            .padding_each(
                                safe.left + 14.0,
                                safe.top + 8.0,
                                safe.right + 14.0,
                                safe.bottom + 8.0,
                            )
                            .width_in(0.0, 360.0)
                            .fill_max_width()
                            .vertical_scroll(scroll, false),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(9.0)),
                        move || {
                            if !quick_col.is_empty() {
                                let quick_row = quick_col.clone();
                                Row(
                                    glass_modal_modifier(
                                        entering(Modifier::empty(), Entrance::Piece(0)),
                                        24.0,
                                        palette,
                                    )
                                    .horizontal_scroll(reactions, false)
                                    .padding_symmetric(6.0, 4.0)
                                    .test_tag("reaction-quick-bar"),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        for (order, opt) in quick_row.iter().enumerate() {
                                            let kind = opt.reaction.clone();
                                            let label = opt.label.clone();
                                            QuickReaction(label, order as u8, palette, move || {
                                                vm.get().on_toggle_reaction(
                                                    chat_id,
                                                    msg_id,
                                                    kind.clone(),
                                                );
                                                selected_msg.set(None);
                                            });
                                        }
                                        GlassVerticalDivider(palette, 22.0);
                                        Box(
                                            Modifier::empty()
                                                .size_points(30.0, 36.0)
                                                .test_tag("reaction-expand-btn")
                                                .clickable(move |_: Point| {
                                                    let next =
                                                        !show_all_reactions.get_non_reactive();
                                                    show_all_reactions.set(next);
                                                    if next {
                                                        vm.get().on_load_reaction_catalog();
                                                    }
                                                }),
                                            BoxSpec::new().content_alignment(Alignment::CENTER),
                                            move || {
                                                VectorIcon(
                                                    IconKind::ChevronDown,
                                                    palette.text_secondary,
                                                    16.0,
                                                );
                                            },
                                        );
                                    },
                                );
                            }
                            if can_send_stars {
                                PillButton(
                                    "Star reaction".into(),
                                    palette.accent_soft,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("star-reaction-open"),
                                    move || {
                                        selected_msg.set(None);
                                        vm.get().star_approval.act(
                                            crangram_client::StarAction::Open(chat_id, msg_id),
                                        );
                                    },
                                );
                            }
                            let is_open = show_all_reactions.get() && !allowed_col.is_disabled();
                            let (allowed, catalog) = (allowed_col.clone(), catalog_col.clone());
                            // The menu makes way for the picker instead of jumping.
                            Unfolding(is_open, move || {
                                crate::reaction_picker::ExpandedReactionPicker(
                                    chat_id,
                                    msg_id,
                                    allowed.clone(),
                                    catalog.clone(),
                                    palette,
                                    vm,
                                    move || {
                                        show_all_reactions.set(false);
                                        selected_msg.set(None);
                                    },
                                );
                            });
                            ActionPreview(Rc::clone(&preview), palette);
                            let pr_inner = pr.clone();
                            let source = Rc::clone(&preview);
                            let removal = crate::message_removal::Removal::prepare(
                                chat_id,
                                vm,
                                deletion,
                                std::iter::once(preview.as_ref()),
                            );
                            let show_pin = !is_secret
                                && can_pin
                                && msg_id > 0
                                && msg_id <= i64::from(i32::MAX);
                            let show_copy = can_copy && !source.text.is_empty();
                            let can_replace_media = can_post && source.can_replace_media(chat_id);
                            let show_edit = can_post
                                && outgoing
                                && !is_secret
                                && (!source.text.is_empty() || can_replace_media);
                            let tt_state = vm
                                .get()
                                .transcribe_translate()
                                .collectAsStateWithLifecycle()
                                .get();
                            let is_translated =
                                tt_state.translations.contains_key(&(chat_id, msg_id));
                            let show_translate = !is_secret
                                && !tt_state.active_chat_translations_disabled
                                && (is_translated
                                    || tt_state
                                        .preferences
                                        .should_suggest_translation(&source.text));
                            let show_transcribe = !is_secret
                                && crangram_client::attachment_supports_transcription(
                                    source.attachment.as_ref(),
                                );
                            Column(
                                glass_modal_modifier(
                                    entering(Modifier::empty(), Entrance::Piece(2))
                                        .width_in(0.0, 235.0)
                                        .fill_max_width(),
                                    20.0,
                                    palette,
                                )
                                .padding_symmetric(6.0, 4.0),
                                ColumnSpec::new(),
                                move || {
                                    let mut shown = false;
                                    if can_post {
                                        shown = true;
                                        let pr_click = pr_inner.clone();
                                        ActionChip(
                                            IconKind::Reply,
                                            "Reply",
                                            palette.text_primary,
                                            move || {
                                                vm.get().on_set_composer_mode(
                                                    ComposerMode::Reply {
                                                        message_id: msg_id,
                                                        preview: pr_click.clone().into(),
                                                    },
                                                );
                                                selected_msg.set(None);
                                            },
                                        );
                                    }
                                    if let Some(id) = forward_id {
                                        if shown {
                                            GlassHairline(palette, 10.0, 10.0);
                                        }
                                        shown = true;
                                        ActionChip(
                                            IconKind::Forward,
                                            "Forward",
                                            palette.text_primary,
                                            move || {
                                                selected_msg.set(Some(MessageSelection::Forward(
                                                    chat_id,
                                                    vec![id],
                                                )));
                                            },
                                        );
                                        if matches!(chat_id, ChatId::Channel(_)) {
                                            GlassHairline(palette, 10.0, 10.0);
                                            ActionChip(
                                                IconKind::Share,
                                                "Repost to Story",
                                                palette.accent_text,
                                                move || {
                                                    vm.get().on_repost_channel_post_to_story(
                                                        chat_id, id,
                                                    );
                                                    selected_msg.set(None);
                                                },
                                            );
                                            if !source.text.trim().is_empty() {
                                                let sum_title = source.sender_name.clone();
                                                let sum_text = source.text.clone();
                                                GlassHairline(palette, 10.0, 10.0);
                                                Box(
                                                    Modifier::empty()
                                                        .test_tag("msg-action-summarize"),
                                                    BoxSpec::new(),
                                                    move || {
                                                        let st = sum_title.clone();
                                                        let sx = sum_text.clone();
                                                        ActionChip(
                                                            IconKind::Document,
                                                            "Summarize",
                                                            palette.accent_text,
                                                            move || {
                                                                vm.get().on_open_post_summary(
                                                                    chat_id,
                                                                    id,
                                                                    st.clone(),
                                                                    sx.clone(),
                                                                );
                                                                selected_msg.set(None);
                                                            },
                                                        );
                                                    },
                                                );
                                            }
                                        }
                                    }
                                    if let Some(link_url) = extract_first_http_url(&source) {
                                        if shown {
                                            GlassHairline(palette, 10.0, 10.0);
                                        }
                                        shown = true;
                                        let chat_lbl = source.sender_name.clone();
                                        Box(
                                            Modifier::empty().test_tag("msg-action-choose-browser"),
                                            BoxSpec::new(),
                                            move || {
                                                let u = link_url.clone();
                                                let cl = chat_lbl.clone();
                                                ActionChip(
                                                    IconKind::Share,
                                                    "Choose Browser",
                                                    palette.accent_text,
                                                    move || {
                                                        vm.get().on_open_external_link(
                                                            u.clone(),
                                                            chat_id,
                                                            cl.clone(),
                                                        );
                                                        selected_msg.set(None);
                                                    },
                                                );
                                            },
                                        );
                                    }
                                    if show_copy {
                                        if shown {
                                            GlassHairline(palette, 10.0, 10.0);
                                        }
                                        shown = true;
                                        let copy = Rc::clone(&source);
                                        ActionChip(
                                            IconKind::Copy,
                                            "Copy",
                                            palette.text_primary,
                                            move || {
                                                if let Some(content) = copy.clipboard_text() {
                                                    clipboard_write_text(&content);
                                                }
                                                selected_msg.set(None);
                                            },
                                        );
                                    }
                                    if show_translate {
                                        if shown {
                                            GlassHairline(palette, 10.0, 10.0);
                                        }
                                        shown = true;
                                        Box(
                                            Modifier::empty().test_tag("msg-action-translate"),
                                            BoxSpec::new(),
                                            move || {
                                                ActionChip(
                                                    IconKind::Document,
                                                    if is_translated {
                                                        "Show original"
                                                    } else {
                                                        "Translate"
                                                    },
                                                    palette.accent_text,
                                                    move || {
                                                        if is_translated {
                                                            vm.get().on_dismiss_translation(
                                                                chat_id, msg_id,
                                                            );
                                                        } else {
                                                            vm.get().on_translate_message(
                                                                chat_id, msg_id, None,
                                                            );
                                                        }
                                                        selected_msg.set(None);
                                                    },
                                                );
                                            },
                                        );
                                    }
                                    if show_transcribe {
                                        if shown {
                                            GlassHairline(palette, 10.0, 10.0);
                                        }
                                        shown = true;
                                        Box(
                                            Modifier::empty().test_tag("msg-action-transcribe"),
                                            BoxSpec::new(),
                                            move || {
                                                ActionChip(
                                                    IconKind::Mic,
                                                    "Transcribe",
                                                    palette.accent_text,
                                                    move || {
                                                        vm.get()
                                                            .on_transcribe_audio(chat_id, msg_id);
                                                        selected_msg.set(None);
                                                    },
                                                );
                                            },
                                        );
                                    }
                                    if show_pin {
                                        if shown {
                                            GlassHairline(palette, 10.0, 10.0);
                                        }
                                        shown = true;
                                        let pin_action = if msg_is_pinned {
                                            MessagePinAction::Unpin
                                        } else {
                                            MessagePinAction::Pin
                                        };
                                        ActionChip(
                                            IconKind::Pin,
                                            if msg_is_pinned { "Unpin" } else { "Pin" },
                                            palette.text_primary,
                                            move || {
                                                vm.get().on_update_message_pin(
                                                    chat_id, msg_id, pin_action,
                                                );
                                                selected_msg.set(None);
                                            },
                                        );
                                    }
                                    if show_edit {
                                        if shown {
                                            GlassHairline(palette, 10.0, 10.0);
                                        }
                                        shown = true;
                                        let orig = crangram_client::format_mentions_as_markdown(
                                            &source.text,
                                            &source.entities,
                                        );
                                        ActionChip(
                                            IconKind::Edit,
                                            "Edit",
                                            palette.text_primary,
                                            move || {
                                                vm.get().on_set_composer_mode(ComposerMode::Edit {
                                                    message_id: msg_id,
                                                    original: orig.clone(),
                                                    has_replaceable_media: can_replace_media,
                                                });
                                                selected_msg.set(None);
                                            },
                                        );
                                        if can_replace_media {
                                            let default_kind = source
                                                .attachment
                                                .as_ref()
                                                .map(MessageAttachment::replacement_kind);
                                            GlassHairline(palette, 10.0, 10.0);
                                            Box(
                                                Modifier::empty()
                                                    .test_tag("msg-action-replace-media"),
                                                BoxSpec::new(),
                                                move || {
                                                    ActionChip(
                                                        IconKind::Photo,
                                                        "Replace media",
                                                        palette.accent_text,
                                                        move || {
                                                            vm.get().on_replace_message_media(
                                                                chat_id,
                                                                msg_id,
                                                                None,
                                                                default_kind,
                                                            );
                                                            selected_msg.set(None);
                                                        },
                                                    );
                                                },
                                            );
                                        }
                                        if !chat_id.is_secret() {
                                            GlassHairline(palette, 10.0, 10.0);
                                            Box(
                                                Modifier::empty().test_tag("msg-action-edit-rich"),
                                                BoxSpec::new(),
                                                move || {
                                                    ActionChip(
                                                        IconKind::Document,
                                                        "Edit Rich / Buttons",
                                                        palette.accent_text,
                                                        move || {
                                                            vm.get().on_open_rich_composer(
                                                                chat_id,
                                                                Some(msg_id),
                                                            );
                                                            selected_msg.set(None);
                                                        },
                                                    );
                                                },
                                            );
                                        }
                                    }
                                    if shown {
                                        GlassHairline(palette, 10.0, 10.0);
                                    }
                                    ActionChip(
                                        IconKind::Check,
                                        "Select",
                                        palette.text_primary,
                                        move || {
                                            selected_ids.set(SelectedIds::single(chat_id, msg_id));
                                            selected_msg.set(None);
                                        },
                                    );
                                    if can_view_reactions {
                                        GlassHairline(palette, 10.0, 10.0);
                                        Box(
                                            Modifier::empty().test_tag("msg-action-reactions"),
                                            BoxSpec::new(),
                                            move || {
                                                ActionChip(
                                                    IconKind::Emoji,
                                                    "Reactions",
                                                    palette.accent_text,
                                                    move || {
                                                        vm.get().on_load_message_reactions(
                                                            chat_id, msg_id, None, None,
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                    }
                                    if can_check_read_by {
                                        let read_label = if matches!(chat_id, ChatId::User(_)) {
                                            "Read time"
                                        } else {
                                            "Seen by"
                                        };
                                        GlassHairline(palette, 10.0, 10.0);
                                        Box(
                                            Modifier::empty().test_tag("msg-action-seen-by"),
                                            BoxSpec::new(),
                                            move || {
                                                ActionChip(
                                                    IconKind::DoubleCheck,
                                                    read_label,
                                                    palette.accent_text,
                                                    move || {
                                                        vm.get().on_load_message_read_by(
                                                            chat_id, msg_id,
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                    }
                                    if !is_secret
                                        && !outgoing
                                        && let Ok(tl_id) = i32::try_from(msg_id)
                                        && tl_id > 0
                                    {
                                        GlassHairline(palette, 10.0, 10.0);
                                        Box(
                                            Modifier::empty().test_tag("msg-action-report"),
                                            BoxSpec::new(),
                                            move || {
                                                ActionChip(
                                                    IconKind::Alert,
                                                    "Report",
                                                    palette.danger_red,
                                                    move || {
                                                        vm.get().on_report_messages(
                                                            chat_id,
                                                            vec![tl_id],
                                                        );
                                                        selected_msg.set(None);
                                                    },
                                                );
                                            },
                                        );
                                    }
                                    if let Some(review) = &removal {
                                        let review = review.clone();
                                        GlassHairline(palette, 10.0, 10.0);
                                        ActionChip(
                                            IconKind::Trash,
                                            "Delete",
                                            palette.danger_red,
                                            move || {
                                                selected_msg.set(Some(MessageSelection::Delete(
                                                    review.clone(),
                                                )));
                                            },
                                        );
                                    }
                                },
                            );
                            if let Some(view) = participants_col.clone() {
                                crate::reaction_picker::ReactionParticipantsPanel(
                                    chat_id,
                                    msg_id,
                                    preview.reactions.clone(),
                                    view,
                                    palette,
                                    vm,
                                    move || {
                                        vm.get().on_clear_message_reactions();
                                        selected_msg.set(None);
                                    },
                                );
                            }
                            if let Some(rb) = rb_panel.clone() {
                                Column(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(10.0)
                                        .padding_symmetric(10.0, 8.0)
                                        .test_tag("msg-read-by-panel"),
                                    ColumnSpec::new()
                                        .vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                                    move || {
                                        if rb.loading {
                                            Text(
                                                "Checking who read this message…",
                                                Modifier::empty(),
                                                text_style(
                                                    12.0,
                                                    FontWeight::NORMAL,
                                                    palette.text_secondary,
                                                ),
                                            );
                                        } else if rb.readers.is_empty() {
                                            Text(
                                                "No readers reported yet.",
                                                Modifier::empty(),
                                                text_style(
                                                    12.0,
                                                    FontWeight::NORMAL,
                                                    palette.text_muted,
                                                ),
                                            );
                                        } else {
                                            let header = if matches!(chat_id, ChatId::User(_)) {
                                                "Read time".to_owned()
                                            } else {
                                                format!("Seen by ({})", rb.readers.len())
                                            };
                                            Text(
                                                header,
                                                Modifier::empty(),
                                                text_style(
                                                    12.0,
                                                    FontWeight::SEMI_BOLD,
                                                    palette.accent_text,
                                                ),
                                            );
                                            for reader in rb.readers.iter().take(8) {
                                                let reader_uid = reader.user_id;
                                                let label = format!(
                                                    "{} · {}",
                                                    reader.name, reader.read_time_label
                                                );
                                                Row(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .rounded_corners(6.0)
                                                        .test_tag(format!(
                                                            "msg-reader-{reader_uid}"
                                                        ))
                                                        .clickable(move |_: Point| {
                                                            vm.get().on_clear_message_read_by();
                                                            selected_msg.set(None);
                                                            vm.get().on_open_chat_info(
                                                                ChatId::User(reader_uid),
                                                            );
                                                        })
                                                        .padding_symmetric(4.0, 3.0),
                                                    RowSpec::new()
                                                        .horizontal_arrangement(
                                                            LinearArrangement::SpaceBetween,
                                                        )
                                                        .vertical_alignment(
                                                            VerticalAlignment::CenterVertically,
                                                        ),
                                                    move || {
                                                        Text(
                                                            label.clone(),
                                                            Modifier::empty(),
                                                            text_style(
                                                                12.0,
                                                                FontWeight::MEDIUM,
                                                                palette.text_primary,
                                                            ),
                                                        );
                                                    },
                                                );
                                            }
                                        }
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
fn ActionPreview(message: Rc<ChatMessage>, palette: CrangramPalette) {
    let is_video = matches!(message.attachment, Some(MessageAttachment::Video { .. }));
    let image = match &message.attachment {
        Some(MessageAttachment::Photo { bytes, .. }) => bytes.clone(),
        Some(MessageAttachment::Video { thumb_bytes, .. }) => thumb_bytes.clone(),
        _ => None,
    };
    let caption = match &message.attachment {
        Some(MessageAttachment::Photo { caption, .. }) if message.text.is_empty() => {
            caption.clone()
        }
        _ => message.text.clone(),
    };
    let meta = VoiceMeta {
        time_label: message.time_label.clone(),
        edited: message.edited,
        ttl_remaining_secs: message.ttl_remaining_secs,
        views: message.views,
        post_author: message.post_author.clone(),
        outgoing: false,
        delivery_icon: IconKind::Check,
        delivery_color: palette.text_muted,
        meta_color: palette.text_muted,
    };
    Column(
        crate::glass::panel(
            entering(Modifier::empty(), Entrance::Piece(1))
                .fill_max_width()
                .test_tag("action-preview"),
            19.0,
            palette.surface,
        )
        .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            if !message.sender_name.is_empty() {
                TextWithOptions(
                    message.sender_name.clone(),
                    Modifier::empty(),
                    text_style(14.0, FontWeight::BOLD, palette.accent_text),
                    single_line_options(),
                );
            }
            if let Some(bytes) = image.as_ref().filter(|b| !b.is_empty()) {
                let key = crate::widgets::content_image_key("action-preview", bytes);
                let raw = bytes.to_arc();
                Box(
                    Modifier::empty()
                        .fill_max_width()
                        .height(152.0)
                        .rounded_corners(12.0)
                        .clip_to_bounds(),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        cranpose::AsyncImage(
                            cranpose::prelude::ImageRequest::bytes(key.clone(), Arc::clone(&raw)),
                            None,
                            Modifier::empty().fill_max_size(),
                            cranpose::prelude::ContentScale::Crop,
                            || {},
                            |_| {},
                        );
                        if is_video {
                            Box(
                                crate::glass::panel(
                                    Modifier::empty().size_points(44.0, 44.0),
                                    22.0,
                                    Color::from_rgba_u8(12, 26, 44, 150),
                                ),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    VectorIcon(
                                        IconKind::Play,
                                        Color::from_rgb_u8(255, 255, 255),
                                        19.0,
                                    );
                                },
                            );
                        }
                    },
                );
            }
            if !caption.is_empty() || image.is_none() {
                let mut options = single_line_options();
                options.soft_wrap = true;
                options.max_lines = Some(6);
                TextWithOptions(
                    if caption.is_empty() {
                        "Attachment".to_owned()
                    } else {
                        caption.clone()
                    },
                    Modifier::empty(),
                    text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                    options,
                );
            }
            MessageMetaRow(meta.clone(), palette);
        },
    );
}

fn outgoing_group_read_by_supported(chat_id: ChatId, msg: &ChatMessage) -> bool {
    msg.outgoing
        && msg.id > 0
        && msg.id <= i64::from(i32::MAX)
        && match chat_id {
            ChatId::Group(_) | ChatId::Channel(_) => true,
            ChatId::User(_) => msg.delivery == DeliveryState::Read,
            ChatId::Secret(_) => false,
        }
}

/// One emoji of the quick strip. It hops in after the one before it and grows under the finger.
#[composable]
fn QuickReaction(
    emoji: String,
    order: u8,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let hop = entering(Modifier::empty(), Entrance::Piece(order + 1));
    Box(
        touch.clickable(
            touch
                .lift(hop, 0.34)
                .size_points(42.0, 42.0)
                .test_tag(format!("quick-reaction-{order}"))
                .content_description(emoji.clone()),
            move |_: Point| on_click(),
        ),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                emoji.clone(),
                Modifier::empty(),
                text_style(22.0, FontWeight::NORMAL, palette.text_primary),
            );
        },
    );
}

/// The entrance of `message` when it just arrived, and nothing for a message of the history.
#[composable]
pub(crate) fn rememberEntrance(
    arrivals: &Rc<RefCell<Arrivals>>,
    message: &ChatMessage,
) -> Option<Entrance> {
    remember(|| {
        arrivals
            .borrow_mut()
            .claim(message.id)
            .then_some(if message.outgoing {
                Entrance::SentMessage
            } else {
                Entrance::ReceivedMessage
            })
    })
    .with(|entrance| *entrance)
}

// Measure the input and delivery controls first. The tray can scroll in the remaining space.
#[composable]
fn AttachmentTray(visible: bool, content: impl Fn() + Clone + 'static) {
    Box(
        Modifier::empty().weight_with_fill(1.0, false),
        BoxSpec::new(),
        move || {
            Unfolding(visible, content.clone());
        },
    );
}

#[composable]
fn AttachmentAction(
    icon: IconKind,
    label: &'static str,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let capsule = crate::glass::pill(
        Modifier::empty().height_in(44.0, f32::INFINITY),
        palette.surface,
    );
    Row(
        touch
            .clickable(capsule, move |_: Point| on_click())
            .padding_symmetric(12.0, 8.0),
        RowSpec::new()
            .vertical_alignment(VerticalAlignment::CenterVertically)
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            VectorIcon(icon, palette.accent_text, 16.0);
            Text(
                label,
                Modifier::empty(),
                text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ComposerScheduleMode {
    Enabled,
    Disabled,
}

#[derive(Clone, PartialEq)]
pub(crate) struct ComposerBindings {
    pub(crate) chat_id: ChatId,
    pub(crate) composer_state: TextFieldState,
    pub(crate) composer_mode: ComposerMode,
    pub(crate) composer_focus: FocusRef,
    pub(crate) on_up_empty: Callback,
    pub(crate) on_open_reply: IdCallback,
    pub(crate) show_emojis: MutableState<bool>,
    pub(crate) show_attach: MutableState<bool>,
    pub(crate) recording: RecordingSlice,
    pub(crate) input_placeholder: Cow<'static, str>,
    pub(crate) input_test_tag: &'static str,
    pub(crate) send_override: Option<Callback>,
    pub(crate) schedule_mode: ComposerScheduleMode,
}

#[composable]
pub(crate) fn ComposerArea(
    bindings: ComposerBindings,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let chat_id = bindings.chat_id;
    let composer_state = bindings.composer_state;
    let composer_mode = bindings.composer_mode;
    let composer_focus = bindings.composer_focus;
    let focus_on_reply = composer_focus.clone();
    CollectFlow(
        (chat_id, composer_state.id()),
        vm.get().composer_mode(),
        move |mode| {
            if matches!(mode, ComposerMode::Reply { .. } | ComposerMode::External(_)) {
                focus_on_reply.request_focus();
            }
        },
    );
    let on_up_empty = bindings.on_up_empty;
    let on_open_reply = bindings.on_open_reply;
    let show_emojis = bindings.show_emojis;
    let show_attach = bindings.show_attach;
    let recording_round_video = key((chat_id, composer_state.id()), || {
        rememberMutableStateOf(|| false)
    });
    let recording = bindings.recording;
    let input_placeholder = bindings.input_placeholder;
    let input_test_tag = bindings.input_test_tag;
    let send_override = bindings.send_override;
    let schedule_enabled = bindings.schedule_mode == ComposerScheduleMode::Enabled;

    let scope = rememberCoroutineScope();
    let has_pasted_rich = vm
        .get()
        .has_pasted_rich()
        .collectAsStateWithLifecycle()
        .get();
    let delivery_mode = vm.get().delivery_mode().collectAsStateWithLifecycle().get();
    let pending = vm
        .get()
        .scheduled_send()
        .collectAsStateWithLifecycle()
        .get()
        == crangram_client::ScheduledSend::Pending;
    let scheduling_available = schedule_enabled
        && !chat_id.is_secret()
        && !matches!(composer_mode, ComposerMode::Edit { .. });
    let can_schedule = scheduling_available && !pending;
    let owner = vm
        .get()
        .account()
        .collectAsStateWithLifecycle()
        .read(|me| me.as_ref().map(|p| p.user_id));
    let reminders = chat_id.is_saved_messages(owner);
    let scheduled_attachment = scheduling_available && delivery_mode.schedule_date().is_some();
    let when_online = vm
        .get()
        .can_send_when_online()
        .collectAsStateWithLifecycle()
        .get();
    let pick_schedule = rememberMutableStateOf(|| false);
    let pick_send_as = rememberMutableStateOf(|| false);
    let send_as_state = vm.get().send_as().collectAsStateWithLifecycle().get();
    if pick_send_as.get()
        && let Some(state) = send_as_state
            .clone()
            .filter(|s| s.chat == chat_id && s.has_choices())
    {
        crate::send_as_picker::SendAsPickerDialog(
            state,
            crate::send_as_picker::SendAsSurface::Chat(vm),
            palette,
            Callback::new(move || pick_send_as.set(false)),
        );
    }
    if pick_schedule.get() && can_schedule {
        let initial = match delivery_mode {
            SendDeliveryMode::Scheduled(ts) | SendDeliveryMode::Recurring { at: ts, .. } => {
                Some(ts)
            }
            _ => None,
        };
        crate::schedule_picker::SchedulePicker(
            initial,
            palette,
            move || pick_schedule.set(false),
            move |ts| {
                vm.get().on_delivery_time(ts);
                pick_schedule.set(false);
            },
        );
    }
    let show_poll_composer = rememberMutableStateOf(|| false);
    let show_location_picker = rememberMutableStateOf(|| false);
    let show_contact_picker = rememberMutableStateOf(|| false);
    let show_checklist_composer = rememberMutableStateOf(|| false);
    let effect_picker = rememberMutableStateOf(|| None::<EffectPickerSource>);
    let can_pick_effect = matches!(chat_id, ChatId::User(_))
        && send_override.is_none()
        && !matches!(composer_mode, ComposerMode::Edit { .. });
    let can_create_poll = schedule_enabled && !chat_id.is_secret();
    let active_topic_id = vm
        .get()
        .ui_state()
        .collectAsStateWithLifecycle()
        .get()
        .messages
        .active_forum_topic_id;
    let external = matches!(composer_mode, ComposerMode::External(_));
    let reply_to_id = match composer_mode {
        ComposerMode::Reply { message_id, .. } => Some(message_id),
        _ => None,
    };
    if show_poll_composer.get() && can_create_poll {
        crate::poll_dialogs::PollComposerDialog(
            chat_id,
            active_topic_id,
            vm,
            palette,
            Callback::new(move || show_poll_composer.set(false)),
        );
    }
    if let Some(source) = effect_picker.get()
        && !chat_id.is_secret()
    {
        let c08_state = vm
            .get()
            .effects_dice_emoji()
            .collectAsStateWithLifecycle()
            .get();
        crate::effects_dice_emoji_ui::EffectsDiceEmojiSheet(
            chat_id,
            source,
            c08_state,
            palette,
            vm,
            Callback::new(move || effect_picker.set(None)),
        );
    }
    if show_location_picker.get() && can_create_poll {
        crate::location_contact_dialog::LocationPickerDialog(
            chat_id,
            crate::location_contact_dialog::LocationTarget::Send {
                reply_to_id,
                topic_id: active_topic_id,
            },
            vm,
            palette,
            Callback::new(move || show_location_picker.set(false)),
        );
    }
    if show_contact_picker.get() && can_create_poll {
        crate::location_contact_dialog::ContactShareDialog(
            chat_id,
            reply_to_id,
            active_topic_id,
            vm,
            palette,
            Callback::new(move || show_contact_picker.set(false)),
        );
    }
    if show_checklist_composer.get() && can_create_poll {
        crate::checklist_dialogs::ChecklistComposerDialog(
            chat_id,
            None,
            vm,
            palette,
            Callback::new(move || show_checklist_composer.set(false)),
        );
    }
    let expression_picker = vm
        .get()
        .expression_picker()
        .collectAsStateWithLifecycle()
        .get();
    let bot_chat = vm.get().bot_chat().collectAsStateWithLifecycle().get();
    let show_quick_replies = rememberMutableStateOf(|| false);
    let can_expire = chat_id.is_other_user(owner) && !bot_chat.is_bot_chat;
    let can_use_shortcuts = schedule_enabled
        && can_expire
        && matches!(composer_mode, ComposerMode::Normal)
        && matches!(delivery_mode, SendDeliveryMode::Normal);
    if can_use_shortcuts && show_quick_replies.get() {
        crate::quick_replies::QuickRepliesSheet(
            chat_id,
            vm,
            palette,
            Callback::new(move || show_quick_replies.set(false)),
        );
    }
    let chat_state = vm.get().ui_state().collectAsStateWithLifecycle().get();
    let has_messages = !chat_state.messages.active_messages.is_empty();
    let slow_until = if send_override.is_none() {
        chat_state.slow_mode_until(chat_id, &composer_mode, delivery_mode)
    } else {
        None
    };
    let sticker_gif_catalog = vm
        .get()
        .sticker_gif_catalog()
        .collectAsStateWithLifecycle()
        .get();
    let insets = window_insets();
    let bottom_pad = insets.safe_area.bottom.max(insets.ime.bottom);

    let offline = !vm
        .get()
        .connection()
        .collectAsStateWithLifecycle()
        .get()
        .can_submit_message();
    let send_cb = send_override.unwrap_or_else(|| {
        Callback::new(move || {
            if vm.get().on_submit_composer(
                chat_id,
                &composer_state.text(),
                Some((composer_state.id(), composer_state.text_revision())),
            ) {
                composer_state.edit(|buf| buf.clear());
            }
        })
    });

    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_each(2.0, 2.0, 2.0, bottom_pad),
        ColumnSpec::new(),
        move || {
            if let Some(until) = slow_until {
                let time = vm
                    .get()
                    .localization()
                    .collectAsStateWithLifecycle()
                    .read(|locale| locale.format_local_deadline(until));
                ComposerNotice(
                    Modifier::empty().test_tag("composer-slow-mode"),
                    Some(IconKind::Clock),
                    format!("Slow mode until {time}"),
                    palette,
                    move || {
                        if can_schedule {
                            PillButton(
                                "Schedule".to_string(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag("slow-mode-schedule"),
                                move || pick_schedule.set(true),
                            );
                        }
                    },
                );
            }
            if offline && composer_state.with_text(|text| !text.trim().is_empty()) {
                ComposerNotice(
                    Modifier::empty().test_tag("composer-offline"),
                    Some(IconKind::Clock),
                    "Offline. Retry when connected.".into(),
                    palette,
                    || {},
                );
            }
            crate::bot_interactions_ui::BotComposerPanel(
                chat_id,
                composer_state,
                Arc::clone(&bot_chat),
                has_messages,
                palette,
                vm,
            );
            if let Some((_, scope_notice)) = vm
                .get()
                .bot_management()
                .collectAsStateWithLifecycle()
                .get()
                .active_guest_mention(&composer_state.text())
            {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface_elevated)
                        .rounded_corners(10.0)
                        .padding_symmetric(10.0, 6.0)
                        .test_tag("guest-bot-scope-banner"),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        VectorIcon(IconKind::Shield, palette.accent_text, 14.0);
                        Text(
                            scope_notice.clone(),
                            Modifier::empty().weight(1.0),
                            text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                        );
                    },
                );
            }
            ComposerAutocompleteBar(composer_state, vm, palette);
            if !chat_id.is_secret() {
                crate::composer_preview::PreviewBar(
                    chat_id,
                    composer_state,
                    has_pasted_rich,
                    palette,
                    vm,
                );
            }
            let editing = matches!(composer_mode, ComposerMode::Edit { .. });
            if !editing
                && !chat_id.is_secret()
                && let Some(target) = vm
                    .get()
                    .ui_state()
                    .collectAsStateWithLifecycle()
                    .read(|state| state.messages.retry_draft)
                && target.chat == chat_id
            {
                draft_review::DraftReview(target, composer_state, palette, vm);
            }
            if !editing && matches!(chat_id, ChatId::User(_)) {
                SelectedMessageEffect(palette, vm);
            }
            let delivery =
                (delivery_mode != SendDeliveryMode::Normal && !editing).then_some(delivery_mode);
            let last_delivery = rememberLatest(delivery);
            Unfolding(delivery.is_some(), move || {
                if let Some(mode) = last_delivery {
                    DeliveryBanner(mode, pending, palette, vm);
                }
            });
            Unfolding(has_pasted_rich && !editing, move || {
                ComposerNotice(
                    Modifier::empty(),
                    None,
                    "Rich formatting attached".into(),
                    palette,
                    move || {
                        PillButton(
                            "Send plain".to_string(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty(),
                            move || vm.get().on_clear_pasted_rich(),
                        );
                    },
                );
            });
            let banner = match composer_mode.clone() {
                ComposerMode::Normal => None,
                ComposerMode::External(selection) => {
                    let dialogs = vm.get().dialogs_slice().collectAsStateWithLifecycle().get();
                    let title = dialogs
                        .dialogs
                        .iter()
                        .find(|dialog| dialog.id == selection.source && !dialog.title.is_empty())
                        .map_or_else(
                            || "Quoting another chat".to_owned(),
                            |dialog| format!("Quoting {}", dialog.title),
                        );
                    Some(((title, selection.excerpt.preview().into_owned()), None))
                }
                ComposerMode::Reply { preview, .. } => Some((
                    match preview {
                        crate::presentation::ReplyPreview::Message(text) => {
                            ("Replying".to_owned(), text)
                        }
                        crate::presentation::ReplyPreview::Quote(quote) => {
                            ("Quoting".to_owned(), quote.preview().into_owned())
                        }
                    },
                    None,
                )),
                ComposerMode::Edit {
                    message_id,
                    original,
                    has_replaceable_media,
                } => Some((
                    (
                        "Editing".to_owned(),
                        if original.is_empty() && has_replaceable_media {
                            "Media attachment".to_owned()
                        } else {
                            original
                        },
                    ),
                    has_replaceable_media.then_some(message_id),
                )),
            };
            let last_banner = rememberLatest(banner.clone());
            let open_reply = if external {
                Some(Callback::new(move || vm.get().on_open_draft_quote()))
            } else {
                reply_to_id.map(|id| {
                    let jump = on_open_reply.clone();
                    Callback::new(move || jump.call(id))
                })
            };
            Unfolding(banner.is_some(), move || {
                let Some(((title, preview), replace_msg_id)) = last_banner.clone() else {
                    return;
                };
                let replace_action = replace_msg_id.map(|edit_id| {
                    Callback::new(move || {
                        let caption = composer_state.text();
                        vm.get()
                            .on_replace_message_media(chat_id, edit_id, Some(caption), None);
                        vm.get().on_clear_composer_mode();
                    })
                });
                ModeBanner(
                    title,
                    preview,
                    open_reply.clone(),
                    replace_action,
                    palette,
                    move || {
                        vm.get().on_clear_composer_mode();
                    },
                );
            });
            let tray_focus = composer_focus.clone();
            AttachmentTray(show_attach.get(), move || {
                let tray_focus = tray_focus.clone();
                let scroll = remember(|| cranpose::prelude::ScrollState::new(0.0)).with(|s| *s);
                Column(
                    crate::glass::panel(
                        Modifier::empty()
                            .fill_max_width()
                            .padding_symmetric(8.0, 3.0),
                        22.0,
                        palette.surface,
                    )
                    .padding_vertical(6.0)
                    .clip_to_bounds()
                    .test_tag("composer-attachment-viewport")
                    .vertical_scroll(scroll, false),
                    ColumnSpec::new(),
                    move || {
                        let expiry = vm
                            .get()
                            .ephemeral_mode()
                            .collectAsStateWithLifecycle()
                            .get();
                        let private_chat = !external && schedule_enabled && can_expire;
                        let disappearing = private_chat && expiry.is_ephemeral();
                        if !disappearing {
                            ComposerFormatStrip(
                                composer_state,
                                crangram_client::rich_text::ComposeSyntax::Message,
                                delivery_mode,
                                can_schedule.then(|| {
                                    IdCallback::new(move |ts| {
                                        vm.get().on_schedule_at(ts);
                                        show_attach.set(false);
                                    })
                                }),
                                (!reminders).then(|| {
                                    Callback::new(move || vm.get().on_toggle_silent_send())
                                }),
                                palette,
                            );
                        }
                        if disappearing
                            && let crangram_client::EphemeralMediaMode::TimedSecs(seconds) = expiry
                        {
                            crate::ephemeral_media_view::PhotoExpirySlider(vm, seconds);
                        }
                        let paste_menu_ctx = PasteContext {
                            chat_id,
                            scope,
                            composer_state,
                            composer_focus: tray_focus.clone(),
                            vm,
                        };
                        FlowRow(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_symmetric(12.0, 6.0),
                            FlowSpec::new()
                                .main_axis_spacing(8.0)
                                .cross_axis_spacing(8.0),
                            move || {
                                if !disappearing && can_schedule {
                                    PillButton(
                                        if reminders {
                                            "Set reminder"
                                        } else {
                                            "Pick date"
                                        }
                                        .into(),
                                        palette.accent_soft,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("composer-pick-date"),
                                        move || {
                                            show_attach.set(false);
                                            pick_schedule.set(true);
                                        },
                                    );
                                }
                                if !disappearing && can_schedule && when_online {
                                    PillButton(
                                        "When online".into(),
                                        palette.accent_soft,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("composer-when-online"),
                                        move || {
                                            show_attach.set(false);
                                            vm.get()
                                                .on_set_delivery_mode(SendDeliveryMode::WhenOnline);
                                        },
                                    );
                                }
                                if !disappearing && schedule_enabled && !chat_id.is_secret() {
                                    PillButton(
                                        if reminders { "Reminders" } else { "Scheduled" }.into(),
                                        palette.accent_soft,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("composer-outbox"),
                                        move || {
                                            show_attach.set(false);
                                            vm.get().on_open_outbox(chat_id);
                                        },
                                    );
                                }
                                if private_chat
                                    && (delivery_mode == SendDeliveryMode::Normal || disappearing)
                                {
                                    crate::ephemeral_media_view::PhotoExpiryChoices(
                                        vm, expiry, palette,
                                    );
                                }
                                if disappearing && delivery_mode != SendDeliveryMode::Normal {
                                    return;
                                }
                                AttachmentAction(
                                    IconKind::Photo,
                                    if scheduled_attachment {
                                        "Schedule photo"
                                    } else {
                                        "Photo"
                                    },
                                    palette,
                                    move || {
                                        show_attach.set(false);
                                        vm.get().on_pick_attachment(chat_id, AttachmentKind::Media);
                                    },
                                );
                                // No file, editor or album route may silently drop expiry.
                                if disappearing {
                                    return;
                                }
                                AttachmentAction(
                                    IconKind::Document,
                                    if scheduled_attachment {
                                        "Schedule file"
                                    } else {
                                        "File"
                                    },
                                    palette,
                                    move || {
                                        show_attach.set(false);
                                        vm.get().on_pick_attachment(chat_id, AttachmentKind::File);
                                    },
                                );
                                if !chat_id.is_secret() {
                                    Box(
                                        Modifier::empty().test_tag("composer-attach-album"),
                                        BoxSpec::new(),
                                        move || {
                                            AttachmentAction(
                                                IconKind::Photo,
                                                "Album",
                                                palette,
                                                move || {
                                                    show_attach.set(false);
                                                    vm.get().on_open_album_composer(chat_id);
                                                },
                                            );
                                        },
                                    );
                                }
                                Box(
                                    Modifier::empty().test_tag("composer-attach-edit-media"),
                                    BoxSpec::new(),
                                    move || {
                                        AttachmentAction(
                                            IconKind::Edit,
                                            "Edit photo or video",
                                            palette,
                                            move || {
                                                show_attach.set(false);
                                                vm.get().on_pick_edited_media(chat_id);
                                            },
                                        );
                                    },
                                );
                                // Other pickers cannot preserve a reply to another chat.
                                if external {
                                    return;
                                }
                                if !chat_id.is_secret() {
                                    Box(
                                        Modifier::empty().test_tag("composer-effects-dice-btn"),
                                        BoxSpec::new(),
                                        move || {
                                            AttachmentAction(
                                                IconKind::Emoji,
                                                "Dice & Effects",
                                                palette,
                                                move || {
                                                    show_attach.set(false);
                                                    effect_picker
                                                        .set(Some(EffectPickerSource::Attachment));
                                                },
                                            );
                                        },
                                    );
                                }
                                Box(
                                    Modifier::empty().test_tag("composer-attach-round-video"),
                                    BoxSpec::new(),
                                    move || {
                                        AttachmentAction(
                                            IconKind::Video,
                                            if scheduled_attachment {
                                                "Schedule video note"
                                            } else {
                                                "Video Note"
                                            },
                                            palette,
                                            move || {
                                                show_attach.set(false);
                                                vm.get().on_pick_round_video(chat_id);
                                            },
                                        );
                                    },
                                );
                                Box(
                                    Modifier::empty()
                                        .test_tag("composer-attach-record-round-video"),
                                    BoxSpec::new(),
                                    move || {
                                        AttachmentAction(
                                            IconKind::Video,
                                            "Record Video Note",
                                            palette,
                                            move || {
                                                show_attach.set(false);
                                                show_emojis.set(false);
                                                recording_round_video.set(true);
                                            },
                                        );
                                    },
                                );
                                if !chat_id.is_secret() {
                                    Box(
                                        Modifier::empty().test_tag("composer-attach-rich-doc"),
                                        BoxSpec::new(),
                                        move || {
                                            AttachmentAction(
                                                IconKind::Document,
                                                "Rich Document",
                                                palette,
                                                move || {
                                                    show_attach.set(false);
                                                    vm.get().on_open_rich_composer(chat_id, None);
                                                },
                                            );
                                        },
                                    );
                                }
                                if can_create_poll {
                                    Box(
                                        Modifier::empty().test_tag("composer-attach-poll"),
                                        BoxSpec::new(),
                                        move || {
                                            AttachmentAction(
                                                IconKind::Stats,
                                                "Poll",
                                                palette,
                                                move || {
                                                    show_attach.set(false);
                                                    show_poll_composer.set(true);
                                                },
                                            );
                                        },
                                    );
                                    Box(
                                        Modifier::empty().test_tag("composer-attach-location"),
                                        BoxSpec::new(),
                                        move || {
                                            AttachmentAction(
                                                IconKind::Location,
                                                "Location",
                                                palette,
                                                move || {
                                                    show_attach.set(false);
                                                    show_location_picker.set(true);
                                                },
                                            );
                                        },
                                    );
                                    Box(
                                        Modifier::empty().test_tag("composer-attach-contact"),
                                        BoxSpec::new(),
                                        move || {
                                            AttachmentAction(
                                                IconKind::Phone,
                                                "Contact",
                                                palette,
                                                move || {
                                                    show_attach.set(false);
                                                    show_contact_picker.set(true);
                                                },
                                            );
                                        },
                                    );
                                    Box(
                                        Modifier::empty().test_tag("composer-attach-checklist"),
                                        BoxSpec::new(),
                                        move || {
                                            AttachmentAction(
                                                IconKind::Check,
                                                "Checklist",
                                                palette,
                                                move || {
                                                    show_attach.set(false);
                                                    show_checklist_composer.set(true);
                                                },
                                            );
                                        },
                                    );
                                }
                                if !disappearing {
                                    PillButton(
                                        "AI Edit".into(),
                                        palette.surface_elevated,
                                        palette.accent_text,
                                        Modifier::empty().test_tag("composer-ai-edit-btn"),
                                        move || {
                                            vm.get().on_open_ai_editor(composer_state.text());
                                            show_attach.set(false);
                                        },
                                    );
                                }
                                if rich_clipboard_supported() {
                                    let paste_click = paste_menu_ctx.clone();
                                    AttachmentAction(IconKind::Copy, "Paste", palette, move || {
                                        show_attach.set(false);
                                        trigger_menu_paste(&paste_click);
                                    });
                                }
                                if !disappearing && can_use_shortcuts {
                                    Box(
                                        Modifier::empty().test_tag("composer-quick-replies"),
                                        BoxSpec::new(),
                                        move || {
                                            AttachmentAction(
                                                IconKind::Reply,
                                                "Quick replies",
                                                palette,
                                                move || {
                                                    show_attach.set(false);
                                                    show_quick_replies.set(true);
                                                },
                                            );
                                        },
                                    );
                                }
                            },
                        );
                    },
                );
            });
            let expressions = Arc::clone(&expression_picker);
            let catalog = Arc::clone(&sticker_gif_catalog);
            Unfolding(!external && show_emojis.get(), move || {
                ExpressionPickerPanel(
                    chat_id,
                    composer_state,
                    Arc::clone(&expressions),
                    Arc::clone(&catalog),
                    palette,
                    vm,
                );
            });
            let send_as_for_slot = send_as_state
                .clone()
                .filter(|s| s.chat == chat_id && s.has_choices());
            ComposerInputOrRecordingSlot(
                ComposerInputSlot {
                    chat_id,
                    composer_state,
                    composer_focus: composer_focus.clone(),
                    on_up_empty: on_up_empty.clone(),
                    send_cb: send_cb.clone(),
                    can_submit: !offline && !pending && slow_until.is_none(),
                    external_quote: external,
                    choose_effect: can_pick_effect.then(|| {
                        Callback::new(move || {
                            show_attach.set(false);
                            show_emojis.set(false);
                            vm.get().on_load_message_effects();
                            effect_picker.set(Some(EffectPickerSource::Send));
                        })
                    }),
                    show_emojis,
                    show_attach,
                    recording_round_video,
                    send_as: send_as_for_slot,
                    on_open_send_as: Callback::new(move || pick_send_as.set(true)),
                    recording: recording.clone(),
                    input_placeholder: input_placeholder.clone(),
                    input_test_tag,
                },
                palette,
                vm,
            );
        },
    );
}

/// A strip above the composer that tells how the next message leaves.
#[composable]
fn ComposerNotice<A>(
    modifier: Modifier,
    icon: Option<IconKind>,
    label: String,
    palette: CrangramPalette,
    action: A,
) where
    A: Fn() + 'static,
{
    let action = Rc::new(action);
    Row(
        crate::glass::panel(
            modifier.fill_max_width().padding_symmetric(8.0, 3.0),
            18.0,
            palette.surface,
        )
        .padding_symmetric(12.0, 5.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if let Some(icon) = icon {
                VectorIcon(icon, palette.accent_text, 13.0);
            }
            Text(
                label.clone(),
                Modifier::empty().weight(1.0),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            action();
        },
    );
}

#[composable]
fn SelectedMessageEffect(palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    let effects = vm
        .get()
        .effects_dice_emoji()
        .collectAsStateWithLifecycle()
        .get();
    let Some(id) = effects.selected_effect_id else {
        return;
    };
    let Some(item) = effects.available_effects.iter().find(|item| item.id == id) else {
        return;
    };
    ComposerNotice(
        Modifier::empty(),
        None,
        format!("{} Message effect", item.emoticon),
        palette,
        move || {
            PillButton(
                "Remove".to_owned(),
                palette.surface,
                palette.text_primary,
                Modifier::empty().test_tag("composer-remove-effect"),
                move || vm.get().on_select_message_effect(None),
            );
        },
    );
}

#[composable]
fn DeliveryBanner(
    mode: SendDeliveryMode,
    pending: bool,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    const WAITING: &str = "Waiting for Telegram…";
    let tag = if mode.schedule_date().is_some() {
        "composer-scheduled-banner"
    } else {
        "composer-silent-banner"
    };
    let (icon, label) = match mode {
        SendDeliveryMode::WhenOnline if pending => (IconKind::Clock, WAITING.to_owned()),
        SendDeliveryMode::WhenOnline => (IconKind::Clock, "Send when online".to_owned()),
        SendDeliveryMode::Scheduled(_) | SendDeliveryMode::Recurring { .. } if pending => {
            (IconKind::Clock, WAITING.to_owned())
        }
        SendDeliveryMode::Recurring { at, every } => (
            IconKind::Clock,
            format!(
                "{} · {}",
                crate::presentation::period_label(every),
                crate::schedule_picker::active_delivery_label(at)
            ),
        ),
        SendDeliveryMode::Scheduled(at) => (
            IconKind::Clock,
            crate::schedule_picker::active_delivery_label(at),
        ),
        _ => (
            IconKind::Muted,
            "Sending silently (no notification sound)".to_owned(),
        ),
    };
    ComposerNotice(
        Modifier::empty().test_tag(tag),
        Some(icon),
        label,
        palette,
        move || {
            if !pending {
                if matches!(
                    mode.schedule_date(),
                    Some(crangram_client::ScheduleDate::At(_))
                ) {
                    crate::schedule_picker::RepeatChoice(vm, mode.repeat(), palette);
                }
                PillButton(
                    "Clear".into(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty().test_tag("composer-clear-delivery"),
                    move || vm.get().on_set_delivery_mode(SendDeliveryMode::Normal),
                );
            }
        },
    );
}

#[derive(Clone, PartialEq)]
struct ComposerInputSlot {
    chat_id: ChatId,
    composer_state: TextFieldState,
    composer_focus: FocusRef,
    on_up_empty: Callback,
    send_cb: Callback,
    can_submit: bool,
    external_quote: bool,
    choose_effect: Option<Callback>,
    show_emojis: MutableState<bool>,
    show_attach: MutableState<bool>,
    recording_round_video: MutableState<bool>,
    send_as: Option<crangram_client::SendAsState>,
    on_open_send_as: Callback,
    recording: RecordingSlice,
    input_placeholder: Cow<'static, str>,
    input_test_tag: &'static str,
}

#[composable]
fn ComposerInputOrRecordingSlot(
    slot: ComposerInputSlot,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let recorded = remember(|| Rc::new(Cell::new(false))).with(Rc::clone);
    if slot.recording.recording_voice {
        recorded.set(true);
        RecordingBar(slot.chat_id, slot.recording, palette, vm);
        return;
    }
    if slot.recording_round_video.get() {
        let round_toggle = slot.recording_round_video;
        key((slot.chat_id, slot.composer_state.id()), || {
            crate::round_video_recorder::RoundVideoRecorderBar(
                slot.chat_id,
                palette,
                vm,
                Callback::new(move || round_toggle.set(false)),
            );
        });
        return;
    }

    let has_text = !slot.composer_state.with_text(|t| t.trim().is_empty());
    let composer_state = slot.composer_state;
    let composer_focus = slot.composer_focus;
    let on_up_empty = slot.on_up_empty;
    let send_cb = slot.send_cb;
    let show_emojis = slot.show_emojis;
    let show_attach = slot.show_attach;
    let recording_round_video = slot.recording_round_video;
    let send_as = slot.send_as;
    let on_open_send_as = slot.on_open_send_as;
    let input_placeholder = slot.input_placeholder;
    let input_test_tag = slot.input_test_tag;
    let ime_visible = window_insets().ime.bottom > 0.0;
    let focus_manager = local_focus_manager().current();
    let returned = remember(|| recorded.get()).with(|returned| *returned);
    let row = if returned {
        entering(Modifier::empty(), Entrance::Piece(0))
    } else {
        Modifier::empty()
    };

    let look = ComposerLook::current();
    Row(
        row.fill_max_width().padding_symmetric(look.side, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(look.gap))
            .vertical_alignment(VerticalAlignment::Bottom),
        move || {
            if ime_visible {
                Box(
                    Modifier::empty().test_tag("composer-hide-keyboard-btn"),
                    BoxSpec::new(),
                    move || {
                        VectorIconButton(
                            IconKind::ArrowDown,
                            IconButtonSpec::round(
                                palette.surface,
                                palette.text_primary,
                                look.button,
                            ),
                            move || {
                                let _ = focus_manager.clear_focus();
                            },
                        );
                    },
                );
            }
            if let Some(state) = send_as.clone() {
                crate::send_as_picker::SendAsComposerButton(
                    state,
                    palette,
                    on_open_send_as.clone(),
                );
            }
            Box(
                Modifier::empty().test_tag("composer-attach-btn"),
                BoxSpec::new(),
                move || {
                    VectorIconButton(
                        if show_attach.get() {
                            IconKind::Close
                        } else if look.is_drop {
                            IconKind::Line(LineIcon::Plus)
                        } else {
                            IconKind::Attach
                        },
                        IconButtonSpec::round(palette.surface, palette.text_primary, look.button),
                        move || show_attach.set(!show_attach.get()),
                    );
                },
            );
            let field = {
                let send = send_cb.clone();
                let up = on_up_empty.clone();
                let focus = composer_focus.clone();
                let placeholder = input_placeholder.clone();
                move |place: Modifier| {
                    let send = send.clone();
                    let up = up.clone();
                    let focus = focus.clone();
                    let placeholder = placeholder.clone();
                    key(composer_state.id(), move || {
                        StyledTextField(
                            composer_state,
                            look.field(placeholder)
                                .with_ime_action(ImeAction::Send)
                                .with_submit(send)
                                .with_up_when_empty(up)
                                .with_focus(focus),
                            place
                                .test_tag(input_test_tag)
                                .on_preview_key_event(move |event| {
                                    try_format_shortcut(event, composer_state)
                                }),
                            palette,
                        );
                    });
                }
            };
            let has_emoji = !slot.external_quote;
            if look.is_drop {
                Box(
                    Modifier::empty().weight(1.0),
                    BoxSpec::new().content_alignment(Alignment::BOTTOM_END),
                    move || {
                        field(Modifier::empty().fill_max_width());
                        if has_emoji {
                            EmojiButton(show_emojis, look, palette);
                        }
                    },
                );
            } else {
                field(Modifier::empty().weight(1.0));
                if has_emoji {
                    EmojiButton(show_emojis, look, palette);
                }
            }
            // Clear glass keeps the round video among the attachments.
            if !has_text && !slot.external_quote && !look.is_drop {
                Box(
                    Modifier::empty().test_tag("composer-round-video-btn"),
                    BoxSpec::new(),
                    move || {
                        VectorIconButton(
                            IconKind::Video,
                            IconButtonSpec::round(
                                palette.surface,
                                palette.text_primary,
                                look.button,
                            ),
                            move || {
                                show_attach.set(false);
                                show_emojis.set(false);
                                recording_round_video.set(true);
                            },
                        );
                    },
                );
            }
            let send = send_cb.clone();
            let microphone = if has_text || slot.external_quote {
                None
            } else {
                let revision = composer_state.text_revision();
                Some(rememberMicrophoneControl(
                    (slot.chat_id, composer_state.id(), revision),
                    move || {
                        if composer_state.text_revision() == revision {
                            vm.get().on_start_voice_recording();
                        }
                    },
                ))
            };
            let kind = microphone.map_or(IconKind::Send, |control| control.icon());
            let enabled = if has_text {
                slot.can_submit
            } else {
                !slot.external_quote
            };
            let spec = if enabled && look.is_drop && !has_text {
                IconButtonSpec::round(palette.surface, palette.text_primary, look.button)
            } else if enabled {
                IconButtonSpec::round(palette.accent, palette.text_on_accent, look.button)
            } else {
                IconButtonSpec::round(palette.surface, palette.text_muted, look.button)
            };
            let mut button = if let Some(control) = microphone {
                Modifier::empty()
                    .test_tag("composer-mic-btn")
                    .content_description(control.label("Record voice message"))
            } else {
                Modifier::empty()
                    .test_tag("composer-send-btn")
                    .content_description("Send message")
            };
            if enabled
                && has_text
                && let Some(choose) = slot.choose_effect.clone()
            {
                button = button.on_long_press("Choose a message effect", move || choose.call());
            }
            let press = move || {
                if let Some(control) = microphone {
                    control.press();
                } else if has_text {
                    send.call();
                }
            };
            // The microphone is as clear as the other buttons. A message to send lights it up.
            if look.is_drop && enabled && !has_text {
                VectorIconButtonWithModifier(kind, spec, button, press);
            } else {
                crate::icons::AccentIconButtonEnabled(kind, spec, button, enabled, press);
            }
        },
    );
}

/// The measures of the composer in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ComposerLook {
    button: f32,
    side: f32,
    gap: f32,
    is_drop: bool,
}

impl ComposerLook {
    fn current() -> Self {
        if is_clear() {
            Self {
                button: 60.0,
                side: 10.0,
                gap: 4.0,
                is_drop: true,
            }
        } else {
            Self {
                button: 42.0,
                side: 6.0,
                gap: 4.0,
                is_drop: false,
            }
        }
    }

    fn field(self, placeholder: Cow<'static, str>) -> InputFieldSpec {
        let spec = InputFieldSpec::multiline(placeholder, 5);
        if !self.is_drop {
            return spec;
        }
        InputFieldSpec {
            font_size: 17.0,
            radius: self.button * 0.5,
            pad_h: 19.0,
            pad_v: 18.0,
            end_room: 32.0,
            ..spec
        }
    }
}

/// Opens the emoji, and closes them. It lies inside the field in clear glass.
#[composable]
fn EmojiButton(show: MutableState<bool>, look: ComposerLook, palette: CrangramPalette) {
    let spec = if look.is_drop {
        IconButtonSpec::compact(Color::TRANSPARENT, palette.text_primary, look.button)
    } else {
        IconButtonSpec::round(palette.surface, palette.text_primary, look.button)
    };
    VectorIconButtonWithModifier(
        if show.get() {
            IconKind::Close
        } else {
            IconKind::Emoji
        },
        spec,
        Modifier::empty().test_tag("composer-emoji-btn"),
        move || show.set(!show.get()),
    );
}

#[composable]
fn ModeBanner(
    label: String,
    preview: String,
    open_reply: Option<Callback>,
    replace_media: Option<Callback>,
    palette: CrangramPalette,
    on_dismiss: impl Fn() + 'static,
) {
    let dismiss = Rc::new(on_dismiss);
    Row(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .padding_symmetric(8.0, 3.0),
            18.0,
            palette.surface,
        )
        .padding_symmetric(12.0, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty()
                    .size_points(3.0, 26.0)
                    .background(palette.accent)
                    .rounded_corners(1.5),
                BoxSpec::new(),
                || {},
            );
            let preview_col = preview.clone();
            let title = label.clone();
            let mut text = Modifier::empty().weight(1.0);
            if let Some(open) = open_reply.clone() {
                text = text
                    .test_tag("composer-reply-source")
                    .content_description("Show original message")
                    .clickable(move |_: Point| open.call());
            }
            Column(
                text,
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                move || {
                    TextWithOptions(
                        title.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::BOLD, palette.accent_text),
                        single_line_options(),
                    );
                    TextWithOptions(
                        preview_col.clone(),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            if let Some(replace) = replace_media.clone() {
                PillButton(
                    "Replace media".to_owned(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty().test_tag("edit-banner-replace-media"),
                    move || replace.call(),
                );
            }
            let close = Rc::clone(&dismiss);
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::round(
                    Color::from_rgba_u8(0, 0, 0, 0),
                    palette.text_secondary,
                    30.0,
                ),
                Modifier::empty().test_tag("dismiss-composer-mode"),
                move || close(),
            );
        },
    );
}

#[composable]
fn RecordingBar(
    chat_id: ChatId,
    recording: RecordingSlice,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let owner = vm
        .get()
        .account()
        .collectAsStateWithLifecycle()
        .read(|me| me.as_ref().map(|p| p.user_id));
    let is_bot = vm
        .get()
        .bot_chat()
        .collectAsStateWithLifecycle()
        .read(|state| state.is_bot_chat);
    let delivery = vm.get().delivery_mode().collectAsStateWithLifecycle().get();
    let expiry = vm.get().voice_expiry().collectAsStateWithLifecycle().get();
    let composer = vm.get().composer_mode().collectAsStateWithLifecycle().get();
    let editing = matches!(composer, ComposerMode::Edit { .. });
    let private_option = chat_id.is_other_user(owner)
        && !is_bot
        && !vm.get().is_comment_thread()
        && delivery == SendDeliveryMode::Normal
        && matches!(composer, ComposerMode::Normal);
    let vr = recording.voice_recorder;
    let phase = vr.phase;
    if phase == crangram_client::VoiceRecordingPhase::Recording {
        crate::microphone_control::OnMicrophoneRevoked(move || vm.get().on_pause_voice_recording());
    }
    let locked = vr.locked;
    let total_secs = vr.duration_secs.max(recording.recording_secs);
    let secs = if vr.trimmed_duration_secs > 0 {
        vr.trimmed_duration_secs
    } else {
        total_secs
    };
    let trim_start = vr.trim_start;
    let trim_end = vr.trim_end;
    let level = vr.level.max(recording.recording_level).clamp(0.0, 1.0);
    let progress = vr.preview_progress.clamp(0.0, 1.0);
    let has_audio = vr.has_audio;
    let waveform = Rc::new(vr.waveform);
    let audio_duration = vr.audio_duration;
    let has_cuts = vr.has_cuts;
    let dot_color = match phase {
        crangram_client::VoiceRecordingPhase::Recording => palette.danger_red,
        crangram_client::VoiceRecordingPhase::Paused => palette.warning_amber,
        crangram_client::VoiceRecordingPhase::PreviewPlaying => palette.accent,
        crangram_client::VoiceRecordingPhase::Idle => palette.text_muted,
    };

    Column(
        entering(Modifier::empty(), Entrance::Piece(0))
            .fill_max_width()
            .padding_symmetric(10.0, 6.0)
            .test_tag("voice-recording-bar"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let wf_row = Rc::clone(&waveform);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    PulseDot(dot_color, 10.0);
                    Text(
                        format_duration(secs),
                        Modifier::empty().test_tag("voice-record-duration"),
                        text_style(13.5, FontWeight::BOLD, dot_color),
                    );
                    let wf_canvas = Rc::clone(&wf_row);
                    crate::voice_slider::VoiceSlider(
                        Modifier::empty()
                            .weight(1.0)
                            .height(40.0)
                            .test_tag("voice-record-scrubber")
                            .content_description("Voice preview position"),
                        progress,
                        (0.0, 1.0),
                        cranpose::prelude::SliderSpec::new().enabled(
                            has_audio && phase != crangram_client::VoiceRecordingPhase::Recording,
                        ),
                        move |fraction| vm.get().on_seek_voice_recording_preview(fraction),
                        move |progress| {
                            let wf = Rc::clone(&wf_canvas);
                            Canvas(Modifier::empty().fill_max_size(), move |scope| {
                                let size = scope.size();
                                if wf.is_empty()
                                    || phase == crangram_client::VoiceRecordingPhase::Recording
                                {
                                    let bar_h = 8.0_f32.min(size.height);
                                    let top = (size.height - bar_h) * 0.5;
                                    let radii = CornerRadii::uniform(bar_h * 0.5);
                                    scope.draw_round_rect_at(
                                        Rect::from_origin_size(
                                            Point::new(0.0, top),
                                            Size::new(size.width, bar_h),
                                        ),
                                        Brush::solid(palette.surface),
                                        radii,
                                    );
                                    let w = size.width * level;
                                    if w > 0.0 {
                                        scope.draw_round_rect_at(
                                            Rect::from_origin_size(
                                                Point::new(0.0, top),
                                                Size::new(w, bar_h),
                                            ),
                                            Brush::solid(palette.danger_red),
                                            radii,
                                        );
                                    }
                                    return;
                                }
                                let count = wf.len();
                                let slot_w = size.width / count as f32;
                                let bar_w = (slot_w * 0.65).max(2.0);
                                let played_until = (progress * count as f32).ceil() as usize;
                                for (idx, &amp) in wf.iter().enumerate() {
                                    let bar_h = (size.height * amp.clamp(0.15, 1.0)).max(3.0);
                                    let x = idx as f32 * slot_w;
                                    let y = (size.height - bar_h) * 0.5;
                                    let fill = if idx < played_until {
                                        palette.accent
                                    } else {
                                        palette.text_muted
                                    };
                                    scope.draw_round_rect_at(
                                        Rect::from_origin_size(
                                            Point::new(x, y),
                                            Size::new(bar_w, bar_h),
                                        ),
                                        Brush::solid(fill),
                                        CornerRadii::uniform(bar_w * 0.5),
                                    );
                                }
                            });
                        },
                    );
                    PillButton(
                        if locked {
                            "Locked".to_owned()
                        } else {
                            "Lock".to_owned()
                        },
                        if locked {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        if locked {
                            palette.accent_text
                        } else {
                            palette.text_secondary
                        },
                        Modifier::empty().test_tag("voice-record-lock-btn"),
                        move || vm.get().on_lock_voice_recording(),
                    );
                },
            );
            if has_audio && phase != crangram_client::VoiceRecordingPhase::Recording {
                crate::voice_trim_controls::VoiceTrimControls(
                    trim_start,
                    trim_end,
                    has_cuts,
                    audio_duration,
                    palette,
                    vm,
                );
            }
            if phase == crangram_client::VoiceRecordingPhase::Paused
                && has_audio
                && !expiry.is_ephemeral()
                && !chat_id.is_secret()
                && !editing
            {
                voice_delivery::VoiceDelivery(
                    delivery,
                    chat_id.is_saved_messages(owner),
                    palette,
                    vm,
                );
            }
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    if phase == crangram_client::VoiceRecordingPhase::Recording {
                        PillButton(
                            "Pause".to_owned(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty().test_tag("voice-record-pause-btn"),
                            move || vm.get().on_pause_voice_recording(),
                        );
                    } else {
                        let resume = rememberMicrophoneControl((chat_id, phase), move || {
                            vm.get().on_resume_voice_recording();
                        });
                        PillButton(
                            resume.label("Resume").to_owned(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty().test_tag("voice-record-resume-btn"),
                            move || resume.press(),
                        );
                        PillButtonEnabled(
                            if phase == crangram_client::VoiceRecordingPhase::PreviewPlaying {
                                "Stop Preview".to_owned()
                            } else {
                                "Preview".to_owned()
                            },
                            palette.accent_soft,
                            palette.accent_text,
                            has_audio,
                            Modifier::empty().test_tag("voice-record-preview-btn"),
                            move || vm.get().on_toggle_voice_recording_preview(),
                        );
                    }
                    if private_option || expiry.is_ephemeral() {
                        crate::ephemeral_media_view::EphemeralVoiceTogglePill(
                            expiry,
                            palette,
                            Callback::new(move || vm.get().on_toggle_ephemeral_voice_mode()),
                        );
                    }
                    PillButton(
                        "Discard".to_owned(),
                        palette.danger_soft,
                        palette.danger_red,
                        Modifier::empty().test_tag("voice-record-discard-btn"),
                        move || vm.get().on_cancel_voice_recording(),
                    );
                    crate::icons::AccentIconButtonEnabled(
                        IconKind::Send,
                        IconButtonSpec::round(palette.accent, palette.text_on_accent, 42.0),
                        Modifier::empty()
                            .test_tag("voice-record-send-btn")
                            .content_description(voice_delivery::send_label(delivery, expiry)),
                        !expiry.is_ephemeral() || private_option,
                        move || vm.get().on_stop_and_send_voice_recording(chat_id),
                    );
                },
            );
        },
    );
}

fn extract_first_http_url(msg: &ChatMessage) -> Option<String> {
    for span in &msg.entities {
        if let crangram_client::model::TextStyleKind::Link(ref url) = span.kind
            && let Some(clean) = crangram_client::validate_browser_url(url)
        {
            return Some(clean);
        }
    }
    msg.text.split_whitespace().find_map(|token| {
        let trimmed = token.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | '.' | ';' | '"'));
        crangram_client::validate_browser_url(trimmed)
    })
}
