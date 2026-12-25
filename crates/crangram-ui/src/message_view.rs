// Conversation timeline pane with header controls, bubbles, reactions, attachments, and composer.

use std::{cell::Cell, collections::BTreeSet, rc::Rc};

use crangram_client::model::{
    AppSnapshot, ChatId, ChatMessage, ClientCommand, DeliveryState, DialogSummary,
};
use crangram_voip::protocol::CallMedia;
use cranpose::{
    MutableState,
    clipboard_session::clipboard_write_text,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, FileFilter,
        FilePickerOptions, HorizontalAlignment, LazyColumn, LazyColumnSpec, LazyListScope,
        LinearArrangement, Modifier, PaddingValues, Point, Rect, RoundedCornerShape, Row, RowSpec,
        Size, Text, TextFieldState, TextWithOptions, VerticalAlignment, composable, mutableStateOf,
        remember, rememberCoroutineScope, rememberLazyListState, rememberOpenFileLauncher,
    },
    text::FontWeight,
};

use crate::{
    message_content::{AttachmentView, ReactionsStrip, RichMessageBody},
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, Dispatch, IconChip, InputFieldSpec, PillButton,
        StyledTextField, format_duration, single_line_options,
    },
};

const QUICK_REACTIONS: [&str; 4] = ["👍", "❤️", "😂", "🔥"];
const QUICK_EMOJIS: [&str; 8] = ["😀", "😂", "❤️", "👍", "🔥", "🎉", "🙏", "😎"];
const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp"];

#[derive(Clone, PartialEq, Eq)]
enum ComposerMode {
    Normal,
    Reply { message_id: i64, preview: String },
    Edit { message_id: i64, original: String },
}

#[derive(Clone, PartialEq)]
pub(crate) struct MessagePaneConfig {
    pub(crate) show_back: bool,
    pub(crate) on_back: Callback,
    pub(crate) on_open_secret_sheet: Callback,
    pub(crate) dispatch: Dispatch,
}

#[composable]
pub(crate) fn MessagePane(
    snapshot: AppSnapshot,
    modifier: Modifier,
    palette: CrangramPalette,
    config: MessagePaneConfig,
) {
    let Some(chat_id) = snapshot.active_chat else {
        EmptyChatPlaceholder(modifier, palette);
        return;
    };
    let dialog = snapshot.dialogs.iter().find(|d| d.id == chat_id).cloned();
    let selected_msg = remember(|| mutableStateOf(None::<i64>)).with(|s| *s);
    let revealed_spoilers = remember(|| mutableStateOf(BTreeSet::<i64>::new())).with(|s| *s);
    let composer_mode = remember(|| mutableStateOf(ComposerMode::Normal)).with(|s| *s);
    let composer_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let show_emojis = remember(|| mutableStateOf(false)).with(|s| *s);
    let show_attach = remember(|| mutableStateOf(false)).with(|s| *s);
    let last_chat = remember(|| mutableStateOf(Some(chat_id))).with(|s| *s);
    if last_chat.get() != Some(chat_id) {
        last_chat.set(Some(chat_id));
        selected_msg.set(None);
        composer_mode.set(ComposerMode::Normal);
        show_attach.set(false);
        show_emojis.set(false);
    }

    let list_state = rememberLazyListState();
    let messages = snapshot.active_messages;
    let is_group = matches!(chat_id, ChatId::Group(_) | ChatId::Channel(_));
    let is_secret = chat_id.is_secret();
    let secret_info = snapshot.active_secret_info;
    let recording_voice = snapshot.recording_voice;
    let recording_secs = snapshot.recording_secs;
    let recording_level = snapshot.recording_level;

    Column(
        modifier.fill_max_height().background(palette.window_bg),
        ColumnSpec::new(),
        move || {
            let cfg = config.clone();
            ChatHeader(
                chat_id,
                dialog.clone(),
                secret_info.is_some(),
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
            let msgs = messages.clone();
            let d_list = cfg.dispatch.clone();
            LazyColumn(
                Modifier::empty().fill_max_width().weight(1.0),
                list_state,
                LazyColumnSpec::new()
                    .content_padding(PaddingValues::symmetric(14.0, 10.0))
                    .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                move |scope| {
                    if !msgs.is_empty() {
                        let d_older = d_list.clone();
                        scope.item(move || {
                            let d_btn = d_older.clone();
                            Box(
                                Modifier::empty().fill_max_width().padding_vertical(4.0),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    let d = d_btn.clone();
                                    PillButton(
                                        "Load older messages".to_string(),
                                        palette.surface,
                                        palette.text_secondary,
                                        Modifier::empty(),
                                        move || d.send(ClientCommand::LoadOlderHistory),
                                    );
                                },
                            );
                        });
                    }
                    let count = msgs.len();
                    scope.items(count, move |idx| {
                        let msg = msgs[idx].clone();
                        let expanded = selected_msg.get() == Some(msg.id);
                        MessageItemRow(
                            chat_id,
                            msg,
                            is_group,
                            is_secret,
                            expanded,
                            selected_msg,
                            revealed_spoilers,
                            composer_mode,
                            composer_state,
                            palette,
                            d_list.clone(),
                        );
                    });
                },
            );
            ComposerArea(
                chat_id,
                composer_state,
                composer_mode,
                show_emojis,
                show_attach,
                recording_voice,
                recording_secs,
                recording_level,
                palette,
                cfg.dispatch,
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
    reason = "header displays chat summary and dispatches navigation, call, secret sheet, and refresh actions"
)]
#[composable]
fn ChatHeader(
    chat_id: ChatId,
    dialog: Option<DialogSummary>,
    has_secret_info: bool,
    palette: CrangramPalette,
    show_back: bool,
    on_back: Callback,
    on_open_secret_sheet: Callback,
    dispatch: Dispatch,
) {
    let title = dialog
        .as_ref()
        .map_or_else(|| "Conversation".to_string(), |d| d.title.clone());
    let subtitle = dialog
        .as_ref()
        .and_then(|d| d.activity_label.clone().or_else(|| d.secret_status.clone()))
        .unwrap_or_else(|| {
            if chat_id.is_secret() {
                "End-to-end encrypted".to_string()
            } else if dialog.as_ref().is_some_and(|d| d.online) {
                "online".to_string()
            } else {
                "cloud chat".to_string()
            }
        });
    let avatar_color = dialog.as_ref().map_or(5, |d| d.avatar_color);
    let online = dialog.as_ref().is_some_and(|d| d.online);
    let supports_calls = dialog.as_ref().is_some_and(|d| d.supports_calls);
    let peer_hash = dialog.as_ref().map_or(0, |d| d.access_hash);
    let peer_name_call = title.clone();

    Row(
        Modifier::empty()
            .fill_max_width()
            .background(palette.sidebar_bg)
            .padding_symmetric(12.0, 9.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if show_back {
                let b = on_back.clone();
                IconChip(
                    "←".to_string(),
                    palette.surface,
                    palette.text_primary,
                    34.0,
                    move || b.call(),
                );
            }
            Avatar(
                title.clone(),
                AvatarSpec {
                    color_index: avatar_color,
                    size: 38.0,
                    online,
                    is_secret: chat_id.is_secret(),
                },
                palette,
            );
            let title_col = title.clone();
            let sub_col = subtitle.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(1.0)),
                move || {
                    TextWithOptions(
                        title_col.clone(),
                        Modifier::empty(),
                        text_style(15.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        sub_col.clone(),
                        Modifier::empty(),
                        text_style(
                            12.0,
                            FontWeight::NORMAL,
                            if chat_id.is_secret() {
                                palette.secret_green
                            } else {
                                palette.text_secondary
                            },
                        ),
                        single_line_options(),
                    );
                },
            );
            if supports_calls && let ChatId::User(uid) = chat_id {
                let d_audio = dispatch.clone();
                let name_a = peer_name_call.clone();
                IconChip(
                    "📞".to_string(),
                    palette.surface,
                    palette.accent,
                    34.0,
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
                IconChip(
                    "📹".to_string(),
                    palette.surface,
                    palette.accent,
                    34.0,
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
            if has_secret_info || chat_id.is_secret() {
                let open_sheet = on_open_secret_sheet.clone();
                IconChip(
                    "🛡".to_string(),
                    palette.secret_soft,
                    palette.secret_green,
                    34.0,
                    move || open_sheet.call(),
                );
            }
            let d_refresh = dispatch.clone();
            IconChip(
                "↻".to_string(),
                palette.surface,
                palette.text_secondary,
                34.0,
                move || d_refresh.send(ClientCommand::RefreshDialogs),
            );
        },
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "message item binds chat context, expansion state, spoiler reveal set, composer hooks, and dispatch"
)]
#[composable]
fn MessageItemRow(
    chat_id: ChatId,
    msg: ChatMessage,
    is_group: bool,
    is_secret: bool,
    expanded: bool,
    selected_msg: MutableState<Option<i64>>,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    composer_mode: MutableState<ComposerMode>,
    composer_state: TextFieldState,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    if msg.is_service {
        let notice = msg.text;
        Box(
            Modifier::empty().fill_max_width().padding_vertical(4.0),
            BoxSpec::new().content_alignment(Alignment::CENTER),
            move || {
                let notice_inner = notice.clone();
                Box(
                    Modifier::empty()
                        .background(palette.sidebar_bg)
                        .rounded_corners(12.0)
                        .padding_symmetric(12.0, 4.0),
                    BoxSpec::new(),
                    move || {
                        Text(
                            notice_inner.clone(),
                            Modifier::empty(),
                            text_style(12.0, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    },
                );
            },
        );
        return;
    }

    let outgoing = msg.outgoing;
    let msg_id = msg.id;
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
    let delivery_glyph = match msg.delivery {
        DeliveryState::Pending => "◷",
        DeliveryState::Sent => "✓",
        DeliveryState::Read => "✓✓",
        DeliveryState::Failed => "!",
    };
    let delivery_color = if msg.delivery == DeliveryState::Failed {
        palette.danger_red
    } else {
        meta_color
    };

    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(alignment),
        move || {
            let msg_outer = msg.clone();
            let d_outer = dispatch.clone();
            Column(
                Modifier::empty().width_in(64.0, 520.0),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(4.0))
                    .horizontal_alignment(if outgoing {
                        HorizontalAlignment::End
                    } else {
                        HorizontalAlignment::Start
                    }),
                move || {
                    let msg_body = msg_outer.clone();
                    let d_body = d_outer.clone();
                    Column(
                        Modifier::empty()
                            .background(bubble_bg)
                            .rounded_corners(14.0)
                            .clickable(move |_: Point| {
                                selected_msg.set(if expanded { None } else { Some(msg_id) });
                            })
                            .padding_symmetric(12.0, 8.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
                        move || {
                            if !outgoing && is_group && !msg_body.sender_name.is_empty() {
                                Text(
                                    msg_body.sender_name.clone(),
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::BOLD, palette.accent),
                                );
                            }
                            if let Some(fwd) = &msg_body.forwarded_from {
                                Text(
                                    format!("Forwarded from {fwd}"),
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::MEDIUM, palette.accent),
                                );
                            }
                            if let Some(reply) = msg_body.reply_preview.clone() {
                                Row(
                                    Modifier::empty()
                                        .background(palette.code_bg)
                                        .rounded_corners(6.0)
                                        .padding_symmetric(8.0, 4.0),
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
                                    chat_id,
                                    msg_id,
                                    attachment,
                                    outgoing,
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
                                        Text(
                                            format!("🔥 {rem}s"),
                                            Modifier::empty(),
                                            text_style(
                                                10.5,
                                                FontWeight::SEMI_BOLD,
                                                palette.warning_amber,
                                            ),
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
                                        Text(
                                            delivery_glyph,
                                            Modifier::empty(),
                                            text_style(11.0, FontWeight::BOLD, delivery_color),
                                        );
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
                    if expanded {
                        QuickActionBar(
                            chat_id,
                            msg_outer.clone(),
                            is_secret,
                            selected_msg,
                            composer_mode,
                            composer_state,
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
    reason = "action bar binds message actions to reply/edit composer state, clipboard, and dispatch"
)]
#[composable]
fn QuickActionBar(
    chat_id: ChatId,
    msg: ChatMessage,
    is_secret: bool,
    selected_msg: MutableState<Option<i64>>,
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
    Row(
        Modifier::empty()
            .background(palette.sidebar_bg)
            .rounded_corners(12.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(12.0),
            )
            .padding_symmetric(8.0, 5.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            for emoji in QUICK_REACTIONS {
                let d = dispatch.clone();
                Text(
                    emoji,
                    Modifier::empty()
                        .clickable(move |_: Point| {
                            d.send(ClientCommand::ToggleReaction {
                                chat: chat_id,
                                message_id: msg_id,
                                emoji: emoji.to_string(),
                            });
                            selected_msg.set(None);
                        })
                        .padding_horizontal(2.0),
                    text_style(14.5, FontWeight::NORMAL, palette.text_primary),
                );
            }
            let pr = preview_reply.clone();
            ActionChip("Reply", palette.text_primary, palette, move || {
                composer_mode.set(ComposerMode::Reply {
                    message_id: msg_id,
                    preview: pr.clone(),
                });
                selected_msg.set(None);
            });
            if !text_copy.is_empty() {
                let tc = text_copy.clone();
                ActionChip("Copy", palette.text_secondary, palette, move || {
                    clipboard_write_text(&tc);
                    selected_msg.set(None);
                });
            }
            if msg.outgoing && !is_secret && !text_copy.is_empty() {
                let orig = text_copy.clone();
                ActionChip("Edit", palette.accent, palette, move || {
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
                });
            }
            let d_del = dispatch.clone();
            ActionChip("Delete", palette.danger_red, palette, move || {
                d_del.send(ClientCommand::DeleteMessage {
                    chat: chat_id,
                    message_id: msg_id,
                });
                selected_msg.set(None);
            });
        },
    );
}

#[composable]
fn ActionChip(
    label: &'static str,
    fg: Color,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let click = Rc::new(on_click);
    Text(
        label,
        Modifier::empty()
            .background(palette.surface)
            .rounded_corners(8.0)
            .clickable(move |_: Point| click())
            .padding_symmetric(7.0, 3.0),
        text_style(11.5, FontWeight::SEMI_BOLD, fg),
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
    reason = "composer coordinates input field, reply/edit mode, emoji/attach drawers, recording meter, and dispatch"
)]
#[composable]
fn ComposerArea(
    chat_id: ChatId,
    composer_state: TextFieldState,
    composer_mode: MutableState<ComposerMode>,
    show_emojis: MutableState<bool>,
    show_attach: MutableState<bool>,
    recording_voice: bool,
    recording_secs: u32,
    recording_level: f32,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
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

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.sidebar_bg),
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
            if show_attach.get() && !recording_voice {
                let of = open_file.clone();
                let op = open_photo.clone();
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .padding_symmetric(12.0, 6.0),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        let op_click = op.clone();
                        PillButton(
                            "🖼 Photo".to_string(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty(),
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
                        PillButton(
                            "📄 File".to_string(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty(),
                            move || {
                                show_attach.set(false);
                                of_click
                                    .launch(FilePickerOptions::default().with_title("Choose file"));
                            },
                        );
                    },
                );
            }
            if show_emojis.get() && !recording_voice {
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .padding_symmetric(12.0, 6.0),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(10.0)),
                    move || {
                        for glyph in QUICK_EMOJIS {
                            Text(
                                glyph,
                                Modifier::empty()
                                    .clickable(move |_: Point| {
                                        composer_state.edit(|buf| buf.insert(glyph));
                                    })
                                    .padding(2.0),
                                text_style(20.0, FontWeight::NORMAL, palette.text_primary),
                            );
                        }
                    },
                );
            }
            if recording_voice {
                RecordingBar(
                    chat_id,
                    recording_secs,
                    recording_level,
                    palette,
                    dispatch.clone(),
                );
            } else {
                let has_text = !composer_state.with_text(|t| t.trim().is_empty());
                let d_row = dispatch.clone();
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .padding_symmetric(10.0, 8.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        IconChip(
                            "📎".to_string(),
                            palette.surface,
                            palette.text_secondary,
                            36.0,
                            move || show_attach.set(!show_attach.get()),
                        );
                        StyledTextField(
                            composer_state,
                            InputFieldSpec::multiline("Message…", 5),
                            Modifier::empty().weight(1.0),
                            palette,
                        );
                        IconChip(
                            "😊".to_string(),
                            palette.surface,
                            palette.text_secondary,
                            36.0,
                            move || show_emojis.set(!show_emojis.get()),
                        );
                        let d_send = d_row.clone();
                        if has_text {
                            IconChip(
                                "➤".to_string(),
                                palette.accent,
                                palette.text_on_accent,
                                38.0,
                                move || {
                                    let text = composer_state.text().trim().to_string();
                                    if text.is_empty() {
                                        return;
                                    }
                                    match composer_mode.get() {
                                        ComposerMode::Edit { message_id, .. } => {
                                            d_send.send(ClientCommand::EditMessage {
                                                chat: chat_id,
                                                message_id,
                                                text,
                                            });
                                        }
                                        ComposerMode::Reply { message_id, .. } => {
                                            d_send.send(ClientCommand::SendText {
                                                chat: chat_id,
                                                text,
                                                reply_to_id: Some(message_id),
                                            });
                                        }
                                        ComposerMode::Normal => {
                                            d_send.send(ClientCommand::SendText {
                                                chat: chat_id,
                                                text,
                                                reply_to_id: None,
                                            });
                                        }
                                    }
                                    composer_state.edit(|buf| buf.clear());
                                    composer_mode.set(ComposerMode::Normal);
                                },
                            );
                        } else {
                            IconChip(
                                "🎤".to_string(),
                                palette.surface,
                                palette.accent,
                                38.0,
                                move || {
                                    d_send.send(ClientCommand::StartVoiceRecording);
                                },
                            );
                        }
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
                        text_style(11.5, FontWeight::BOLD, palette.accent),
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
            IconChip(
                "×".to_string(),
                Color::from_rgba_u8(0, 0, 0, 0),
                palette.text_secondary,
                26.0,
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
            .padding_symmetric(12.0, 9.0),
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
                scope.draw_rect(Brush::solid(palette.surface));
                let w = size.width * level;
                if w > 0.0 {
                    scope.draw_rect_at(
                        Rect::from_origin_size(
                            Point { x: 0.0, y: 0.0 },
                            Size {
                                width: w,
                                height: size.height,
                            },
                        ),
                        Brush::solid(palette.danger_red),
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
            IconChip(
                "➤".to_string(),
                palette.accent,
                palette.text_on_accent,
                38.0,
                move || d_send.send(ClientCommand::StopAndSendVoiceRecording { chat: chat_id }),
            );
        },
    );
}
