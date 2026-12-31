// Liquid Glass modal for Channel Direct Messages (monoforum inbox),
// free suggested post review, posting identity picker, and inbox permissions (`G09`).

use std::sync::Arc;

use crangram_client::{
    ChannelDirectMessage, ChannelDirectMessageKind, ChannelInboxPermission, SuggestedPostDecision,
    SuggestedPostStatus,
};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LaunchedEffect, LinearArrangement, Modifier,
        Row, RowSpec, ScrollState, Text, TextFieldState, VerticalAlignment, composable, key,
        remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButton},
    presentation::ChannelDirectMessagesViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, InputFieldSpec, PillButton, PillButtonEnabled,
        StyledTextField, glass_modal_modifier,
    },
};

#[composable]
pub(crate) fn ChannelDirectMessagesSlot(services: Handle<AppServices>, palette: CrangramPalette) {
    let vm = viewModel((), move |scope| {
        ChannelDirectMessagesViewModel::new(scope, services.get().as_ref())
    });
    let state = vm.get().state().collectAsStateWithLifecycle().get();
    let Some(channel) = state.channel else {
        return;
    };
    let send_as = vm.get().send_as().collectAsStateWithLifecycle().get();
    let (reply_field, as_suggested, submitted) = key((channel, state.active_peer), || {
        (
            remember(|| TextFieldState::new("")).with(|s| *s),
            rememberMutableStateOf(|| false),
            rememberMutableStateOf(|| None::<String>),
        )
    });
    let last_sent = state.last_sent;
    LaunchedEffect(last_sent, async move |_| {
        if last_sent.is_some()
            && let Some(sent) = submitted.get()
        {
            if reply_field.text() == sent {
                reply_field.set_text("");
            }
            submitted.set(None);
        }
    });
    let review = key(state.quote.map(|q| q.revision), || {
        rememberMutableStateOf(|| None::<String>)
    });
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    if let (Some(quote), Some(body)) = (state.quote, review.get()) {
        let title = state.channel_title.clone();
        crate::payment_receipt::InvoiceDialog(
            "channel-dm-review",
            palette,
            Callback::new(move || review.set(None)),
            move || {
                Text(
                    format!("Send to {title} for {}?", quote.amount()),
                    Modifier::empty(),
                    text_style(17.0, FontWeight::BOLD, palette.text_primary),
                );
                Text(
                    body.clone(),
                    Modifier::empty().test_tag("channel-dm-review-text"),
                    text_style(14.0, FontWeight::NORMAL, palette.text_secondary),
                );
                PillButton(
                    format!("Pay {} and send", quote.amount()),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("channel-dm-pay"),
                    move || {
                        if let Some(text) = review.get() {
                            review.set(None);
                            if text == reply_field.text() {
                                submitted.set(Some(text.clone()));
                                vm.get().on_confirm_message(quote, text);
                            }
                        }
                    },
                );
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("channel-dm-cancel"),
                    move || review.set(None),
                );
            },
        );
        return;
    }
    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| vm.get().on_close(),
        move || {
            let st = Arc::clone(&state);
            let sa = send_as.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("channel-dm-dialog")
                        .width_in(300.0, 500.0)
                        .height_in(0.0, 640.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let st_col = Arc::clone(&st);
                    let sa_col = sa.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(18.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            let st = Arc::clone(&st_col);
                            let sa = sa_col.clone();
                            let title = format!("Direct Messages · {}", st.channel_title);
                            Row(
                                Modifier::empty().fill_max_width(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        title.clone(),
                                        Modifier::empty().weight(1.0),
                                        text_style(16.5, FontWeight::BOLD, palette.text_primary),
                                    );
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface,
                                            palette.text_secondary,
                                            34.0,
                                        ),
                                        move || vm.get().on_close(),
                                    );
                                },
                            );

                            if let Some(notice) = st.price_notice()
                                && (st.subscriber || st.active_peer.is_none())
                            {
                                Text(
                                    notice,
                                    Modifier::empty().test_tag("channel-dm-paid-notice"),
                                    text_style(12.0, FontWeight::MEDIUM, palette.warning_amber),
                                );
                            }
                            if st.checking_price {
                                Text(
                                    "Checking your price…",
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                                );
                            } else if st.price_failed {
                                PillButton(
                                    "Retry price check".into(),
                                    palette.surface,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("channel-dm-price-retry"),
                                    move || vm.get().on_refresh_price(),
                                );
                            }
                            if let Some(err) = &st.error
                                && st.price_notice().as_ref() != Some(err)
                            {
                                Text(
                                    err.clone(),
                                    Modifier::empty().test_tag("channel-dm-error"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                            }
                            if let Some(msg) = &st.status_message {
                                Text(
                                    msg.clone(),
                                    Modifier::empty().test_tag("channel-dm-status"),
                                    text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                                );
                            }

                            if st.can_manage_inbox {
                                let enabled = st.inbox_enabled;
                                let busy = st.updating_permission;
                                Row(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .background(palette.surface)
                                        .rounded_corners(12.0)
                                        .padding(10.0),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        Text(
                                            if enabled {
                                                "Free Direct Messages: Enabled"
                                            } else {
                                                "Direct Messages: Disabled"
                                            },
                                            Modifier::empty().weight(1.0),
                                            text_style(
                                                12.5,
                                                FontWeight::SEMI_BOLD,
                                                palette.text_primary,
                                            ),
                                        );
                                        PillButtonEnabled(
                                            if busy {
                                                "Saving…".into()
                                            } else if enabled {
                                                "Disable".into()
                                            } else {
                                                "Enable Free".into()
                                            },
                                            if enabled {
                                                palette.danger_soft
                                            } else {
                                                palette.accent
                                            },
                                            if enabled {
                                                palette.danger_red
                                            } else {
                                                palette.text_on_accent
                                            },
                                            !busy,
                                            Modifier::empty().test_tag("channel-dm-perm-toggle"),
                                            move || {
                                                let next = if enabled {
                                                    ChannelInboxPermission::Disabled
                                                } else {
                                                    ChannelInboxPermission::FreeDirectMessages
                                                };
                                                vm.get().on_set_permission(channel, next);
                                            },
                                        );
                                    },
                                );
                            }

                            if let Some(sa_state) = sa
                                && !st.subscriber
                                && sa_state.chat == channel
                                && !sa_state.peers.is_empty()
                            {
                                let selected = sa_state.selected;
                                Text(
                                    "Posting identity",
                                    Modifier::empty(),
                                    text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                                );
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                                    move || {
                                        for opt in sa_state.peers.iter().take(3) {
                                            let peer_id = opt.peer;
                                            let is_sel = selected == Some(peer_id);
                                            let label = opt.title.clone();
                                            PillButton(
                                                label,
                                                if is_sel {
                                                    palette.accent
                                                } else {
                                                    palette.surface
                                                },
                                                if is_sel {
                                                    palette.text_on_accent
                                                } else {
                                                    palette.text_secondary
                                                },
                                                Modifier::empty().test_tag(format!(
                                                    "channel-dm-sendas-{}",
                                                    peer_id.stable_key()
                                                )),
                                                move || {
                                                    vm.get().on_select_send_as(channel, peer_id);
                                                },
                                            );
                                        }
                                    },
                                );
                            }

                            if st.loading_threads {
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(18.0, 18.0),
                                            palette.accent,
                                            2.0,
                                        );
                                        Text(
                                            "Loading channel inbox threads…",
                                            Modifier::empty(),
                                            text_style(
                                                12.5,
                                                FontWeight::NORMAL,
                                                palette.text_secondary,
                                            ),
                                        );
                                    },
                                );
                            } else if !st.threads.is_empty() {
                                Text(
                                    "Inbox Threads",
                                    Modifier::empty(),
                                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                                );
                                for thread in &st.threads {
                                    let peer = thread.peer;
                                    let is_active = st.active_peer == Some(peer);
                                    let label = if thread.unread_count > 0 {
                                        format!("{} ({} unread)", thread.title, thread.unread_count)
                                    } else {
                                        thread.title.clone()
                                    };
                                    PillButton(
                                        label,
                                        if is_active {
                                            palette.accent_soft
                                        } else {
                                            palette.surface
                                        },
                                        if is_active {
                                            palette.accent_text
                                        } else {
                                            palette.text_primary
                                        },
                                        Modifier::empty().fill_max_width().test_tag(format!(
                                            "channel-dm-thread-{}",
                                            peer.stable_key()
                                        )),
                                        move || vm.get().on_open_thread(peer),
                                    );
                                }
                            } else if !st.subscriber {
                                Text(
                                    "No direct message threads in this channel inbox yet.",
                                    Modifier::empty().test_tag("channel-dm-empty"),
                                    text_style(12.5, FontWeight::NORMAL, palette.text_muted),
                                );
                            }

                            if let Some(active_peer) = st.active_peer {
                                Text(
                                    "Conversation & Suggested Posts",
                                    Modifier::empty(),
                                    text_style(12.5, FontWeight::SEMI_BOLD, palette.text_secondary),
                                );
                                if st.loading_messages {
                                    Text(
                                        "Loading messages…",
                                        Modifier::empty(),
                                        text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                                    );
                                } else {
                                    for msg in &st.messages {
                                        ChannelDirectMessageCard(
                                            msg.clone(),
                                            st.reviewing_msg_id,
                                            palette,
                                            vm,
                                        );
                                    }
                                }

                                StyledTextField(
                                    reply_field,
                                    InputFieldSpec::single_line(
                                        if as_suggested.get()
                                            && (!st.subscriber || st.price_stars.is_none())
                                        {
                                            "Write a free suggested post…"
                                        } else {
                                            "Reply in channel inbox…"
                                        },
                                    ),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("channel-dm-input"),
                                    palette,
                                );
                                let sending = st.sending;
                                let quote = st.quote;
                                let blocked_paid = st.checking_price
                                    || st.price_failed
                                    || (st.price_stars.is_some()
                                        && st.subscriber
                                        && quote.is_none());
                                let can_suggest = !st.subscriber || st.price_stars.is_none();
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                    move || {
                                        let suggest = can_suggest && as_suggested.get();
                                        if can_suggest {
                                            PillButton(
                                                if suggest {
                                                    "Mode: Free Suggest"
                                                } else {
                                                    "Mode: Direct Msg"
                                                }
                                                .into(),
                                                palette.surface,
                                                palette.accent_text,
                                                Modifier::empty()
                                                    .test_tag("channel-dm-mode-toggle"),
                                                move || as_suggested.set(!suggest),
                                            );
                                        }
                                        PillButtonEnabled(
                                            if sending {
                                                "Sending…".into()
                                            } else if let Some(q) = quote {
                                                format!("Review · {}", q.amount())
                                            } else if suggest {
                                                "Submit Post".into()
                                            } else {
                                                "Send".into()
                                            },
                                            palette.accent,
                                            palette.text_on_accent,
                                            !sending
                                                && !blocked_paid
                                                && (quote.is_none()
                                                    || !reply_field.text().trim().is_empty()),
                                            Modifier::empty()
                                                .weight(1.0)
                                                .test_tag("channel-dm-send"),
                                            move || {
                                                let body = reply_field.text();
                                                if quote.is_some() {
                                                    review.set(Some(body));
                                                    return;
                                                }
                                                submitted.set(Some(body.clone()));
                                                let kind = if suggest {
                                                    ChannelDirectMessageKind::FreeSuggestedPost {
                                                        schedule_date: None,
                                                    }
                                                } else {
                                                    ChannelDirectMessageKind::DirectMessage
                                                };
                                                vm.get().on_send_message(active_peer, body, kind);
                                            },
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
        },
    );
}

#[composable]
fn ChannelDirectMessageCard(
    msg: ChannelDirectMessage,
    reviewing_msg_id: Option<i32>,
    palette: CrangramPalette,
    vm: Handle<ChannelDirectMessagesViewModel>,
) {
    let msg_id = msg.id;
    let reviewing = reviewing_msg_id == Some(msg_id);
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("channel-dm-msg-{msg_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                msg.sender_title.clone(),
                Modifier::empty(),
                text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
            );
            Text(
                msg.text.clone(),
                Modifier::empty(),
                text_style(13.0, FontWeight::NORMAL, palette.text_primary),
            );
            if let Some(sp) = msg.suggested_post {
                let badge = match (sp.status, sp.requires_payment) {
                    (SuggestedPostStatus::Pending, true) => {
                        "Suggested Post · Paid Stars/TON (unsupported)"
                    }
                    (SuggestedPostStatus::Pending, false) => "Free Suggested Post · Pending review",
                    (SuggestedPostStatus::Accepted, _) => "Suggested Post · Approved",
                    (SuggestedPostStatus::Rejected, _) => "Suggested Post · Rejected",
                };
                Text(
                    badge,
                    Modifier::empty().test_tag(format!("suggested-post-badge-{msg_id}")),
                    text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                );
                if sp.status == SuggestedPostStatus::Pending {
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            if !sp.requires_payment {
                                PillButtonEnabled(
                                    if reviewing {
                                        "Saving…".into()
                                    } else {
                                        "Approve".into()
                                    },
                                    palette.accent,
                                    palette.text_on_accent,
                                    !reviewing,
                                    Modifier::empty()
                                        .test_tag(format!("suggested-post-approve-{msg_id}")),
                                    move || {
                                        vm.get().on_review_suggested_post(
                                            msg_id,
                                            SuggestedPostDecision::Approve {
                                                schedule_date: sp.schedule_date,
                                            },
                                        );
                                    },
                                );
                            }
                            PillButtonEnabled(
                                "Reject".into(),
                                palette.danger_soft,
                                palette.danger_red,
                                !reviewing,
                                Modifier::empty()
                                    .test_tag(format!("suggested-post-reject-{msg_id}")),
                                move || {
                                    vm.get().on_review_suggested_post(
                                        msg_id,
                                        SuggestedPostDecision::Reject { comment: None },
                                    );
                                },
                            );
                        },
                    );
                }
            }
        },
    );
}
