// Conversation timeline pane with reversed layout, grouping, dividers, popovers, drafts, and composer.

use std::{cell::Cell, collections::BTreeSet, rc::Rc, time::Duration};

use crangram_client::model::{
    ChatId, ChatMessage, ClientCommand, DeliveryState, DialogSummary, SecretChatInfo,
};
use crangram_voip::protocol::CallMedia;
use cranpose::{
    LaunchedEffect, MutableState,
    clipboard_session::clipboard_write_text,
    delay,
    prelude::{
        Alignment, AnimateScroll, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec,
        CornerRadii, FileFilter, FilePickerOptions, HorizontalAlignment, ImeAction, LazyColumn,
        LazyColumnSpec, LazyListScope, LinearArrangement, Modifier, PaddingValues, Point, Rect,
        RoundedCornerShape, Row, RowSpec, Size, Text, TextFieldState, TextWithOptions,
        VerticalAlignment, composable, mutableStateOf, remember, rememberCoroutineScope,
        rememberLazyListState, rememberOpenFileLauncher, unix_time_secs, window_insets,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, Dialog, DialogSpec, FlowRow, FlowSpec},
};

use crate::{
    dialog_list::DialogsSlice,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    message_content::{
        AttachmentContext, AttachmentView, LightboxPhoto, PhotoLightboxDialog, ReactionsStrip,
        RichMessageBody,
    },
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, Dispatch, FocusRef, IdCallback, InputFieldSpec, PillButton,
        StyledTextField, day_bucket, format_date_divider, format_duration, format_ttl,
        single_line_options,
    },
};

const QUICK_REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "🔥", "🎉", "🙏"];
const QUICK_EMOJIS: [&str; 8] = ["😀", "😂", "❤️", "👍", "🔥", "🎉", "🙏", "😎"];
const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp"];
const GROUP_WINDOW_SECS: i32 = 300;
const TYPING_THROTTLE_SECS: i64 = 4;
const HIGHLIGHT_DURATION: Duration = Duration::from_millis(1200);

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ComposerMode {
    Normal,
    Reply { message_id: i64, preview: String },
    Edit { message_id: i64, original: String },
}

#[derive(Clone, PartialEq)]
pub(crate) struct MessagesSlice {
    pub(crate) active_messages: Vec<ChatMessage>,
    pub(crate) active_secret_info: Option<SecretChatInfo>,
    pub(crate) history_loading: bool,
    pub(crate) first_unread_id: Option<i64>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct RecordingSlice {
    pub(crate) recording_voice: bool,
    pub(crate) recording_secs: u32,
    pub(crate) recording_level: f32,
}

#[derive(Clone, PartialEq)]
pub(crate) struct MessagePaneConfig {
    pub(crate) show_back: bool,
    pub(crate) auto_focus_composer: bool,
    pub(crate) max_width_dp: f32,
    pub(crate) on_back: Callback,
    pub(crate) on_open_secret_sheet: Callback,
    pub(crate) dispatch: Dispatch,
}

#[derive(Clone)]
enum TimelineItem {
    LoadOlder,
    DateDivider(String),
    UnreadDivider,
    Message {
        msg_index: usize,
        grouped_with_prev: bool,
        grouped_with_next: bool,
    },
}

fn can_group(prev: &ChatMessage, next: &ChatMessage) -> bool {
    !prev.is_service
        && !next.is_service
        && prev.outgoing == next.outgoing
        && prev.sender_name == next.sender_name
        && day_bucket(prev.date) == day_bucket(next.date)
        && (next.date - prev.date).abs() <= GROUP_WINDOW_SECS
}

fn build_timeline(
    messages: &[ChatMessage],
    first_unread_id: Option<i64>,
    now_unix: i64,
) -> Vec<TimelineItem> {
    if messages.is_empty() {
        return Vec::new();
    }
    let mut items = Vec::with_capacity(messages.len() + 4);
    items.push(TimelineItem::LoadOlder);
    let mut prev_day: Option<i64> = None;
    let mut unread_inserted = false;

    for (idx, msg) in messages.iter().enumerate() {
        let day = day_bucket(msg.date);
        let new_day = prev_day != Some(day);
        if new_day {
            items.push(TimelineItem::DateDivider(format_date_divider(
                msg.date, now_unix,
            )));
            prev_day = Some(day);
        }
        if !unread_inserted && first_unread_id == Some(msg.id) {
            items.push(TimelineItem::UnreadDivider);
            unread_inserted = true;
        }
        let grouped_with_prev = !new_day
            && idx > 0
            && first_unread_id != Some(msg.id)
            && can_group(&messages[idx - 1], msg);
        let grouped_with_next = idx + 1 < messages.len()
            && first_unread_id != Some(messages[idx + 1].id)
            && can_group(msg, &messages[idx + 1]);
        items.push(TimelineItem::Message {
            msg_index: idx,
            grouped_with_prev,
            grouped_with_next,
        });
    }
    items
}

fn find_last_editable_outgoing(messages: &[ChatMessage], is_secret: bool) -> Option<ChatMessage> {
    if is_secret {
        return None;
    }
    messages
        .iter()
        .rev()
        .find(|m| m.outgoing && !m.is_service && !m.text.is_empty())
        .cloned()
}

#[expect(
    clippy::too_many_arguments,
    reason = "conversation pane coordinates split reactive slices, hoisted composer/modal states, palette, and config"
)]
#[composable]
pub(crate) fn MessagePane(
    active_chat_state: MutableState<Option<ChatId>>,
    messages_state: MutableState<MessagesSlice>,
    dialogs_state: MutableState<DialogsSlice>,
    recording_state: MutableState<RecordingSlice>,
    composer_state: TextFieldState,
    composer_mode: MutableState<ComposerMode>,
    selected_msg: MutableState<Option<ChatMessage>>,
    lightbox_photo: MutableState<Option<LightboxPhoto>>,
    modifier: Modifier,
    palette: CrangramPalette,
    config: MessagePaneConfig,
) {
    let Some(chat_id) = active_chat_state.get() else {
        EmptyChatPlaceholder(modifier, palette);
        return;
    };

    let msgs_slice = messages_state.get();
    let dialogs_slice = dialogs_state.get();
    let dialog = dialogs_slice
        .dialogs
        .iter()
        .find(|d| d.id == chat_id)
        .cloned();
    let revealed_spoilers = remember(|| mutableStateOf(BTreeSet::<i64>::new())).with(|s| *s);
    let highlighted_msg = remember(|| mutableStateOf(None::<i64>)).with(|s| *s);
    let show_emojis = remember(|| mutableStateOf(false)).with(|s| *s);
    let show_attach = remember(|| mutableStateOf(false)).with(|s| *s);
    let unseen_below = remember(|| mutableStateOf(0_u32)).with(|s| *s);
    let last_chat = remember(|| mutableStateOf(None::<ChatId>)).with(|s| *s);
    let last_chat_had_draft = remember(|| mutableStateOf(false)).with(|s| *s);
    let last_marked = remember(|| mutableStateOf(None::<(ChatId, i64)>)).with(|s| *s);
    let last_tail_id = remember(|| mutableStateOf(None::<(ChatId, i64)>)).with(|s| *s);
    let last_typing_sent = remember(|| mutableStateOf(None::<(ChatId, i64)>)).with(|s| *s);
    let composer_focus = remember(FocusRef::new).with(Clone::clone);
    let list_state = rememberLazyListState();

    // Save previous chat's draft and load incoming chat's draft on switch so text never leaks.
    let prev_chat = last_chat.get_non_reactive();
    if prev_chat != Some(chat_id) {
        if let Some(old_chat) = prev_chat {
            let old_text = composer_state.text();
            if !old_text.trim().is_empty() || last_chat_had_draft.get_non_reactive() {
                config.dispatch.send(ClientCommand::SaveDraft {
                    chat: old_chat,
                    text: old_text,
                });
            }
        }
        let next_draft = dialog
            .as_ref()
            .and_then(|d| d.draft.clone())
            .unwrap_or_default();
        last_chat_had_draft.set(!next_draft.is_empty());
        composer_state.edit(|buf| {
            buf.clear();
            if !next_draft.is_empty() {
                buf.insert(&next_draft);
                buf.place_cursor_at_end();
            }
        });
        last_chat.set(Some(chat_id));
        selected_msg.set(None);
        lightbox_photo.set(None);
        highlighted_msg.set(None);
        composer_mode.set(ComposerMode::Normal);
        show_attach.set(false);
        show_emojis.set(false);
        unseen_below.set(0);
        last_marked.set(None);
        last_tail_id.set(None);
        list_state.scroll_to_item(0, 0.0);
    }

    let auto_focus = config.auto_focus_composer;
    let cf_launch = composer_focus.clone();
    LaunchedEffect((chat_id, auto_focus), async move |_| {
        if auto_focus {
            cf_launch.request_focus();
        }
    });

    // Clear highlight ring ~1.2s after jumping to a replied message.
    let current_highlight = highlighted_msg.get();
    LaunchedEffect(current_highlight, async move |_| {
        if current_highlight.is_some() {
            delay(HIGHLIGHT_DURATION).await;
            highlighted_msg.set(None);
        }
    });

    let messages = msgs_slice.active_messages;
    let is_group = matches!(chat_id, ChatId::Group(_) | ChatId::Channel(_));
    let is_secret = chat_id.is_secret();
    let secret_info = msgs_slice.active_secret_info;
    let history_loading = msgs_slice.history_loading;
    let first_unread_id = msgs_slice.first_unread_id;
    let unread_count = dialog.as_ref().map_or(0, |d| d.unread_count);
    let max_msg_id = messages.last().map_or(0, |m| m.id);
    let tail_outgoing = messages.last().is_some_and(|m| m.outgoing);

    // Track new messages arriving while scrolled up vs near bottom.
    LaunchedEffect((chat_id, max_msg_id), async move |_| {
        if max_msg_id <= 0 {
            return;
        }
        let prev = last_tail_id.get_non_reactive();
        last_tail_id.set(Some((chat_id, max_msg_id)));
        if let Some((prev_chat_id, prev_id)) = prev
            && prev_chat_id == chat_id
            && prev_id != max_msg_id
        {
            if tail_outgoing || list_state.first_visible_item_index_non_reactive() <= 1 {
                list_state.animate_scroll_to_item(0, 0.0);
                unseen_below.set(0);
            } else {
                unseen_below.set(unseen_below.get_non_reactive().saturating_add(1));
            }
        }
    });

    let first_visible = list_state.first_visible_item_index();
    let scrolled_up = first_visible > 0;
    if !scrolled_up && unseen_below.get_non_reactive() > 0 {
        unseen_below.set(0);
    }

    // Mark latest visible messages read when near bottom.
    let d_read = config.dispatch.clone();
    LaunchedEffect(
        (chat_id, max_msg_id, scrolled_up, unread_count),
        async move |_| {
            if max_msg_id <= 0 || scrolled_up {
                return;
            }
            let already = last_marked.get_non_reactive() == Some((chat_id, max_msg_id));
            if unread_count > 0 || !already {
                last_marked.set(Some((chat_id, max_msg_id)));
                d_read.send(ClientCommand::MarkRead {
                    chat: chat_id,
                    max_id: max_msg_id,
                });
            }
        },
    );

    let now_unix = unix_time_secs() as i64;
    let timeline = build_timeline(&messages, first_unread_id, now_unix);
    let total_items = timeline.len();
    let bubble_max_w = (config.max_width_dp * 0.80).clamp(210.0, 520.0);
    let msgs_for_reply = messages.clone();
    let msgs_for_list = messages.clone();
    let messages_for_up = messages;
    let timeline_for_reply = timeline.clone();

    let on_up_empty = Callback::new(move || {
        if let Some(target) = find_last_editable_outgoing(&messages_for_up, is_secret) {
            let orig = target.text;
            composer_state.edit(|buf| {
                buf.clear();
                buf.insert(&orig);
                buf.place_cursor_at_end();
            });
            composer_mode.set(ComposerMode::Edit {
                message_id: target.id,
                original: orig,
            });
        }
    });

    let on_jump_to_reply = IdCallback::new(move |reply_id: i64| {
        if let Some(pos) = timeline_for_reply.iter().position(|item| match item {
            TimelineItem::Message { msg_index, .. } => msgs_for_reply
                .get(*msg_index)
                .is_some_and(|m| m.id == reply_id),
            _ => false,
        }) {
            let rev_idx = timeline_for_reply.len() - 1 - pos;
            list_state.animate_scroll_to_item(rev_idx, 0.0);
            highlighted_msg.set(Some(reply_id));
        }
    });

    let secret_ttl = secret_info.as_ref().map_or(0, |s| s.ttl_seconds);
    let pending_secret = dialog.as_ref().is_some_and(|d| d.pending_secret_request);

    let config_col = config.clone();
    Column(
        modifier.fill_max_height().background(palette.window_bg),
        ColumnSpec::new(),
        move || {
            let cfg = config_col.clone();
            ChatHeader(
                chat_id,
                dialog.clone(),
                secret_info.is_some(),
                secret_ttl,
                palette,
                cfg.show_back,
                cfg.on_back.clone(),
                cfg.on_open_secret_sheet.clone(),
                cfg.dispatch.clone(),
            );
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .height(1.0)
                    .background(palette.divider),
                BoxSpec::new(),
                || {},
            );
            if pending_secret && let ChatId::Secret(secret_id) = chat_id {
                PendingSecretRequestBanner(secret_id, palette, cfg.dispatch.clone());
            }
            let timeline_view = timeline.clone();
            let msgs_box = msgs_for_list.clone();
            let d_list = cfg.dispatch.clone();
            let jump_cb = on_jump_to_reply.clone();
            let fab_badge = unseen_below
                .get()
                .max(if scrolled_up { unread_count } else { 0 });

            Box(
                Modifier::empty().fill_max_width().weight(1.0),
                BoxSpec::new(),
                move || {
                    let tl = timeline_view.clone();
                    let msgs_view = msgs_box.clone();
                    let d_item = d_list.clone();
                    let jump_inner = jump_cb.clone();
                    LazyColumn(
                        Modifier::empty().fill_max_size(),
                        list_state,
                        LazyColumnSpec::new()
                            .reverse_layout(true)
                            .content_padding(PaddingValues::symmetric(12.0, 10.0))
                            .vertical_arrangement(LinearArrangement::SpacedBy(0.0)),
                        move |scope| {
                            scope.items(total_items, move |rev_idx| {
                                let item = tl[total_items - 1 - rev_idx].clone();
                                match item {
                                    TimelineItem::LoadOlder => {
                                        LoadOlderRow(history_loading, palette, d_item.clone());
                                    }
                                    TimelineItem::DateDivider(label) => {
                                        CenteredPillDivider(
                                            label,
                                            palette.sidebar_bg,
                                            palette.text_secondary,
                                        );
                                    }
                                    TimelineItem::UnreadDivider => {
                                        UnreadDividerRow(palette);
                                    }
                                    TimelineItem::Message {
                                        msg_index,
                                        grouped_with_prev,
                                        grouped_with_next,
                                    } => {
                                        let Some(msg) = msgs_view.get(msg_index).cloned() else {
                                            return;
                                        };
                                        let top_gap = if grouped_with_prev { 2.0 } else { 8.0 };
                                        let is_highlighted = highlighted_msg.get() == Some(msg.id);
                                        let jump_msg = jump_inner.clone();
                                        let d_msg = d_item.clone();
                                        Box(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .padding_each(0.0, top_gap, 0.0, 0.0),
                                            BoxSpec::new(),
                                            move || {
                                                MessageItemRow(
                                                    MessageRowData {
                                                        chat_id,
                                                        msg: msg.clone(),
                                                        is_group,
                                                        grouped_with_prev,
                                                        grouped_with_next,
                                                        highlighted: is_highlighted,
                                                        bubble_max_w,
                                                    },
                                                    selected_msg,
                                                    revealed_spoilers,
                                                    lightbox_photo,
                                                    jump_msg.clone(),
                                                    palette,
                                                    d_msg.clone(),
                                                );
                                            },
                                        );
                                    }
                                }
                            });
                        },
                    );
                    if scrolled_up {
                        ScrollToBottomFab(fab_badge, palette, move || {
                            list_state.animate_scroll_to_item(0, 0.0);
                            unseen_below.set(0);
                        });
                    }
                },
            );
            ComposerArea(
                chat_id,
                composer_state,
                composer_mode,
                composer_focus.clone(),
                on_up_empty.clone(),
                show_emojis,
                show_attach,
                last_typing_sent,
                recording_state,
                palette,
                cfg.dispatch,
            );
        },
    );

    if let Some(msg) = selected_msg.get() {
        MessageActionsDialog(
            chat_id,
            msg,
            is_secret,
            selected_msg,
            composer_mode,
            composer_state,
            palette,
            config.dispatch.clone(),
        );
    }

    if let Some(photo) = lightbox_photo.get() {
        PhotoLightboxDialog(
            photo,
            palette,
            Callback::new(move || lightbox_photo.set(None)),
            config.dispatch,
        );
    }
}

#[composable]
fn LoadOlderRow(loading: bool, palette: CrangramPalette, dispatch: Dispatch) {
    Box(
        Modifier::empty().fill_max_width().padding_vertical(6.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if loading {
                Row(
                    Modifier::empty()
                        .background(palette.sidebar_bg)
                        .rounded_corners(12.0)
                        .padding_symmetric(14.0, 7.0),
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
                            text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    },
                );
            } else {
                let d = dispatch.clone();
                PillButton(
                    "Load older messages".to_string(),
                    palette.surface,
                    palette.text_secondary,
                    Modifier::empty(),
                    move || d.send(ClientCommand::LoadOlderHistory),
                );
            }
        },
    );
}

#[composable]
fn CenteredPillDivider(label: String, bg: Color, fg: Color) {
    Box(
        Modifier::empty().fill_max_width().padding_vertical(8.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let label_box = label.clone();
            Box(
                Modifier::empty()
                    .background(bg)
                    .rounded_corners(12.0)
                    .padding_symmetric(12.0, 4.0),
                BoxSpec::new(),
                move || {
                    Text(
                        label_box.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::SEMI_BOLD, fg),
                    );
                },
            );
        },
    );
}

#[composable]
fn UnreadDividerRow(palette: CrangramPalette) {
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_vertical(8.0)
            .background(palette.accent_soft)
            .rounded_corners(8.0)
            .padding_symmetric(12.0, 5.0),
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
}

#[composable]
fn ScrollToBottomFab(badge: u32, palette: CrangramPalette, on_click: impl Fn() + 'static) {
    let click = Rc::new(on_click);
    Box(
        Modifier::empty()
            .align(Alignment::BOTTOM_END)
            .padding_each(0.0, 0.0, 14.0, 14.0)
            .size_points(48.0, 54.0),
        BoxSpec::new().content_alignment(Alignment::BOTTOM_CENTER),
        move || {
            let c = Rc::clone(&click);
            Box(
                Modifier::empty()
                    .size_points(44.0, 44.0)
                    .background(palette.sidebar_bg)
                    .rounded_corners(22.0)
                    .border(
                        1.0,
                        Brush::solid(palette.divider),
                        RoundedCornerShape::uniform(22.0),
                    )
                    .clickable(move |_: Point| c()),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    VectorIcon(IconKind::ArrowDown, palette.text_primary, 20.0);
                },
            );
            if badge > 0 {
                Box(
                    Modifier::empty()
                        .align(Alignment::TOP_CENTER)
                        .background(palette.accent)
                        .rounded_corners(10.0)
                        .padding_symmetric(6.0, 1.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            badge.to_string(),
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
fn PendingSecretRequestBanner(secret_id: i32, palette: CrangramPalette, dispatch: Dispatch) {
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
            let d1 = dispatch.clone();
            PillButton(
                "Decline".to_string(),
                palette.surface_elevated,
                palette.danger_red,
                Modifier::empty(),
                move || d1.send(ClientCommand::DiscardSecretChat { chat_id: secret_id }),
            );
            let d2 = dispatch.clone();
            PillButton(
                "Accept".to_string(),
                palette.secret_green,
                palette.text_on_accent,
                Modifier::empty(),
                move || d2.send(ClientCommand::AcceptSecretChat { chat_id: secret_id }),
            );
        },
    );
}

#[composable]
fn EmptyChatPlaceholder(modifier: Modifier, palette: CrangramPalette) {
    Box(
        modifier.fill_max_height().background(palette.window_bg),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Box(
                Modifier::empty()
                    .background(palette.sidebar_bg)
                    .rounded_corners(16.0)
                    .padding_symmetric(20.0, 10.0),
                BoxSpec::new(),
                move || {
                    Text(
                        "Select a chat to start messaging",
                        Modifier::empty(),
                        text_style(14.0, FontWeight::MEDIUM, palette.text_secondary),
                    );
                },
            );
        },
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "header displays chat summary, secret TTL badge, and dispatches navigation, call, and secret sheet actions"
)]
#[composable]
fn ChatHeader(
    chat_id: ChatId,
    dialog: Option<DialogSummary>,
    has_secret_info: bool,
    secret_ttl: i32,
    palette: CrangramPalette,
    show_back: bool,
    on_back: Callback,
    on_open_secret_sheet: Callback,
    dispatch: Dispatch,
) {
    let is_secret = chat_id.is_secret();
    let header_bg = if is_secret {
        palette.secret_soft
    } else {
        palette.sidebar_bg
    };
    let title = dialog
        .as_ref()
        .map_or_else(|| "Conversation".to_string(), |d| d.title.clone());
    let typing = dialog.as_ref().and_then(|d| d.activity_label.clone());
    let subtitle = typing
        .clone()
        .or_else(|| dialog.as_ref().and_then(|d| d.secret_status.clone()))
        .unwrap_or_else(|| {
            if is_secret {
                "End-to-end encrypted".to_string()
            } else if dialog.as_ref().is_some_and(|d| d.online) {
                "online".to_string()
            } else {
                "cloud chat".to_string()
            }
        });
    let subtitle_color = if typing.is_some() {
        palette.accent_text
    } else if is_secret {
        palette.secret_text
    } else {
        palette.text_secondary
    };
    let avatar_color = dialog.as_ref().map_or(5, |d| d.avatar_color);
    let avatar_bytes = dialog.as_ref().and_then(|d| d.avatar_bytes.clone());
    let online = dialog.as_ref().is_some_and(|d| d.online);
    let supports_calls = dialog.as_ref().is_some_and(|d| d.supports_calls);
    let peer_hash = dialog.as_ref().map_or(0, |d| d.access_hash);
    let peer_name_call = title.clone();

    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.sidebar_bg)
            .background(header_bg)
            .padding_symmetric(8.0, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if show_back {
                let b = on_back.clone();
                VectorIconButton(
                    IconKind::Back,
                    IconButtonSpec::round(palette.surface, palette.text_primary, 36.0),
                    move || b.call(),
                );
            }
            Avatar(
                title.clone(),
                AvatarSpec {
                    color_index: avatar_color,
                    size: 38.0,
                    online,
                    is_secret,
                    ring_color: palette.sidebar_bg,
                    cache_key: Some(format!("avatar-chat-{}", chat_id.stable_key())),
                    image_bytes: avatar_bytes.clone(),
                },
                palette,
            );
            let title_col = title.clone();
            let sub_col = subtitle.clone();
            Column(
                Modifier::empty().weight(1.0).padding_horizontal(2.0),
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
                                text_style(15.0, FontWeight::BOLD, palette.text_primary),
                                single_line_options(),
                            );
                            if is_secret && secret_ttl > 0 {
                                Row(
                                    Modifier::empty()
                                        .background(palette.surface_elevated)
                                        .rounded_corners(8.0)
                                        .padding_symmetric(6.0, 2.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(3.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        VectorIcon(IconKind::Flame, palette.warning_amber, 10.0);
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
                    TextWithOptions(
                        sub_col.clone(),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::MEDIUM, subtitle_color),
                        single_line_options(),
                    );
                },
            );
            if supports_calls && let ChatId::User(uid) = chat_id {
                let d_audio = dispatch.clone();
                let name_a = peer_name_call.clone();
                VectorIconButton(
                    IconKind::Phone,
                    IconButtonSpec::round(palette.surface, palette.accent_text, 36.0),
                    move || {
                        d_audio.send(ClientCommand::StartCall {
                            user_id: uid,
                            access_hash: peer_hash,
                            peer_name: name_a.clone(),
                            media: CallMedia::Audio,
                        });
                    },
                );
                let d_video = dispatch.clone();
                let name_v = peer_name_call.clone();
                VectorIconButton(
                    IconKind::Video,
                    IconButtonSpec::round(palette.surface, palette.accent_text, 36.0),
                    move || {
                        d_video.send(ClientCommand::StartCall {
                            user_id: uid,
                            access_hash: peer_hash,
                            peer_name: name_v.clone(),
                            media: CallMedia::Video,
                        });
                    },
                );
            }
            if has_secret_info || is_secret {
                let open_sheet = on_open_secret_sheet.clone();
                VectorIconButton(
                    IconKind::Shield,
                    IconButtonSpec::round(palette.secret_soft, palette.secret_text, 36.0),
                    move || open_sheet.call(),
                );
            }
        },
    );
}

#[derive(Clone, PartialEq)]
struct MessageRowData {
    chat_id: ChatId,
    msg: ChatMessage,
    is_group: bool,
    grouped_with_prev: bool,
    grouped_with_next: bool,
    highlighted: bool,
    bubble_max_w: f32,
}

#[composable]
fn MessageItemRow(
    data: MessageRowData,
    selected_msg: MutableState<Option<ChatMessage>>,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    lightbox_photo: MutableState<Option<LightboxPhoto>>,
    on_jump_to_reply: IdCallback,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    if data.msg.is_service {
        CenteredPillDivider(data.msg.text, palette.sidebar_bg, palette.text_secondary);
        return;
    }

    let outgoing = data.msg.outgoing;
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
    let alignment = if outgoing {
        LinearArrangement::End
    } else {
        LinearArrangement::Start
    };
    let delivery_icon = match data.msg.delivery {
        DeliveryState::Pending => IconKind::Clock,
        DeliveryState::Sent => IconKind::Check,
        DeliveryState::Read => IconKind::DoubleCheck,
        DeliveryState::Failed => IconKind::Alert,
    };
    let delivery_color = if data.msg.delivery == DeliveryState::Failed {
        palette.danger_red
    } else {
        meta_color
    };
    let bubble_shape = if outgoing {
        let tr = if data.grouped_with_prev { 4.0 } else { 16.0 };
        let br = if data.grouped_with_next { 4.0 } else { 4.0 };
        RoundedCornerShape::new(16.0, tr, br, 16.0)
    } else {
        let tl = if data.grouped_with_prev { 4.0 } else { 16.0 };
        let bl = if data.grouped_with_next { 4.0 } else { 4.0 };
        RoundedCornerShape::new(tl, 16.0, 16.0, bl)
    };
    let bubble_max_w = data.bubble_max_w;
    let chat_id = data.chat_id;
    let is_group = data.is_group;
    let grouped_with_prev = data.grouped_with_prev;
    let highlighted = data.highlighted;
    let msg_for_action = data.msg.clone();

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(alignment),
        move || {
            let msg_outer = data.msg.clone();
            let msg_tap = msg_for_action.clone();
            let d_outer = dispatch.clone();
            let jump = on_jump_to_reply.clone();

            Column(
                Modifier::empty().width_in(64.0, bubble_max_w),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(3.0))
                    .horizontal_alignment(if outgoing {
                        HorizontalAlignment::End
                    } else {
                        HorizontalAlignment::Start
                    }),
                move || {
                    let msg_body = msg_outer.clone();
                    let d_body = d_outer.clone();
                    let jump_reply = jump.clone();
                    let tap_msg = msg_tap.clone();
                    let mut bubble_mod = Modifier::empty()
                        .background(bubble_bg)
                        .rounded_corner_shape(bubble_shape);
                    if highlighted {
                        bubble_mod =
                            bubble_mod.border(2.0, Brush::solid(palette.accent), bubble_shape);
                    }
                    Column(
                        bubble_mod
                            .clickable(move |_: Point| {
                                selected_msg.set(Some(tap_msg.clone()));
                            })
                            .padding_symmetric(12.0, 7.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                        move || {
                            if !outgoing
                                && is_group
                                && !grouped_with_prev
                                && !msg_body.sender_name.is_empty()
                            {
                                Text(
                                    msg_body.sender_name.clone(),
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::BOLD, palette.accent_text),
                                );
                            }
                            if let Some(fwd) = &msg_body.forwarded_from {
                                Text(
                                    format!("Forwarded from {fwd}"),
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }
                            if let Some(reply) = msg_body.reply_preview.clone() {
                                let reply_id = msg_body.reply_to_id;
                                let j = jump_reply.clone();
                                let mut reply_mod = Modifier::empty()
                                    .background(palette.code_bg)
                                    .rounded_corners(6.0);
                                if let Some(target_id) = reply_id {
                                    reply_mod =
                                        reply_mod.clickable(move |_: Point| j.call(target_id));
                                }
                                Row(
                                    reply_mod.padding_symmetric(8.0, 4.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        Box(
                                            Modifier::empty()
                                                .size_points(2.5, 20.0)
                                                .background(palette.accent)
                                                .rounded_corners(1.5),
                                            BoxSpec::new(),
                                            || {},
                                        );
                                        TextWithOptions(
                                            reply.clone(),
                                            Modifier::empty(),
                                            text_style(
                                                12.0,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                            single_line_options(),
                                        );
                                    },
                                );
                            }
                            if let Some(attachment) = msg_body.attachment.clone() {
                                AttachmentView(
                                    AttachmentContext {
                                        chat: chat_id,
                                        message_id: msg_id,
                                        outgoing,
                                        max_width: bubble_max_w,
                                        lightbox: lightbox_photo,
                                    },
                                    attachment,
                                    palette,
                                    d_body.clone(),
                                );
                            }
                            if !msg_body.text.is_empty() {
                                RichMessageBody(
                                    msg_id,
                                    msg_body.text.clone(),
                                    msg_body.entities.clone(),
                                    revealed_spoilers,
                                    palette,
                                );
                            }
                            let meta_time = msg_body.time_label.clone();
                            let meta_edited = msg_body.edited;
                            let meta_ttl = msg_body.ttl_remaining_secs;
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    if let Some(rem) = meta_ttl {
                                        Row(
                                            Modifier::empty(),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(2.0),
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
                                                    format!("{rem}s"),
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
                                    if meta_edited {
                                        Text(
                                            "edited",
                                            Modifier::empty(),
                                            text_style(10.5, FontWeight::NORMAL, meta_color),
                                        );
                                    }
                                    Text(
                                        meta_time.clone(),
                                        Modifier::empty(),
                                        text_style(10.5, FontWeight::NORMAL, meta_color),
                                    );
                                    if outgoing {
                                        VectorIcon(delivery_icon, delivery_color, 12.0);
                                    }
                                },
                            );
                        },
                    );
                    if !msg_outer.reactions.is_empty() {
                        ReactionsStrip(
                            chat_id,
                            msg_id,
                            msg_outer.reactions.clone(),
                            palette,
                            d_outer.clone(),
                        );
                    }
                },
            );
        },
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "message action dialog binds selected message actions to composer state, clipboard, and dispatch"
)]
#[composable]
fn MessageActionsDialog(
    chat_id: ChatId,
    msg: ChatMessage,
    is_secret: bool,
    selected_msg: MutableState<Option<ChatMessage>>,
    composer_mode: MutableState<ComposerMode>,
    composer_state: TextFieldState,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    let msg_id = msg.id;
    let text_copy = msg.text.clone();
    let preview_reply = if msg.text.is_empty() {
        "Attachment".to_string()
    } else {
        msg.text.chars().take(48).collect()
    };
    let outgoing = msg.outgoing;

    Dialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| selected_msg.set(None),
        move || {
            let tc = text_copy.clone();
            let pr = preview_reply.clone();
            let d = dispatch.clone();
            Column(
                Modifier::empty()
                    .width_in(260.0, 360.0)
                    .background(palette.sidebar_bg)
                    .rounded_corners(16.0)
                    .border(
                        1.0,
                        Brush::solid(palette.divider),
                        RoundedCornerShape::uniform(16.0),
                    )
                    .padding(14.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    let d_react = d.clone();
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(8.0)
                            .cross_axis_spacing(8.0),
                        move || {
                            for emoji in QUICK_REACTIONS {
                                let d_e = d_react.clone();
                                Box(
                                    Modifier::empty()
                                        .size_points(42.0, 42.0)
                                        .background(palette.surface)
                                        .rounded_corners(21.0)
                                        .clickable(move |_: Point| {
                                            d_e.send(ClientCommand::ToggleReaction {
                                                chat: chat_id,
                                                message_id: msg_id,
                                                emoji: emoji.to_string(),
                                            });
                                            selected_msg.set(None);
                                        }),
                                    BoxSpec::new().content_alignment(Alignment::CENTER),
                                    move || {
                                        Text(
                                            emoji,
                                            Modifier::empty(),
                                            text_style(
                                                20.0,
                                                FontWeight::NORMAL,
                                                palette.text_primary,
                                            ),
                                        );
                                    },
                                );
                            }
                        },
                    );
                    let pr_inner = pr.clone();
                    let tc_inner = tc.clone();
                    let d_act = d.clone();
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(8.0)
                            .cross_axis_spacing(8.0),
                        move || {
                            let pr_click = pr_inner.clone();
                            ActionChip(
                                IconKind::Reply,
                                "Reply",
                                palette.text_primary,
                                palette,
                                move || {
                                    composer_mode.set(ComposerMode::Reply {
                                        message_id: msg_id,
                                        preview: pr_click.clone(),
                                    });
                                    selected_msg.set(None);
                                },
                            );
                            if !tc_inner.is_empty() {
                                let tc_copy = tc_inner.clone();
                                ActionChip(
                                    IconKind::Copy,
                                    "Copy",
                                    palette.text_secondary,
                                    palette,
                                    move || {
                                        clipboard_write_text(&tc_copy);
                                        selected_msg.set(None);
                                    },
                                );
                            }
                            if outgoing && !is_secret && !tc_inner.is_empty() {
                                let orig = tc_inner.clone();
                                ActionChip(
                                    IconKind::Edit,
                                    "Edit",
                                    palette.accent_text,
                                    palette,
                                    move || {
                                        composer_state.edit(|buf| {
                                            buf.clear();
                                            buf.insert(&orig);
                                            buf.place_cursor_at_end();
                                        });
                                        composer_mode.set(ComposerMode::Edit {
                                            message_id: msg_id,
                                            original: orig.clone(),
                                        });
                                        selected_msg.set(None);
                                    },
                                );
                            }
                            let d_del = d_act.clone();
                            ActionChip(
                                IconKind::Trash,
                                "Delete",
                                palette.danger_red,
                                palette,
                                move || {
                                    d_del.send(ClientCommand::DeleteMessage {
                                        chat: chat_id,
                                        message_id: msg_id,
                                    });
                                    selected_msg.set(None);
                                },
                            );
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn ActionChip(
    icon: IconKind,
    label: &'static str,
    fg: Color,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let click = Rc::new(on_click);
    Row(
        Modifier::empty()
            .height_in(40.0, f32::INFINITY)
            .background(palette.surface)
            .rounded_corners(10.0)
            .clickable(move |_: Point| click())
            .padding_symmetric(12.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(icon, fg, 15.0);
            Text(
                label,
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, fg),
            );
        },
    );
}

fn attach_picked_file(
    picked: cranpose::prelude::LauncherResult<Option<cranpose::prelude::ContentHandle>>,
    target: ChatId,
    default_name: &'static str,
    default_mime: &'static str,
    scope: &cranpose::CoroutineScope,
    dispatch: &Dispatch,
) {
    let Ok(Some(handle)) = picked else {
        return;
    };
    let d = dispatch.clone();
    let meta = handle.metadata();
    scope.launch(async move {
        match handle.read_all().await {
            Ok(bytes) => {
                d.send(ClientCommand::SendAttachment {
                    chat: target,
                    file_name: if meta.name.is_empty() {
                        default_name.to_string()
                    } else {
                        meta.name
                    },
                    mime_type: meta.mime_type.unwrap_or_else(|| default_mime.to_string()),
                    bytes,
                    caption: String::new(),
                });
            }
            Err(err) => log::warn!("failed to read picked attachment: {err}"),
        }
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "composer coordinates input field, focus/up callbacks, reply/edit mode, drawers, recording slice, and dispatch"
)]
#[composable]
fn ComposerArea(
    chat_id: ChatId,
    composer_state: TextFieldState,
    composer_mode: MutableState<ComposerMode>,
    composer_focus: FocusRef,
    on_up_empty: Callback,
    show_emojis: MutableState<bool>,
    show_attach: MutableState<bool>,
    last_typing_sent: MutableState<Option<(ChatId, i64)>>,
    recording_state: MutableState<RecordingSlice>,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    TypingIndicatorEffect(chat_id, composer_state, last_typing_sent, dispatch.clone());
    let scope = rememberCoroutineScope();
    let active_chat = remember(|| Rc::new(Cell::new(chat_id))).with(Rc::clone);
    active_chat.set(chat_id);
    let d_file = dispatch.clone();
    let scope_file = scope.clone();
    let chat_for_file = Rc::clone(&active_chat);
    let open_file = rememberOpenFileLauncher("crangram.attach-file", move |picked| {
        attach_picked_file(
            picked,
            chat_for_file.get(),
            "attachment",
            "application/octet-stream",
            &scope_file,
            &d_file,
        );
    });

    let d_img = dispatch.clone();
    let scope_img = scope;
    let chat_for_img = active_chat;
    let open_photo = rememberOpenFileLauncher("crangram.attach-photo", move |picked| {
        attach_picked_file(
            picked,
            chat_for_img.get(),
            "photo.jpg",
            "image/jpeg",
            &scope_img,
            &d_img,
        );
    });

    let insets = window_insets();
    let bottom_pad = insets.safe_area.bottom.max(insets.ime.bottom);

    let d_send_cb = dispatch.clone();
    let send_cb = Callback::new(move || {
        let text = composer_state.text().trim().to_string();
        if text.is_empty() {
            return;
        }
        match composer_mode.get_non_reactive() {
            ComposerMode::Edit { message_id, .. } => {
                d_send_cb.send(ClientCommand::EditMessage {
                    chat: chat_id,
                    message_id,
                    text,
                });
            }
            ComposerMode::Reply { message_id, .. } => {
                d_send_cb.send(ClientCommand::SendText {
                    chat: chat_id,
                    text,
                    reply_to_id: Some(message_id),
                });
            }
            ComposerMode::Normal => {
                d_send_cb.send(ClientCommand::SendText {
                    chat: chat_id,
                    text,
                    reply_to_id: None,
                });
            }
        }
        composer_state.edit(|buf| buf.clear());
        composer_mode.set(ComposerMode::Normal);
    });

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.sidebar_bg)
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
            match composer_mode.get() {
                ComposerMode::Normal => {}
                ComposerMode::Reply { preview, .. } => {
                    ModeBanner("Replying", preview, palette, move || {
                        composer_mode.set(ComposerMode::Normal);
                    });
                }
                ComposerMode::Edit { original, .. } => {
                    ModeBanner("Editing", original, palette, move || {
                        composer_mode.set(ComposerMode::Normal);
                        composer_state.edit(|buf| buf.clear());
                    });
                }
            }
            if show_attach.get() {
                let of = open_file.clone();
                let op = open_photo.clone();
                FlowRow(
                    Modifier::empty()
                        .fill_max_width()
                        .padding_symmetric(12.0, 6.0),
                    FlowSpec::new()
                        .main_axis_spacing(8.0)
                        .cross_axis_spacing(8.0),
                    move || {
                        let op_click = op.clone();
                        ActionChip(
                            IconKind::Photo,
                            "Photo",
                            palette.text_primary,
                            palette,
                            move || {
                                show_attach.set(false);
                                op_click.launch(
                                    FilePickerOptions::default()
                                        .with_title("Choose photo")
                                        .with_filter(FileFilter::new("Images", IMAGE_EXTENSIONS)),
                                );
                            },
                        );
                        let of_click = of.clone();
                        ActionChip(
                            IconKind::Document,
                            "File",
                            palette.text_primary,
                            palette,
                            move || {
                                show_attach.set(false);
                                of_click
                                    .launch(FilePickerOptions::default().with_title("Choose file"));
                            },
                        );
                    },
                );
            }
            if show_emojis.get() {
                FlowRow(
                    Modifier::empty()
                        .fill_max_width()
                        .padding_symmetric(12.0, 6.0),
                    FlowSpec::new()
                        .main_axis_spacing(8.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        for glyph in QUICK_EMOJIS {
                            Box(
                                Modifier::empty()
                                    .size_points(38.0, 38.0)
                                    .background(palette.surface)
                                    .rounded_corners(10.0)
                                    .clickable(move |_: Point| {
                                        composer_state.edit(|buf| buf.insert(glyph));
                                    }),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    Text(
                                        glyph,
                                        Modifier::empty(),
                                        text_style(20.0, FontWeight::NORMAL, palette.text_primary),
                                    );
                                },
                            );
                        }
                    },
                );
            }
            ComposerInputOrRecordingSlot(
                chat_id,
                composer_state,
                composer_focus.clone(),
                on_up_empty.clone(),
                send_cb.clone(),
                show_emojis,
                show_attach,
                recording_state,
                palette,
                dispatch.clone(),
            );
        },
    );
}

// Isolated so typing keystrokes only recompose this effect, never MessagePane or LazyColumn.
#[composable]
fn TypingIndicatorEffect(
    chat_id: ChatId,
    composer_state: TextFieldState,
    last_typing_sent: MutableState<Option<(ChatId, i64)>>,
    dispatch: Dispatch,
) {
    let text = composer_state.text();
    LaunchedEffect((chat_id, text.clone()), async move |_| {
        if text.trim().is_empty() {
            return;
        }
        let now = unix_time_secs() as i64;
        let should_send = match last_typing_sent.get_non_reactive() {
            Some((prev_c, prev_t)) if prev_c == chat_id => now - prev_t >= TYPING_THROTTLE_SECS,
            _ => true,
        };
        if should_send {
            last_typing_sent.set(Some((chat_id, now)));
            dispatch.send(ClientCommand::SendTyping(chat_id));
        }
    });
}

// Isolated so 33ms recording mic-meter ticks only recompose this bar, never MessagePane or LazyColumn.
#[expect(
    clippy::too_many_arguments,
    reason = "switches between recording meter and message input row using split recording state"
)]
#[composable]
fn ComposerInputOrRecordingSlot(
    chat_id: ChatId,
    composer_state: TextFieldState,
    composer_focus: FocusRef,
    on_up_empty: Callback,
    send_cb: Callback,
    show_emojis: MutableState<bool>,
    show_attach: MutableState<bool>,
    recording_state: MutableState<RecordingSlice>,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    let rec = recording_state.get();
    if rec.recording_voice {
        RecordingBar(
            chat_id,
            rec.recording_secs,
            rec.recording_level,
            palette,
            dispatch,
        );
        return;
    }

    let has_text = !composer_state.with_text(|t| t.trim().is_empty());
    let d_row = dispatch;
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(6.0, 6.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIconButton(
                IconKind::Attach,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 36.0),
                move || show_attach.set(!show_attach.get()),
            );
            StyledTextField(
                composer_state,
                InputFieldSpec::multiline("Message…", 5)
                    .with_ime_action(ImeAction::Send)
                    .with_submit(send_cb.clone())
                    .with_up_when_empty(on_up_empty.clone())
                    .with_focus(composer_focus.clone()),
                Modifier::empty().weight(1.0),
                palette,
            );
            VectorIconButton(
                IconKind::Emoji,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 36.0),
                move || show_emojis.set(!show_emojis.get()),
            );
            if has_text {
                let sc = send_cb.clone();
                VectorIconButton(
                    IconKind::Send,
                    IconButtonSpec::round(palette.accent, palette.text_on_accent, 38.0),
                    move || sc.call(),
                );
            } else {
                let d_mic = d_row.clone();
                VectorIconButton(
                    IconKind::Mic,
                    IconButtonSpec::round(palette.surface, palette.accent_text, 38.0),
                    move || {
                        d_mic.send(ClientCommand::StartVoiceRecording);
                    },
                );
            }
        },
    );
}

#[composable]
fn ModeBanner(
    label: &'static str,
    preview: String,
    palette: CrangramPalette,
    on_dismiss: impl Fn() + 'static,
) {
    let dismiss = Rc::new(on_dismiss);
    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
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
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                move || {
                    Text(
                        label,
                        Modifier::empty(),
                        text_style(11.5, FontWeight::BOLD, palette.accent_text),
                    );
                    TextWithOptions(
                        preview_col.clone(),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            let close = Rc::clone(&dismiss);
            VectorIconButton(
                IconKind::Close,
                IconButtonSpec::compact(
                    Color::from_rgba_u8(0, 0, 0, 0),
                    palette.text_secondary,
                    30.0,
                ),
                move || close(),
            );
        },
    );
}

#[composable]
fn RecordingBar(
    chat_id: ChatId,
    recording_secs: u32,
    recording_level: f32,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    let level = recording_level.clamp(0.0, 1.0);
    Row(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty()
                    .size_points(10.0, 10.0)
                    .background(palette.danger_red)
                    .rounded_corners(5.0),
                BoxSpec::new(),
                || {},
            );
            Text(
                format_duration(recording_secs),
                Modifier::empty(),
                text_style(13.5, FontWeight::BOLD, palette.danger_red),
            );
            Canvas(Modifier::empty().weight(1.0).height(8.0), move |scope| {
                let size = scope.size();
                let radii = CornerRadii::uniform(size.height * 0.5);
                scope.draw_round_rect(Brush::solid(palette.surface), radii);
                let w = size.width * level;
                if w > 0.0 {
                    scope.draw_round_rect_at(
                        Rect::from_origin_size(
                            Point { x: 0.0, y: 0.0 },
                            Size {
                                width: w,
                                height: size.height,
                            },
                        ),
                        Brush::solid(palette.danger_red),
                        radii,
                    );
                }
            });
            let d_cancel = dispatch.clone();
            PillButton(
                "Cancel".to_string(),
                palette.surface,
                palette.text_secondary,
                Modifier::empty(),
                move || d_cancel.send(ClientCommand::CancelVoiceRecording),
            );
            let d_send = dispatch.clone();
            VectorIconButton(
                IconKind::Send,
                IconButtonSpec::round(palette.accent, palette.text_on_accent, 38.0),
                move || d_send.send(ClientCommand::StopAndSendVoiceRecording { chat: chat_id }),
            );
        },
    );
}
