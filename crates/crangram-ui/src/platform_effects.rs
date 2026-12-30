// Cross-platform screen capture privacy, screenshot notifications, OS unread icon badge,
// and incoming OS Share Sheet receiving backed directly by Cranpose's service APIs.

use crangram_client::{AttachmentOptions, client::DraftTarget, model::ClientCommand};
use cranpose::{
    prelude::{
        Alignment, AppBadgeCount, Box, BoxSpec, CollectEvents, Column, ColumnSpec, IncomingContent,
        LazyColumn, LazyColumnSpec, LazyItems, LazyListScope, LinearArrangement, Modifier,
        PaddingValues, Point, ProtectScreenCapture, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment, composable, rememberIncomingContent, rememberLazyListState,
        rememberMutableStateOf, rememberScreenshotEvents,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::{Handle, StateFlowCollect, rememberCoroutineScope};

use crate::{
    data::AppServices,
    drop_handler::send_dropped_items,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    presentation::AttachmentTarget,
    theme::{CrangramPalette, text_style},
    widgets::{
        Avatar, AvatarSpec, GlassHairline, PillButton, glass_modal_modifier, single_line_options,
    },
};

// Keeps platform screen-capture protection (`FLAG_SECURE` / `set_content_protected`),
// OS screenshot notifications (`messages.sendEncryptedService` for secret chats),
// and the OS application icon unread badge synchronized with active Telegram state.
#[composable]
pub(crate) fn AppPrivacyAndBadgeEffects(services: Handle<AppServices>) {
    let active_chat = services
        .get()
        .telegram
        .active_chat()
        .collectAsStateWithLifecycle()
        .get();
    let dialogs_slice = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get();
    let messages_slice = services
        .get()
        .telegram
        .messages()
        .collectAsStateWithLifecycle()
        .get();

    let active_protected = active_chat.is_some_and(|chat| {
        chat.is_secret()
            || messages_slice
                .active_messages
                .iter()
                .any(|msg| msg.protected)
    });
    ProtectScreenCapture(active_protected);

    let total_unread: u32 = dialogs_slice
        .dialogs
        .iter()
        .filter(|dialog| !dialog.muted && dialog.folder_id != 1)
        .fold(0u32, |acc, dialog| {
            let count = if dialog.unread_count > 0 {
                dialog.unread_count
            } else if dialog.unread_mark {
                1
            } else {
                0
            };
            acc.saturating_add(count)
        });
    AppBadgeCount(total_unread);

    CollectEvents(rememberScreenshotEvents(), (), move |_| {
        if let Some(chat) = services.get().telegram.active_chat().value() {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::ReportScreenshot { chat });
        }
    });
}

// Collects OS-level incoming share items ("Share to CranGram" / "Open With") via
// `cranpose_services::rememberIncomingContent` and lets the user pick a destination chat.
#[composable]
pub(crate) fn IncomingShareSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let pending = rememberMutableStateOf(Vec::<IncomingContent>::new);
    let scope = rememberCoroutineScope();

    CollectEvents(rememberIncomingContent(), (), move |item| {
        let mut next = pending.get_non_reactive();
        next.push(item);
        pending.set(next);
    });

    let items = pending.get();
    if items.is_empty() {
        return;
    }

    let dialogs_slice = services
        .get()
        .telegram
        .dialogs()
        .collectAsStateWithLifecycle()
        .get();
    let active_chat = services.get().telegram.active_chat().value();
    let mut writable: Vec<_> = dialogs_slice
        .dialogs
        .iter()
        .filter(|d| d.can_post && !d.pending_secret_request)
        .cloned()
        .collect();
    if let Some(current) = active_chat
        && let Some(pos) = writable.iter().position(|d| d.id == current)
    {
        let top = writable.remove(pos);
        writable.insert(0, top);
    }

    let summary = if items.len() == 1 {
        let name = items[0].display_name();
        if name.is_empty() {
            "1 shared item".to_owned()
        } else {
            format!("Share \"{name}\"")
        }
    } else {
        format!("Share {} items", items.len())
    };
    let list_state = rememberLazyListState();

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| pending.set(Vec::new()),
        move || {
            let summary_text = summary.clone();
            let dialogs_list = writable.clone();
            let share_items = items.clone();
            Box(
                Modifier::empty().fill_max_size().padding(20.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    let summary_inner = summary_text.clone();
                    let dialogs_inner = dialogs_list.clone();
                    let items_inner = share_items.clone();
                    Column(
                        glass_modal_modifier(
                            Modifier::empty()
                                .test_tag("incoming-share-dialog")
                                .width_in(280.0, 400.0)
                                .height_in(200.0, 480.0),
                            22.0,
                            palette,
                        )
                        .padding(16.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let summary_hdr = summary_inner.clone();
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    let summary_row = summary_hdr.clone();
                                    Row(
                                        Modifier::empty().weight(1.0),
                                        RowSpec::new()
                                            .horizontal_arrangement(LinearArrangement::SpacedBy(
                                                8.0,
                                            ))
                                            .vertical_alignment(
                                                VerticalAlignment::CenterVertically,
                                            ),
                                        move || {
                                            VectorIcon(
                                                IconKind::Forward,
                                                palette.accent_text,
                                                18.0,
                                            );
                                            Text(
                                                summary_row.clone(),
                                                Modifier::empty().weight(1.0),
                                                text_style(
                                                    15.0,
                                                    FontWeight::SEMI_BOLD,
                                                    palette.text_primary,
                                                ),
                                            );
                                        },
                                    );
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::compact(
                                            palette.accent_soft,
                                            palette.text_secondary,
                                            30.0,
                                        ),
                                        move || pending.set(Vec::new()),
                                    );
                                },
                            );
                            GlassHairline(palette, 0.0, 0.0);
                            if dialogs_inner.is_empty() {
                                Text(
                                    "No writable chats available yet.",
                                    Modifier::empty().padding_vertical(16.0),
                                    text_style(13.0, FontWeight::NORMAL, palette.text_muted),
                                );
                            } else {
                                let dialogs_for_list = dialogs_inner.clone();
                                let items_for_list = items_inner.clone();
                                LazyColumn(
                                    Modifier::empty().fill_max_width().weight(1.0),
                                    list_state,
                                    LazyColumnSpec::new()
                                        .content_padding(PaddingValues::symmetric(0.0, 4.0)),
                                    move |lazy_scope| {
                                        let list_items = dialogs_for_list.clone();
                                        let key_items = dialogs_for_list.clone();
                                        let payload = items_for_list.clone();
                                        lazy_scope.items(
                                            LazyItems::new(list_items.len())
                                                .key(move |idx| key_items[idx].id.stable_key() as u64)
                                                .content_type(|_| 0),
                                            move |idx| {
                                                let dialog = list_items[idx].clone();
                                                let target_chat = dialog.id;
                                                let title = dialog.title.clone();
                                                let payload_click = payload.clone();
                                                let avatar_color =
                                                    (target_chat.stable_key().unsigned_abs() % 8)
                                                        as u8;
                                                Row(
                                                    Modifier::empty()
                                                        .fill_max_width()
                                                        .test_tag(format!(
                                                            "incoming-share-target-{}",
                                                            target_chat.stable_key()
                                                        ))
                                                        .rounded_corners(12.0)
                                                        .clickable(move |_: Point| {
                                                            let repo =
                                                                services.get().telegram.clone();
                                                            repo.dispatch(ClientCommand::OpenChat(
                                                                Some(target_chat),
                                                            ));
                                                            send_dropped_items(
                                                                scope,
                                                                target_chat,
                                                                payload_click.clone(),
                                                                move |chat, name, mime, bytes| {
                                                                    repo.dispatch(
                                                                        AttachmentTarget::Chat(
                                                                            DraftTarget {
                                                                                chat,
                                                                                topic_id: None,
                                                                            },
                                                                        )
                                                                        .send(
                                                                            AttachmentOptions::default(),
                                                                            name,
                                                                            mime,
                                                                            bytes,
                                                                        ),
                                                                    );
                                                                },
                                                            );
                                                            pending.set(Vec::new());
                                                        })
                                                        .padding_symmetric(8.0, 6.0),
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
                                                                color_index: avatar_color,
                                                                size: 36.0,
                                                                online: dialog.online,
                                                                is_secret: dialog.is_secret,
                                                                ring_color: palette.sidebar_bg,
                                                                cache_key: None,
                                                                image_bytes: dialog
                                                                    .avatar_bytes
                                                                    .clone(),
                                                            },
                                                            palette,
                                                        );
                                                        TextWithOptions(
                                                            title.clone(),
                                                            Modifier::empty().weight(1.0),
                                                            text_style(
                                                                14.0,
                                                                FontWeight::MEDIUM,
                                                                palette.text_primary,
                                                            ),
                                                            single_line_options(),
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                    },
                                );
                            }
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new().horizontal_arrangement(LinearArrangement::End),
                                move || {
                                    PillButton(
                                        "Cancel".to_owned(),
                                        palette.accent_soft,
                                        palette.text_primary,
                                        Modifier::empty(),
                                        move || pending.set(Vec::new()),
                                    );
                                },
                            );
                        },
                    );
                },
            );
        },
    );
}
