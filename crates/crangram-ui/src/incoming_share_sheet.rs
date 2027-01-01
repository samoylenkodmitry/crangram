//! Native OS share-target & "Open With" receiver powered by Cranpose's `rememberIncomingContent`
//! (`README.md:989`).

use coroflow::MainScope;
use crangram_client::{
    AttachmentOptions, ChatId, ClientCommand, DialogSummary, client::DraftTarget,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, CollectEvents, Column, ColumnSpec, IncomingContent,
        IncomingSource, LinearArrangement, Modifier, Point, Row, RowSpec, ScrollState, Text,
        TextFieldState, TextWithOptions, VerticalAlignment, composable, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, rememberCoroutineScope};
use cranpose_services::rememberIncomingContent;

use crate::{
    data::AppServices,
    drop_handler::{DropDispatchGate, send_dropped_items},
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::AttachmentTarget,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec,
        PillButton, StyledTextField, glass_modal_modifier, single_line_options,
    },
};

fn is_plain_text_share(item: &IncomingContent) -> Option<String> {
    if item.name.as_deref().is_some_and(|n| !n.trim().is_empty()) {
        return None;
    }
    let is_text_mime = item.mime_type.as_deref().is_some_and(|mime| {
        mime.eq_ignore_ascii_case("text/plain") || mime.starts_with("text/plain;")
    });
    if !is_text_mime {
        return None;
    }
    match &item.source {
        IncomingSource::Bytes(bytes) => {
            let text = std::str::from_utf8(bytes).ok()?.trim();
            (!text.is_empty()).then(|| text.to_owned())
        }
        IncomingSource::Uri(_) => None,
    }
}

fn share_summary_label(items: &[IncomingContent]) -> String {
    match items {
        [] => String::new(),
        [single] => {
            if let Some(text) = is_plain_text_share(single) {
                let preview: String = text.chars().take(72).collect();
                if text.chars().count() > 72 {
                    format!("Text: \"{preview}…\"")
                } else {
                    format!("Text: \"{preview}\"")
                }
            } else {
                format!("Item: {}", single.display_name())
            }
        }
        many => format!("{} shared items ready to send", many.len()),
    }
}

fn dispatch_shared_items(
    scope: Handle<MainScope>,
    services: Handle<AppServices>,
    chat_id: ChatId,
    items: Vec<IncomingContent>,
) {
    let telegram = services.get().telegram.clone();
    let mut attachments = Vec::new();
    for item in items {
        if let Some(text) = is_plain_text_share(&item) {
            telegram.dispatch(ClientCommand::SendSharedText {
                chat: chat_id,
                text,
            });
        } else {
            attachments.push(item);
        }
    }
    if !attachments.is_empty() {
        let send_tg = telegram.clone();
        send_dropped_items(
            scope,
            chat_id,
            attachments,
            move |chat, name, mime, bytes| {
                send_tg.dispatch(
                    AttachmentTarget::Chat(DraftTarget {
                        chat,
                        topic_id: None,
                    })
                    .send(AttachmentOptions::default(), name, mime, bytes),
                );
            },
        );
    }
    telegram.dispatch(ClientCommand::OpenChat(Some(chat_id)));
}

#[composable]
pub(crate) fn IncomingShareSlot(
    services: Handle<AppServices>,
    drop_gate: Handle<DropDispatchGate>,
    palette: CrangramPalette,
) {
    // Keep the coroutine scope owned by the always-mounted slot so closing the destination
    // picker immediately after picking a peer never cancels in-flight async URI reads.
    let scope = rememberCoroutineScope();
    let queued = rememberMutableStateOf(Vec::<IncomingContent>::new);

    CollectEvents(rememberIncomingContent(), (), move |item| {
        if drop_gate.get().take_incoming_suppressed() {
            return;
        }
        let mut next = queued.get_non_reactive();
        next.push(item);
        queued.set(next);
    });

    let items = queued.get();
    if items.is_empty() {
        return;
    }

    let dialogs = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get();
    let self_id = services
        .get()
        .telegram
        .profile()
        .collectAsStateWithLifecycle()
        .read(|p| p.as_ref().map(|me| ChatId::User(me.user_id)));

    let mut targets: Vec<DialogSummary> = dialogs
        .dialogs
        .iter()
        .filter(|d| d.can_post && !d.pending_secret_request)
        .cloned()
        .collect();
    if let Some(me) = self_id {
        targets.sort_by_key(|d| i32::from(d.id != me));
    }

    IncomingShareDialog(
        scope,
        items,
        targets,
        services,
        palette,
        Callback::new(move || queued.set(Vec::new())),
    );
}

#[composable]
fn IncomingShareDialog(
    scope: Handle<MainScope>,
    items: Vec<IncomingContent>,
    targets: Vec<DialogSummary>,
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let query = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let summary = share_summary_label(&items);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let items = items.clone();
        let targets = targets.clone();
        let summary = summary.clone();
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let filter = query.text().trim().to_ascii_lowercase();
            let filtered: Vec<DialogSummary> = targets
                .iter()
                .filter(|d| {
                    filter.is_empty()
                        || d.title.to_ascii_lowercase().contains(&filter)
                        || d.username
                            .as_deref()
                            .is_some_and(|u| u.to_ascii_lowercase().contains(&filter))
                })
                .cloned()
                .collect();
            let close_hdr = on_close.clone();
            let close_cancel = on_close.clone();
            let close_pick = on_close.clone();
            let items_pick = items.clone();
            let summary_hdr = summary.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(300.0, 440.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(260.0, 560.0)
                .padding(16.0)
                .test_tag("incoming-share-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_btn.clone();
                            Text(
                                "Share to CranGram",
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("incoming-share-close"),
                                move || c.call(),
                            );
                        },
                    );
                    TextWithOptions(
                        summary_hdr.clone(),
                        Modifier::empty().test_tag("incoming-share-summary"),
                        text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                        single_line_options(),
                    );
                    StyledTextField(
                        query,
                        InputFieldSpec::single_line("Search destination chat…"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("incoming-share-search"),
                        palette,
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    let rows = filtered.clone();
                    let items_rows = items_pick.clone();
                    let close_rows = close_pick.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let rows_col = rows.clone();
                            let items_col = items_rows.clone();
                            let close_col = close_rows.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 0.0, 10.0, 0.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                                move || {
                                    if rows_col.is_empty() {
                                        Text(
                                            "No writable chats match your search.",
                                            Modifier::empty().padding_symmetric(6.0, 12.0),
                                            text_style(
                                                13.0,
                                                FontWeight::NORMAL,
                                                palette.text_muted,
                                            ),
                                        );
                                    }
                                    for chat in &rows_col {
                                        let chat_id = chat.id;
                                        let title = chat.title.clone();
                                        let avatar_bytes = chat.avatar_bytes.clone();
                                        let color_idx = chat.avatar_color;
                                        let send_items = items_col.clone();
                                        let done = close_col.clone();
                                        Row(
                                            Modifier::empty()
                                                .fill_max_width()
                                                .background(palette.surface)
                                                .rounded_corners(14.0)
                                                .clickable(move |_: Point| {
                                                    dispatch_shared_items(
                                                        scope,
                                                        services,
                                                        chat_id,
                                                        send_items.clone(),
                                                    );
                                                    done.call();
                                                })
                                                .padding_symmetric(10.0, 8.0)
                                                .test_tag(format!(
                                                    "incoming-share-target-{}",
                                                    chat_id.stable_key()
                                                )),
                                            RowSpec::new()
                                                .horizontal_arrangement(
                                                    LinearArrangement::SpacedBy(10.0),
                                                )
                                                .vertical_alignment(
                                                    VerticalAlignment::CenterVertically,
                                                ),
                                            move || {
                                                Avatar(
                                                    title.clone(),
                                                    AvatarSpec {
                                                        color_index: color_idx,
                                                        size: 36.0,
                                                        online: false,
                                                        is_secret: chat_id.is_secret(),
                                                        ring_color: palette.surface,
                                                        cache_key: Some(format!(
                                                            "avatar-share-{}",
                                                            chat_id.stable_key()
                                                        )),
                                                        image_bytes: avatar_bytes.clone(),
                                                    },
                                                    palette,
                                                );
                                                TextWithOptions(
                                                    title.clone(),
                                                    Modifier::empty().weight(1.0),
                                                    text_style(
                                                        14.0,
                                                        FontWeight::SEMI_BOLD,
                                                        palette.text_primary,
                                                    ),
                                                    single_line_options(),
                                                );
                                            },
                                        );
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
                    let cancel_row = close_cancel.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::End),
                        move || {
                            let cancel = cancel_row.clone();
                            PillButton(
                                "Cancel".to_owned(),
                                palette.surface,
                                palette.text_secondary,
                                Modifier::empty().test_tag("incoming-share-cancel"),
                                move || cancel.call(),
                            );
                        },
                    );
                },
            );
        });
    });
}
