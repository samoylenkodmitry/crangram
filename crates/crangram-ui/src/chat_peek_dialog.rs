//! Read-only scrollable chat preview modal opened from the chat list without marking messages
//! read (`README.md:198`).

use std::sync::Arc;

use crangram_client::{
    ChatMessage, ChatPeekState, DialogSummary, MessageAttachment, TextSpan, TextStyleKind,
    updates::message_preview,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Color, Column, ColumnSpec, HorizontalAlignment, LinearArrangement,
        Modifier, Row, RowSpec, ScrollState, Text, TextWithOptions, VerticalAlignment, composable,
        remember,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::DialogListViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, GlassHairline, PillButton,
        glass_modal_modifier, single_line_options,
    },
};

fn mask_text_spoilers(text: &str, entities: &[TextSpan]) -> String {
    let mut masked = String::with_capacity(text.len());
    for (idx, ch) in text.char_indices() {
        let end = idx + ch.len_utf8();
        let hidden = !ch.is_whitespace()
            && entities.iter().any(|span| {
                matches!(span.kind, TextStyleKind::Spoiler) && span.start < end && span.end > idx
            });
        masked.push(if hidden { '•' } else { ch });
    }
    masked
}

fn preview_body(msg: &ChatMessage) -> String {
    if !msg.text.trim().is_empty() {
        return mask_text_spoilers(&msg.text, &msg.entities)
            .trim()
            .to_owned();
    }
    match &msg.attachment {
        Some(MessageAttachment::Photo { spoiler: true, .. }) => return "Hidden photo".to_owned(),
        Some(MessageAttachment::Video { spoiler: true, .. }) => return "Hidden video".to_owned(),
        _ => {}
    }
    let summary = message_preview(msg);
    if summary.is_empty() {
        "Message".to_owned()
    } else {
        summary
    }
}

#[composable]
pub(crate) fn ChatPeekDialog(
    peek: Arc<ChatPeekState>,
    dialog: Option<DialogSummary>,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let chat_id = peek.chat;
    let title = dialog
        .as_ref()
        .map_or_else(|| "Chat Preview".to_owned(), |d| d.title.clone());
    let unread = dialog.as_ref().map_or(0, |d| d.unread_count);
    let avatar_color = dialog.as_ref().map_or(0, |d| d.avatar_color);
    let avatar_bytes = dialog.as_ref().and_then(|d| d.avatar_bytes.clone());
    let is_secret = dialog
        .as_ref()
        .map_or_else(|| chat_id.is_secret(), |d| d.is_secret);
    let subtitle = if unread > 0 {
        format!("{unread} unread · preview won't mark read")
    } else {
        "Read-only preview · won't mark read".to_owned()
    };

    let dismiss = Callback::new(move || vm.get().on_peek_chat(None));
    crate::list_actions::ActionDialog(dismiss.clone(), move |place| {
        let peek = Arc::clone(&peek);
        let title = title.clone();
        let subtitle = subtitle.clone();
        let avatar_bytes = avatar_bytes.clone();
        let dismiss = dismiss.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let title_hdr = title.clone();
            let sub_hdr = subtitle.clone();
            let avatar_hdr = avatar_bytes.clone();
            let close_hdr = dismiss.clone();
            let close_open = dismiss.clone();
            let close_read = dismiss.clone();
            let peek_list = Arc::clone(&peek);

            Column(
                glass_modal_modifier(
                    place.padding(12.0).width_in(300.0, 460.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(300.0, 560.0)
                .padding(14.0)
                .test_tag("chat-peek-modal"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    let title_row = title_hdr.clone();
                    let sub_row = sub_hdr.clone();
                    let avatar_row = avatar_hdr.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Avatar(
                                title_row.clone(),
                                AvatarSpec {
                                    color_index: avatar_color,
                                    size: 38.0,
                                    online: false,
                                    is_secret,
                                    ring_color: palette.surface,
                                    cache_key: Some(format!(
                                        "avatar-peek-{}",
                                        chat_id.stable_key()
                                    )),
                                    image_bytes: avatar_row.clone(),
                                },
                                palette,
                            );
                            let t = title_row.clone();
                            let s = sub_row.clone();
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                move || {
                                    TextWithOptions(
                                        t.clone(),
                                        Modifier::empty(),
                                        text_style(15.0, FontWeight::BOLD, palette.text_primary),
                                        single_line_options(),
                                    );
                                    let s_row = s.clone();
                                    Row(
                                        Modifier::empty(),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                4.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            VectorIcon(IconKind::Eye, palette.accent_text, 12.0);
                                            TextWithOptions(
                                                s_row.clone(),
                                                Modifier::empty(),
                                                text_style(
                                                    11.5,
                                                    FontWeight::MEDIUM,
                                                    palette.accent_text,
                                                ),
                                                single_line_options(),
                                            );
                                        },
                                    );
                                },
                            );
                            let c = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    30.0,
                                ),
                                Modifier::empty().test_tag("chat-peek-close"),
                                move || c.call(),
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    let list_peek = Arc::clone(&peek_list);
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let state = Arc::clone(&list_peek);
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 2.0, 12.0, 2.0)
                                    .test_tag("chat-peek-messages"),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    if state.loading && state.messages.is_empty() {
                                        Text(
                                            "Loading recent messages…",
                                            Modifier::empty().padding_symmetric(6.0, 12.0),
                                            text_style(
                                                13.0,
                                                FontWeight::NORMAL,
                                                palette.text_muted,
                                            ),
                                        );
                                    } else if let Some(err) = state.error.as_deref()
                                        && state.messages.is_empty()
                                    {
                                        Text(
                                            err.to_owned(),
                                            Modifier::empty().padding_symmetric(6.0, 12.0),
                                            text_style(
                                                13.0,
                                                FontWeight::MEDIUM,
                                                palette.danger_red,
                                            ),
                                        );
                                    } else if state.messages.is_empty() {
                                        Text(
                                            "No messages to preview yet.",
                                            Modifier::empty().padding_symmetric(6.0, 12.0),
                                            text_style(
                                                13.0,
                                                FontWeight::NORMAL,
                                                palette.text_muted,
                                            ),
                                        );
                                    } else {
                                        for msg in state.messages.iter().rev().take(30).rev() {
                                            PeekBubble(msg, palette);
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

                    GlassHairline(palette, 0.0, 0.0);
                    let c_open = close_open.clone();
                    let c_read = close_read.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            if unread > 0 {
                                let cr = c_read.clone();
                                PillButton(
                                    "Mark as read".to_owned(),
                                    palette.surface,
                                    palette.text_primary,
                                    Modifier::empty().test_tag("chat-peek-mark-read"),
                                    move || {
                                        vm.get().on_mark_read(chat_id);
                                        cr.call();
                                    },
                                );
                            }
                            Box(Modifier::empty().weight(1.0), BoxSpec::new(), || {});
                            let co = c_open.clone();
                            PillButton(
                                "Open chat".to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                Modifier::empty().test_tag("chat-peek-open"),
                                move || {
                                    co.call();
                                    vm.get().on_open_chat(chat_id);
                                },
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn PeekBubble(msg: &ChatMessage, palette: CrangramPalette) {
    let msg_id = msg.id;
    let outgoing = msg.outgoing;
    let sender = msg.sender_name.clone();
    let body = preview_body(msg);
    let time = msg.time_label.clone();
    let bg = if outgoing {
        Color(palette.accent.0, palette.accent.1, palette.accent.2, 0.22)
    } else {
        palette.surface
    };
    let align = if outgoing {
        HorizontalAlignment::End
    } else {
        HorizontalAlignment::Start
    };
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().horizontal_alignment(align),
        move || {
            let sender_inner = sender.clone();
            let body_inner = body.clone();
            let time_inner = time.clone();
            Column(
                Modifier::empty()
                    .width_in(120.0, 340.0)
                    .background(bg)
                    .rounded_corners(14.0)
                    .padding_symmetric(10.0, 7.0)
                    .test_tag(format!("chat-peek-msg-{msg_id}")),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    if !outgoing && !sender_inner.is_empty() {
                        TextWithOptions(
                            sender_inner.clone(),
                            Modifier::empty(),
                            text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                            single_line_options(),
                        );
                    }
                    Text(
                        body_inner.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::NORMAL, palette.text_primary),
                    );
                    if !time_inner.is_empty() {
                        Text(
                            time_inner.clone(),
                            Modifier::empty(),
                            text_style(10.5, FontWeight::NORMAL, palette.text_muted),
                        );
                    }
                },
            );
        },
    );
}
