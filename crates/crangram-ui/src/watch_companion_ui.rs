//! Apple Watch & Wear OS companion settings modal and standalone compact watch
//! composable backed by Cranpose's `cranpose_services::wearable` API.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use coroflow::{Dispatchers, with_context};
use crangram_client::{
    ChatId, ClientCommand, WATCH_PATH_MARK_READ, WATCH_PATH_REPLY, WATCH_PATH_REQUEST_SYNC,
    WATCH_PATH_SYNC, WatchChatSummary, WatchCompanionState, WatchLinkAvailability, WatchSyncMode,
    WatchSyncPayload, decode_watch_sync, encode_watch_mark_read, encode_watch_reply,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, DisposableEffect, DisposableEffectResult,
        LaunchedEffect, LinearArrangement, Modifier, Point, Row, RowSpec, ScrollState, Text,
        TextFieldState, VerticalAlignment, composable, key, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{DialogSpec, FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, rememberCoroutineScope};
use cranpose_services::{
    WearableEvent, send_wearable_message, set_wearable_receiver, wearable_peers,
};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    watch_companion_effects::refresh_watch_peers_async,
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, StyledTextField,
        glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn WatchCompanionDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    LaunchedEffect((), move |_| async move {
        refresh_watch_peers_async(services).await;
    });

    let state = services
        .get()
        .telegram
        .watch_companion()
        .collectAsStateWithLifecycle()
        .get();
    let new_reply_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let dismiss_bg = on_close.clone();
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let st = Arc::clone(&state);
            let close = on_close.clone();
            LiquidTheme(palette.liquid_theme(), move || {
                let st_col = Arc::clone(&st);
                let close_col = close.clone();
                Box(
                    glass_modal_modifier(
                        Modifier::empty()
                            .test_tag("watch-companion-dialog")
                            .width_in(300.0, 480.0)
                            .height_in(0.0, 640.0),
                        20.0,
                        palette,
                    )
                    .keep_taps()
                    .clip_to_bounds(),
                    BoxSpec::new(),
                    move || {
                        let st_body = Arc::clone(&st_col);
                        let close_hdr = close_col.clone();
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .vertical_scroll(scroll, false)
                                .padding(18.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                            move || {
                                WatchDialogHeader(services, palette, close_hdr.clone());
                                WatchLinkStatusCard(&st_body, services, palette);
                                WatchQuickRepliesSection(
                                    &st_body,
                                    new_reply_field,
                                    services,
                                    palette,
                                );
                                WatchLivePreviewCard(&st_body.latest_snapshot, services, palette);
                            },
                        );
                        CrangramVerticalScrollbar(
                            scroll,
                            palette,
                            Modifier::empty().fill_max_height(),
                        );
                    },
                );
            });
        },
    );
}

#[composable]
fn WatchDialogHeader(services: Handle<AppServices>, palette: CrangramPalette, on_close: Callback) {
    let scope = rememberCoroutineScope();
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                "Watch Companion",
                Modifier::empty(),
                text_style(17.0, FontWeight::BOLD, palette.text_primary),
            );
            let close_btn = on_close.clone();
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    PillButton(
                        "Refresh".into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().test_tag("watch-refresh-btn"),
                        move || {
                            scope.get().launch(async move {
                                refresh_watch_peers_async(services).await;
                            });
                        },
                    );
                    let c = close_btn.clone();
                    VectorIconButton(
                        IconKind::Close,
                        IconButtonSpec::round(palette.surface, palette.text_secondary, 34.0),
                        move || c.call(),
                    );
                },
            );
        },
    );
}

#[composable]
fn WatchLinkStatusCard(
    st: &WatchCompanionState,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let availability_label = match st.availability {
        WatchLinkAvailability::Available => {
            if st.peers.is_empty() {
                "Watch link ready · no paired Apple Watch or Wear OS watch detected."
            } else {
                "Paired watch link active (WatchConnectivity / Wear OS Data Layer)."
            }
        }
        WatchLinkAvailability::Unavailable => {
            "No wearable link on this device. Install CranGram on iOS or Android with a paired watch."
        }
    };
    let peers = st.peers.clone();
    let sync_mode = st.sync_mode;
    let status_msg = st.status_message.clone();
    let err_msg = st.error.clone();
    let last_action = st.last_received_action.clone();

    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0)
            .test_tag("watch-link-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                availability_label,
                Modifier::empty().test_tag("watch-availability-text"),
                text_style(12.5, FontWeight::NORMAL, palette.text_secondary),
            );
            if !peers.is_empty() {
                for peer in &peers {
                    let badge = if peer.has_app {
                        "CranGram installed"
                    } else {
                        "Companion not installed"
                    };
                    let peer_id = peer.id.clone();
                    let label = format!("{} · {badge}", peer.name);
                    key(&peer_id, || {
                        Text(
                            label.clone(),
                            Modifier::empty().test_tag(format!("watch-peer-{peer_id}")),
                            text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                        );
                    });
                }
            }
            if let Some(ref action) = last_action {
                Text(
                    action.clone(),
                    Modifier::empty().test_tag("watch-last-action"),
                    text_style(12.0, FontWeight::MEDIUM, palette.accent_text),
                );
            }
            if let Some(ref msg) = status_msg {
                Text(
                    msg.clone(),
                    Modifier::empty().test_tag("watch-status-msg"),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }
            if let Some(ref err) = err_msg {
                Text(
                    err.clone(),
                    Modifier::empty().test_tag("watch-error-msg"),
                    text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    let next_mode = match sync_mode {
                        WatchSyncMode::Enabled => WatchSyncMode::Disabled,
                        WatchSyncMode::Disabled => WatchSyncMode::Enabled,
                    };
                    let toggle_label = match sync_mode {
                        WatchSyncMode::Enabled => "Auto-Sync: On",
                        WatchSyncMode::Disabled => "Auto-Sync: Off",
                    };
                    PillButton(
                        toggle_label.to_owned(),
                        palette.surface_elevated,
                        palette.text_primary,
                        Modifier::empty().weight(1.0).test_tag("watch-sync-toggle"),
                        move || {
                            services
                                .get()
                                .telegram
                                .dispatch(ClientCommand::SetWatchSyncMode(next_mode));
                        },
                    );
                    PillButton(
                        "Sync Now".to_owned(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty().weight(1.0).test_tag("watch-sync-now-btn"),
                        move || {
                            services
                                .get()
                                .telegram
                                .dispatch(ClientCommand::SyncWatchCompanion);
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn WatchQuickRepliesSection(
    st: &WatchCompanionState,
    new_reply_field: TextFieldState,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let replies = st.quick_replies.clone();
    let replies_for_add = replies.clone();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Text(
                "Quick Replies on Watch",
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            let chips = replies.clone();
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for (idx, item) in chips.iter().enumerate() {
                        let list = chips.clone();
                        let label = format!("{item} ×");
                        key(idx, || {
                            PillButton(
                                label.clone(),
                                palette.surface_elevated,
                                palette.text_primary,
                                Modifier::empty().test_tag(format!("watch-reply-chip-{idx}")),
                                move || {
                                    let mut next = list.clone();
                                    if idx < next.len() {
                                        next.remove(idx);
                                    }
                                    services
                                        .get()
                                        .telegram
                                        .dispatch(ClientCommand::SetWatchQuickReplies(next));
                                },
                            );
                        });
                    }
                },
            );
            let add_list = replies_for_add.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledTextField(
                        new_reply_field,
                        InputFieldSpec::single_line("Add quick reply…"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("watch-reply-add-input"),
                        palette,
                    );
                    let list = add_list.clone();
                    PillButton(
                        "Add".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag("watch-reply-add-btn"),
                        move || {
                            let text = new_reply_field.text().trim().to_owned();
                            if text.is_empty() {
                                return;
                            }
                            let mut next = list.clone();
                            next.push(text);
                            new_reply_field.set_text("");
                            services
                                .get()
                                .telegram
                                .dispatch(ClientCommand::SetWatchQuickReplies(next));
                        },
                    );
                },
            );
        },
    );
}

#[composable]
fn WatchLivePreviewCard(
    snapshot: &WatchSyncPayload,
    services: Handle<AppServices>,
    palette: CrangramPalette,
) {
    let snap = snapshot.clone();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0)
            .test_tag("watch-preview-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                format!(
                    "Watch Preview · {} unread · {} chats",
                    snap.total_unread,
                    snap.chats.len()
                ),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
            );
            WatchCompanionSurface(
                snap.clone(),
                palette,
                WatchReplyCallback::new(move |chat, reply| {
                    services.get().telegram.dispatch(ClientCommand::SendText {
                        chat,
                        text: reply,
                        entities: Vec::new(),
                        reply_to_id: None,
                        quote: None,
                        preview: crangram_client::LinkPreview::Automatic,
                        delivery_mode: crangram_client::SendDeliveryMode::Normal,
                    });
                }),
                WatchMarkReadCallback::new(move |chat, max_id| {
                    services
                        .get()
                        .telegram
                        .dispatch(ClientCommand::MarkRead { chat, max_id });
                }),
                Callback::new(move || {
                    services
                        .get()
                        .telegram
                        .dispatch(ClientCommand::SyncWatchCompanion);
                }),
            );
        },
    );
}

#[derive(Clone)]
struct WatchReplyCallback(Arc<dyn Fn(ChatId, String)>);

impl WatchReplyCallback {
    fn new(f: impl Fn(ChatId, String) + 'static) -> Self {
        Self(Arc::new(f))
    }

    fn call(&self, chat: ChatId, text: String) {
        (self.0)(chat, text);
    }
}

impl PartialEq for WatchReplyCallback {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone)]
struct WatchMarkReadCallback(Arc<dyn Fn(ChatId, i64)>);

impl WatchMarkReadCallback {
    fn new(f: impl Fn(ChatId, i64) + 'static) -> Self {
        Self(Arc::new(f))
    }

    fn call(&self, chat: ChatId, max_id: i64) {
        (self.0)(chat, max_id);
    }
}

impl PartialEq for WatchMarkReadCallback {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Standalone compact watch companion screen for Apple Watch (`watchOS`) and
/// Wear OS devices connected over `cranpose_services::wearable`.
#[composable]
pub fn WatchCompanionApp(initial_snapshot: Option<WatchSyncPayload>) {
    let scope = rememberCoroutineScope();
    let pal = CrangramPalette::dark();
    let snapshot_state = rememberMutableStateOf(|| initial_snapshot.unwrap_or_default());
    let incoming_buf =
        remember(|| Arc::new(Mutex::new(None::<WatchSyncPayload>))).with(|b| Arc::clone(b));
    let incoming_rev = remember(|| Arc::new(AtomicU64::new(0))).with(|r| Arc::clone(r));
    let observed_rev = rememberMutableStateOf(|| 0u64);

    let buf_reg = Arc::clone(&incoming_buf);
    let rev_reg = Arc::clone(&incoming_rev);
    DisposableEffect((), move |_| {
        let buf = Arc::clone(&buf_reg);
        let rev = Arc::clone(&rev_reg);
        set_wearable_receiver(Some(Arc::new(move |event: WearableEvent| {
            if let WearableEvent::Message { path, data, .. } = event
                && path == WATCH_PATH_SYNC
                && let Ok(parsed) = decode_watch_sync(&data)
            {
                if let Ok(mut guard) = buf.lock() {
                    *guard = Some(parsed);
                }
                observed_rev.set(rev.fetch_add(1, Ordering::AcqRel).wrapping_add(1));
            }
        })));
        DisposableEffectResult::new(|| set_wearable_receiver(None))
    });

    let rev_now = observed_rev.get();
    let buf_read = Arc::clone(&incoming_buf);
    LaunchedEffect(rev_now, move |_| async move {
        if let Ok(mut guard) = buf_read.lock()
            && let Some(parsed) = guard.take()
        {
            snapshot_state.set(parsed);
        }
    });

    // Request an initial sync from the paired phone on launch.
    LaunchedEffect((), move |_| async move {
        send_to_paired_phone(WATCH_PATH_REQUEST_SYNC, Vec::new()).await;
    });

    let snap = snapshot_state.get();
    let scope_reply = scope;
    let scope_read = scope;
    let scope_sync = scope;
    LiquidTheme(pal.liquid_theme(), move || {
        let s = snap.clone();
        Column(
            Modifier::empty()
                .fill_max_size()
                .background(pal.window_bg)
                .padding(8.0)
                .test_tag("watch-companion-app"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
            move || {
                WatchCompanionSurface(
                    s.clone(),
                    pal,
                    WatchReplyCallback::new(move |chat, reply| {
                        let bytes = encode_watch_reply(chat, &reply);
                        scope_reply.get().launch(async move {
                            send_to_paired_phone(WATCH_PATH_REPLY, bytes).await;
                        });
                    }),
                    WatchMarkReadCallback::new(move |chat, max_id| {
                        let bytes = encode_watch_mark_read(chat, max_id);
                        scope_read.get().launch(async move {
                            send_to_paired_phone(WATCH_PATH_MARK_READ, bytes).await;
                        });
                    }),
                    Callback::new(move || {
                        scope_sync.get().launch(async move {
                            send_to_paired_phone(WATCH_PATH_REQUEST_SYNC, Vec::new()).await;
                        });
                    }),
                );
            },
        );
    });
}

async fn send_to_paired_phone(path: &'static str, data: Vec<u8>) {
    let _ = with_context(&Dispatchers::default_pool(), async move {
        if let Ok(peers) = wearable_peers() {
            for peer in peers.into_iter().filter(|p| p.has_app) {
                let _ = send_wearable_message(&peer.id, path, &data);
            }
        }
    })
    .await;
}

#[composable]
fn WatchCompanionSurface(
    snapshot: WatchSyncPayload,
    palette: CrangramPalette,
    on_reply: WatchReplyCallback,
    on_mark_read: WatchMarkReadCallback,
    on_request_sync: Callback,
) {
    let selected_chat = rememberMutableStateOf(|| None::<ChatId>);
    let chosen_id = selected_chat.get();
    let chosen = chosen_id.and_then(|id| snapshot.chats.iter().find(|c| c.chat == id).cloned());

    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("watch-companion-surface"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            if let Some(chat) = chosen.clone() {
                WatchChatDetail(
                    chat,
                    snapshot.quick_replies.clone(),
                    palette,
                    on_reply.clone(),
                    on_mark_read.clone(),
                    Callback::new(move || selected_chat.set(None)),
                );
            } else {
                let req_row = on_request_sync.clone();
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            format!("CranGram ({})", snapshot.total_unread),
                            Modifier::empty().test_tag("watch-unread-header"),
                            text_style(13.0, FontWeight::BOLD, palette.text_primary),
                        );
                        let req = req_row.clone();
                        PillButton(
                            "Sync".to_owned(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty().test_tag("watch-surface-sync-btn"),
                            move || req.call(),
                        );
                    },
                );
                if snapshot.chats.is_empty() {
                    Text(
                        "Waiting for chats from paired phone…",
                        Modifier::empty().test_tag("watch-empty-chats"),
                        text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                    );
                } else {
                    for entry in &snapshot.chats {
                        let chat_id = entry.chat;
                        let title = entry.title.clone();
                        let preview = entry.preview.clone();
                        let unread = entry.unread_count;
                        let tag = format!("watch-chat-row-{}", chat_id.stable_key());
                        key(chat_id.stable_key(), || {
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .background(palette.surface_elevated)
                                    .rounded_corners(10.0)
                                    .padding(8.0)
                                    .clickable(move |_: Point| selected_chat.set(Some(chat_id)))
                                    .test_tag(tag.clone()),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                move || {
                                    let header = if unread > 0 {
                                        format!("{title} ({unread})")
                                    } else {
                                        title.clone()
                                    };
                                    Text(
                                        header,
                                        Modifier::empty(),
                                        text_style(
                                            12.5,
                                            FontWeight::SEMI_BOLD,
                                            palette.text_primary,
                                        ),
                                    );
                                    Text(
                                        preview.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            11.5,
                                            FontWeight::NORMAL,
                                            palette.text_secondary,
                                        ),
                                    );
                                },
                            );
                        });
                    }
                }
            }
        },
    );
}

#[composable]
fn WatchChatDetail(
    chat: WatchChatSummary,
    quick_replies: Vec<String>,
    palette: CrangramPalette,
    on_reply: WatchReplyCallback,
    on_mark_read: WatchMarkReadCallback,
    on_back: Callback,
) {
    let chat_id = chat.chat;
    let max_id = chat.last_message_id;
    let title = chat.title;
    let preview = chat.preview;
    let replies = quick_replies;
    Column(
        Modifier::empty()
            .fill_max_width()
            .test_tag("watch-chat-detail"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let back_row = on_back.clone();
            let mark_row = on_mark_read.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let back = back_row.clone();
                    let mark = mark_row.clone();
                    PillButton(
                        "Back".to_owned(),
                        palette.surface_elevated,
                        palette.text_primary,
                        Modifier::empty().test_tag("watch-detail-back-btn"),
                        move || back.call(),
                    );
                    PillButton(
                        "Mark Read".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag("watch-detail-mark-read-btn"),
                        move || mark.call(chat_id, max_id),
                    );
                },
            );
            Text(
                title.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::BOLD, palette.text_primary),
            );
            Text(
                preview.clone(),
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            for (idx, text) in replies.iter().enumerate() {
                let reply_cb = on_reply.clone();
                let reply_text = text.clone();
                let back_after = on_back.clone();
                key(idx, || {
                    let cb = reply_cb.clone();
                    let payload = reply_text.clone();
                    let done = back_after.clone();
                    PillButton(
                        reply_text.clone(),
                        palette.accent,
                        palette.text_on_accent,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("watch-quick-reply-{idx}")),
                        move || {
                            cb.call(chat_id, payload.clone());
                            done.call();
                        },
                    );
                });
            }
        },
    );
}
