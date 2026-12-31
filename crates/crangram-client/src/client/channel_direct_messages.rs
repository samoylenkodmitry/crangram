// Client RPC orchestration for channel direct messages (monoforum inbox),
// free suggested posts, posting identities, and free inbox permissions (`G09`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions, types},
};

mod pricing;
pub(super) use pricing::{InboxRequests, check_price, on_price};

use super::{PendingRpc, TelegramClient, random_i64, sync, tracked_rpc};
use crate::{
    channel_direct_messages::{
        ChannelDirectMessage, ChannelDirectMessageKind, ChannelDirectMessagesState,
        ChannelDirectThreadSummary, ChannelInboxPermission, SuggestedPostDecision,
        SuggestedPostStatus, SuggestedPostView,
    },
    model::{ChatId, DirtySlices},
    rich_text::{encode_entities_with_users, parse_markdown},
    updates::{format_rpc_error, peer_to_chat_id},
};

const MAX_THREADS_PAGE: i32 = 40;
const MAX_HISTORY_PAGE: i32 = 40;

// Telegram places the price on the linked monoforum. Prefer that record,
// including an explicit free inbox, when both records have arrived.
fn inbox_price(
    c: &TelegramClient,
    channel: ChatId,
    inbox: Option<ChatId>,
) -> Option<std::num::NonZeroU64> {
    let record = |id| match id {
        ChatId::Channel(id) => c.chats.get(&id),
        _ => None,
    };
    inbox
        .and_then(record)
        .or_else(|| record(channel))
        .and_then(|rec| rec.message_price_stars)
}

pub(super) fn refresh_price(c: &mut TelegramClient, updated: ChatId) {
    let Some(channel) = c.channel_dm.channel else {
        return;
    };
    let inbox = c.channel_dm.monoforum_chat;
    if updated != channel && Some(updated) != inbox {
        return;
    }
    let price = inbox_price(c, channel, inbox);
    if let ChatId::Channel(id) = channel
        && let Some(rec) = c.chats.get(&id)
        && (rec.manages_direct_messages == c.channel_dm.subscriber
            || (!rec.is_monoforum && rec.linked_monoforum_id.map(ChatId::Channel) != inbox))
    {
        close_inbox(c);
        return;
    }
    if c.channel_dm_requests.advertised != price {
        c.channel_dm_requests.advertised = price;
        c.channel_dm_requests.check = None;
        c.channel_dm.quote = None;
        c.channel_dm.checking_price = false;
        c.channel_dm.price_failed = false;
        if c.channel_dm.error == c.channel_dm.price_notice() {
            c.channel_dm.error = None;
        }
        c.channel_dm.price_stars = price;
        if price.is_some() && c.channel_dm.subscriber {
            check_price(c);
        }
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(super) fn open_inbox(c: &mut TelegramClient, channel: ChatId) {
    c.channel_dm_requests = InboxRequests::default();
    let ChatId::Channel(chan_id) = channel else {
        c.channel_dm = ChannelDirectMessagesState {
            error: Some("Direct messages inbox is only available for channels.".to_owned()),
            ..ChannelDirectMessagesState::default()
        };
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    let rec = c.chats.get(&chan_id).cloned();
    let title = rec
        .as_ref()
        .map_or_else(|| format!("Channel {chan_id}"), |r| r.title.clone());
    let inbox_enabled = rec.as_ref().is_some_and(|r| r.broadcast_messages_allowed);
    let can_manage_inbox = rec
        .as_ref()
        .is_some_and(|r| r.is_creator || r.can_change_info);
    let monoforum_chat = rec.as_ref().and_then(|r| {
        if r.is_monoforum {
            Some(ChatId::Channel(r.id))
        } else {
            r.linked_monoforum_id.map(ChatId::Channel)
        }
    });

    let subscriber =
        monoforum_chat.is_some() && rec.as_ref().is_some_and(|r| !r.manages_direct_messages);
    c.channel_dm_requests.advertised = inbox_price(c, channel, monoforum_chat);
    c.channel_dm = ChannelDirectMessagesState {
        channel: Some(channel),
        subscriber,
        channel_title: title,
        monoforum_chat,
        inbox_enabled,
        can_manage_inbox,
        price_stars: c.channel_dm_requests.advertised,
        loading_threads: !subscriber && monoforum_chat.is_some(),
        ..ChannelDirectMessagesState::default()
    };
    if subscriber {
        c.channel_dm.active_peer = c.session.user_id.map(ChatId::User);
        let resolved = monoforum_chat.and_then(|id| c.input_peer_for(id)).is_some();
        if resolved {
            load_subscriber_history(c);
        }
        if !resolved || c.channel_dm.price_stars.is_some() {
            check_price(c);
        }
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }

    // Refresh posting identities (`channels.getSendAs`) alongside the inbox so replies
    // and suggested posts honor the user's selected identity.
    super::send_as::ensure_loaded(c, channel);

    if let Some(mf_chat) = monoforum_chat
        && let Some(parent_peer) = c.input_peer_for(mf_chat)
    {
        let req = functions::messages::GetSavedDialogs {
            exclude_pinned: false,
            parent_peer: Some(parent_peer),
            offset_date: 0,
            offset_id: 0,
            offset_peer: enums::InputPeer::Empty(types::InputPeerEmpty),
            limit: MAX_THREADS_PAGE,
            hash: 0,
        };
        c.send_rpc_tracked(
            &req,
            PendingRpc::GetChannelDirectThreads {
                monoforum_chat: mf_chat,
            },
        );
    } else {
        c.channel_dm.loading_threads = false;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

fn load_subscriber_history(c: &mut TelegramClient) {
    let (Some(monoforum_chat), Some(peer)) =
        (c.channel_dm.monoforum_chat, c.channel_dm.active_peer)
    else {
        return;
    };
    let Some(parent) = c.input_peer_for(monoforum_chat) else {
        return;
    };
    let req = functions::messages::GetHistory {
        peer: parent,
        offset_id: 0,
        offset_date: 0,
        add_offset: 0,
        limit: MAX_HISTORY_PAGE,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    request_history(c, monoforum_chat, peer, &req);
}

fn request_history(
    c: &mut TelegramClient,
    monoforum_chat: ChatId,
    peer: ChatId,
    req: &impl TlFunction,
) {
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        req,
        PendingRpc::GetChannelDirectHistory {
            monoforum_chat,
            peer,
        },
    ) {
        Ok(id) => {
            c.channel_dm.loading_messages = true;
            c.channel_dm_requests.history = Some(id);
        }
        Err(reason) => {
            c.channel_dm_requests.history = None;
            c.channel_dm.loading_messages = false;
            c.channel_dm.error = Some(reason);
        }
    }
}

pub(super) fn close_inbox(c: &mut TelegramClient) {
    c.channel_dm_requests = InboxRequests::default();
    if c.channel_dm.channel.is_some() || c.channel_dm.error.is_some() {
        c.channel_dm = ChannelDirectMessagesState::default();
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(super) fn set_inbox_permission(
    c: &mut TelegramClient,
    channel: ChatId,
    permission: ChannelInboxPermission,
) {
    let ChatId::Channel(chan_id) = channel else {
        c.channel_dm.error = Some("Inbox permissions apply only to broadcast channels.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    let can_manage = c
        .chats
        .get(&chan_id)
        .is_some_and(|r| r.is_creator || r.can_change_info);
    if !can_manage {
        c.channel_dm.error =
            Some("Only channel administrators can change direct-message permissions.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    let Some(input_channel) = input_channel_for(c, chan_id) else {
        c.channel_dm.error = Some("Unable to resolve channel reference.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    c.channel_dm.updating_permission = true;
    c.channel_dm.error = None;
    c.channel_dm.status_message = None;
    let req = functions::channels::UpdatePaidMessagesPrice {
        broadcast_messages_allowed: permission == ChannelInboxPermission::FreeDirectMessages,
        channel: input_channel,
        // Free-only policy: always configure 0 Stars (never enable paid Stars gating).
        send_paid_messages_stars: 0,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::SetChannelInboxPermission {
            channel,
            permission,
        },
    );
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn open_thread(c: &mut TelegramClient, peer: ChatId) {
    if c.channel_dm.subscriber {
        return;
    }
    let Some(mf_chat) = c.channel_dm.monoforum_chat else {
        c.channel_dm.error = Some("No direct-message inbox is linked to this channel.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    let (Some(parent_peer), Some(thread_peer)) =
        (c.input_peer_for(mf_chat), c.input_peer_for(peer))
    else {
        c.channel_dm.error = Some("Unable to resolve channel direct-message peer.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    if c.channel_dm.active_peer != Some(peer) {
        c.channel_dm.messages.clear();
        c.channel_dm.reviewing_msg_id = None;
        c.channel_dm_requests.review = None;
    }
    c.channel_dm.active_peer = Some(peer);
    c.channel_dm.error = None;
    let req = functions::messages::GetSavedHistory {
        parent_peer: Some(parent_peer.clone()),
        peer: thread_peer.clone(),
        offset_id: 0,
        offset_date: 0,
        add_offset: 0,
        limit: MAX_HISTORY_PAGE,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    request_history(c, mf_chat, peer, &req);
    if c.channel_dm.loading_messages
        && let Some(thread) = c.channel_dm.threads.iter().find(|t| t.peer == peer)
        && thread.unread_count > 0
        && thread.top_message_id > 0
    {
        let read_req = functions::messages::ReadSavedHistory {
            parent_peer,
            peer: thread_peer,
            max_id: thread.top_message_id,
        };
        c.send_rpc_tracked(
            &read_req,
            PendingRpc::ReadChannelDirectHistory {
                monoforum_chat: mf_chat,
                peer,
                max_id: thread.top_message_id,
            },
        );
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn send_direct_message(
    c: &mut TelegramClient,
    peer: ChatId,
    text: String,
    kind: ChannelDirectMessageKind,
    quote: Option<crate::ChannelMessageQuote>,
) {
    if c.channel_dm.sending {
        return;
    }
    let allow_paid_stars = match pricing::allowed_amount(c, quote) {
        Ok(amount) => amount,
        Err(reason) => {
            c.channel_dm.error = Some(reason);
            c.mark_dirty_slices(DirtySlices::CHAT_INFO);
            return;
        }
    };
    if c.channel_dm.active_peer != Some(peer) {
        let notice = "Open the conversation before sending.".into();
        c.channel_dm.error = Some(notice);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        c.channel_dm.error = Some("Enter a message before sending.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    let Some(mf_chat) = c.channel_dm.monoforum_chat else {
        c.channel_dm.error = Some("No direct-message inbox is linked to this channel.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    let (Some(mf_peer), Some(thread_peer)) = (c.input_peer_for(mf_chat), c.input_peer_for(peer))
    else {
        c.channel_dm.error = Some("Unable to resolve channel direct-message recipient.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    let parsed = parse_markdown(trimmed);
    let tl_entities =
        encode_entities_with_users(&parsed.text, &parsed.entities, |uid| c.input_user_for(uid));
    let suggested_post = match kind {
        ChannelDirectMessageKind::DirectMessage => None,
        ChannelDirectMessageKind::FreeSuggestedPost { schedule_date } => {
            Some(types::SuggestedPost {
                accepted: false,
                rejected: false,
                price: None,
                schedule_date,
            })
        }
    };
    let subscriber = c.channel_dm.subscriber;
    let send_as = c
        .channel_dm
        .channel
        .filter(|_| !subscriber)
        .and_then(|chan| super::send_as::input_peer_for(c, chan));
    let req = functions::messages::SendMessage {
        no_webpage: false,
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer: mf_peer,
        reply_to: (!subscriber).then_some(enums::InputReplyTo::MonoForum(
            types::InputReplyToMonoForum {
                monoforum_peer_id: thread_peer,
            },
        )),
        message: parsed.text,
        random_id: random_i64(),
        reply_markup: None,
        entities: (!tl_entities.is_empty()).then_some(tl_entities),
        schedule_date: None,
        schedule_repeat_period: None,
        send_as,
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars,
        suggested_post,
        rich_message: None,
    };
    c.channel_dm.quote = None;
    c.channel_dm.error = None;
    c.channel_dm.status_message = None;
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SendChannelDirectMessage {
            monoforum_chat: mf_chat,
            peer,
            kind,
        },
    ) {
        Ok(id) => {
            c.channel_dm_requests.send = Some(id);
            c.channel_dm.sending = true;
        }
        Err(reason) => {
            c.channel_dm.error = Some(reason);
            if quote.is_some() {
                pricing::price_failed(c);
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn review_suggested_post(
    c: &mut TelegramClient,
    msg_id: i32,
    decision: SuggestedPostDecision,
) {
    let Some(mf_chat) = c.channel_dm.monoforum_chat else {
        c.channel_dm.error = Some("No channel inbox is open.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    if c.channel_dm.reviewing_msg_id.is_some() || c.channel_dm.loading_messages {
        return;
    }
    let Some(msg) = c
        .channel_dm
        .messages
        .iter()
        .find(|m| m.id == msg_id && m.can_review())
    else {
        return;
    };
    if msg.suggested_post.is_some_and(|sp| sp.requires_payment)
        && matches!(decision, SuggestedPostDecision::Approve { .. })
    {
        c.channel_dm.error = Some(
            "Paid Telegram Stars/TON suggested posts cannot be approved in CranGram.".to_owned(),
        );
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    let Some(mf_peer) = c.input_peer_for(mf_chat) else {
        c.channel_dm.error = Some("Unable to resolve channel inbox peer.".to_owned());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    };
    let (reject, schedule_date, reject_comment) = match &decision {
        SuggestedPostDecision::Approve { schedule_date } => (false, *schedule_date, None),
        SuggestedPostDecision::Reject { comment } => (
            true,
            None,
            comment
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
        ),
    };
    let req = functions::messages::ToggleSuggestedPostApproval {
        reject,
        peer: mf_peer,
        msg_id,
        schedule_date,
        reject_comment,
    };
    c.channel_dm.error = None;
    c.channel_dm.status_message = None;
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ReviewSuggestedPost { msg_id, decision },
    ) {
        Ok(id) => {
            c.channel_dm_requests.review = Some(id);
            c.channel_dm.reviewing_msg_id = Some(msg_id);
        }
        Err(reason) => c.channel_dm.error = Some(reason),
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn on_threads_loaded(c: &mut TelegramClient, monoforum_chat: ChatId, body: &[u8]) {
    if c.channel_dm.monoforum_chat != Some(monoforum_chat) {
        return;
    }
    c.channel_dm.loading_threads = false;
    match enums::messages::SavedDialogs::from_bytes(body) {
        Ok(enums::messages::SavedDialogs::SavedDialogs(d)) => {
            sync::ingest_users_chats(c, &d.users, &d.chats);
            c.channel_dm.threads = decode_threads(c, &d.dialogs);
            c.channel_dm.error = None;
        }
        Ok(enums::messages::SavedDialogs::Slice(d)) => {
            sync::ingest_users_chats(c, &d.users, &d.chats);
            c.channel_dm.threads = decode_threads(c, &d.dialogs);
            c.channel_dm.error = None;
        }
        Ok(enums::messages::SavedDialogs::NotModified(_)) => {}
        Err(err) => {
            c.channel_dm.error = Some(format!("Failed to decode channel inbox threads: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn on_history_loaded(
    c: &mut TelegramClient,
    id: i64,
    monoforum_chat: ChatId,
    peer: ChatId,
    body: &[u8],
) {
    if c.channel_dm.monoforum_chat != Some(monoforum_chat) || c.channel_dm.active_peer != Some(peer)
    {
        return;
    }
    if c.channel_dm_requests.history != Some(id) {
        return;
    }
    c.channel_dm_requests.history = None;
    c.channel_dm.loading_messages = false;
    let (raw_msgs, users, chats) = match enums::messages::Messages::from_bytes(body) {
        Ok(enums::messages::Messages::Messages(m)) => (m.messages, m.users, m.chats),
        Ok(enums::messages::Messages::Slice(m)) => (m.messages, m.users, m.chats),
        Ok(enums::messages::Messages::ChannelMessages(m)) => (m.messages, m.users, m.chats),
        Ok(enums::messages::Messages::NotModified(_)) => (Vec::new(), Vec::new(), Vec::new()),
        Err(err) => {
            c.channel_dm.error = Some(format!("Failed to decode thread history: {err}"));
            c.mark_dirty_slices(DirtySlices::CHAT_INFO);
            return;
        }
    };
    sync::ingest_users_chats(c, &users, &chats);
    let mut decoded: Vec<ChannelDirectMessage> = raw_msgs
        .into_iter()
        .filter_map(|msg| match msg {
            enums::Message::Message(m) => {
                let sender_title = m.from_id.as_ref().map_or_else(
                    || peer_display_name(c, peer),
                    |p| peer_display_name(c, peer_to_chat_id(p)),
                );
                let suggested_post = m.suggested_post.as_ref().map(|sp| SuggestedPostView {
                    status: if sp.accepted {
                        SuggestedPostStatus::Accepted
                    } else if sp.rejected {
                        SuggestedPostStatus::Rejected
                    } else {
                        SuggestedPostStatus::Pending
                    },
                    schedule_date: sp.schedule_date,
                    requires_payment: sp.price.is_some()
                        || m.paid_suggested_post_stars
                        || m.paid_suggested_post_ton,
                });
                Some(ChannelDirectMessage {
                    id: m.id,
                    sender_title,
                    outgoing: m.out,
                    date: m.date,
                    text: m.message,
                    paid_stars: m
                        .paid_message_stars
                        .and_then(|value| u64::try_from(value).ok())
                        .and_then(std::num::NonZeroU64::new),
                    suggested_post,
                })
            }
            _ => None,
        })
        .collect();
    decoded.sort_by_key(|m| m.id);
    c.channel_dm.messages = decoded;
    if !c.channel_dm.subscriber {
        c.channel_dm.error = None;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn on_history_read(
    c: &mut TelegramClient,
    monoforum_chat: ChatId,
    peer: ChatId,
    max_id: i32,
) {
    if c.channel_dm.monoforum_chat != Some(monoforum_chat) {
        return;
    }
    if let Some(thread) = c.channel_dm.threads.iter_mut().find(|t| t.peer == peer) {
        thread.read_inbox_max_id = thread.read_inbox_max_id.max(max_id);
        thread.unread_count = 0;
        thread.unread_mark = false;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(super) fn on_permission_updated(
    c: &mut TelegramClient,
    channel: ChatId,
    permission: ChannelInboxPermission,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    c.channel_dm.updating_permission = false;
    let enabled = permission == ChannelInboxPermission::FreeDirectMessages;
    if let ChatId::Channel(chan_id) = channel
        && let Some(rec) = c.chats.get_mut(&chan_id)
    {
        rec.broadcast_messages_allowed = enabled;
        rec.message_price_stars = None;
        if let Some(linked) = rec.linked_monoforum_id
            && let Some(inbox) = c.chats.get_mut(&linked)
        {
            inbox.message_price_stars = None;
        }
    }
    if c.channel_dm.channel == Some(channel) {
        c.channel_dm.inbox_enabled = enabled;
        c.channel_dm.price_stars = None;
        c.channel_dm_requests.advertised = None;
        c.channel_dm.error = None;
        c.channel_dm.status_message = Some(if enabled {
            "Free channel direct messages enabled.".to_owned()
        } else {
            "Channel direct messages disabled.".to_owned()
        });
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn on_message_sent(
    c: &mut TelegramClient,
    id: i64,
    monoforum_chat: ChatId,
    peer: ChatId,
    kind: ChannelDirectMessageKind,
    body: &[u8],
    now_ms: u64,
) {
    let updates = enums::Updates::from_bytes(body);
    let confirmed = updates.is_ok();
    if let Ok(updates) = updates {
        sync::process_updates(c, updates, now_ms);
    }
    if c.channel_dm_requests.send != Some(id) {
        return;
    }
    c.channel_dm_requests.send = None;
    c.channel_dm.sending = false;
    if c.channel_dm.subscriber && c.channel_dm.price_stars.is_some() {
        check_price(c);
    }
    if !confirmed {
        c.channel_dm.error =
            Some("Telegram did not confirm the send. Check history before retrying.".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    if c.channel_dm.monoforum_chat == Some(monoforum_chat) {
        c.channel_dm.error = None;
        c.channel_dm.last_sent = Some(id);
        c.channel_dm.status_message = Some(match kind {
            ChannelDirectMessageKind::DirectMessage => "Direct message sent.".to_owned(),
            ChannelDirectMessageKind::FreeSuggestedPost { .. } => {
                "Suggested post submitted for channel review.".to_owned()
            }
        });
        if c.channel_dm.subscriber {
            load_subscriber_history(c);
        } else if c.channel_dm.active_peer == Some(peer) {
            open_thread(c, peer);
            return;
        }
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn on_suggested_post_reviewed(
    c: &mut TelegramClient,
    request_id: i64,
    msg_id: i32,
    decision: SuggestedPostDecision,
    body: &[u8],
    now_ms: u64,
) {
    let updates = enums::Updates::from_bytes(body);
    let confirmed = updates.is_ok();
    if let Ok(updates) = updates {
        sync::process_updates(c, updates, now_ms);
    }
    if c.channel_dm_requests.review != Some(request_id)
        || c.channel_dm.reviewing_msg_id != Some(msg_id)
    {
        return;
    }
    c.channel_dm_requests.review = None;
    c.channel_dm.reviewing_msg_id = None;
    if !confirmed {
        c.channel_dm.error =
            Some("Telegram did not confirm this review. Check the post before retrying.".into());
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        return;
    }
    if let Some(msg) = c.channel_dm.messages.iter_mut().find(|m| m.id == msg_id)
        && let Some(sp) = msg.suggested_post.as_mut()
    {
        match &decision {
            SuggestedPostDecision::Approve { schedule_date } => {
                sp.status = SuggestedPostStatus::Accepted;
                if schedule_date.is_some() {
                    sp.schedule_date = *schedule_date;
                }
            }
            SuggestedPostDecision::Reject { .. } => {
                sp.status = SuggestedPostStatus::Rejected;
            }
        }
    }
    c.channel_dm.error = None;
    c.channel_dm.status_message = Some(match decision {
        SuggestedPostDecision::Approve { .. } => "Suggested post approved.".to_owned(),
        SuggestedPostDecision::Reject { .. } => "Suggested post rejected.".to_owned(),
    });
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_read_monoforum_inbox_update(
    c: &mut TelegramClient,
    u: &types::UpdateReadMonoForumInbox,
) {
    if c.channel_dm.monoforum_chat != Some(ChatId::Channel(u.channel_id)) {
        return;
    }
    let peer = peer_to_chat_id(&u.saved_peer_id);
    if let Some(thread) = c.channel_dm.threads.iter_mut().find(|t| t.peer == peer) {
        thread.read_inbox_max_id = thread.read_inbox_max_id.max(u.read_max_id);
        if thread.top_message_id <= u.read_max_id {
            thread.unread_count = 0;
        }
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn on_read_monoforum_outbox_update(
    c: &mut TelegramClient,
    u: &types::UpdateReadMonoForumOutbox,
) {
    if c.channel_dm.monoforum_chat != Some(ChatId::Channel(u.channel_id)) {
        return;
    }
    let peer = peer_to_chat_id(&u.saved_peer_id);
    if let Some(thread) = c.channel_dm.threads.iter_mut().find(|t| t.peer == peer) {
        thread.read_outbox_max_id = thread.read_outbox_max_id.max(u.read_max_id);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(super) fn on_rpc_error(
    c: &mut TelegramClient,
    id: i64,
    pending: &PendingRpc,
    error: &RpcErrorInfo,
) {
    match pending {
        PendingRpc::ChannelMessagePrice { .. } => {
            if c.channel_dm_requests.check == Some(id) {
                pricing::price_failed(c);
            }
            return;
        }
        PendingRpc::GetChannelDirectThreads { .. } => c.channel_dm.loading_threads = false,
        PendingRpc::GetChannelDirectHistory {
            monoforum_chat,
            peer,
        } => {
            if c.channel_dm.monoforum_chat != Some(*monoforum_chat)
                || c.channel_dm.active_peer != Some(*peer)
                || c.channel_dm_requests.history != Some(id)
            {
                return;
            }
            c.channel_dm_requests.history = None;
            c.channel_dm.loading_messages = false;
        }
        PendingRpc::SetChannelInboxPermission { .. } => c.channel_dm.updating_permission = false,
        PendingRpc::SendChannelDirectMessage { .. } => {
            if c.channel_dm_requests.send != Some(id) {
                return;
            }
            c.channel_dm_requests.send = None;
            c.channel_dm.sending = false;
            if c.channel_dm.subscriber {
                let (changed, reason) = super::contact_policy::send_error(error);
                c.channel_dm.error = Some(reason);
                if changed || c.channel_dm.price_stars.is_some() {
                    check_price(c);
                }
                c.mark_dirty_slices(DirtySlices::CHAT_INFO);
                return;
            }
        }
        PendingRpc::ReviewSuggestedPost { msg_id, .. } => {
            if c.channel_dm_requests.review != Some(id)
                || c.channel_dm.reviewing_msg_id != Some(*msg_id)
            {
                return;
            }
            c.channel_dm_requests.review = None;
            c.channel_dm.reviewing_msg_id = None;
        }
        _ => {}
    }
    c.channel_dm.error = Some(format_rpc_error(error));
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    c.channel_dm_requests.send = None;
    c.channel_dm_requests.history = None;
    c.channel_dm_requests.review = None;
    if c.channel_dm.subscriber
        && (c.channel_dm.checking_price || c.channel_dm.price_stars.is_some())
    {
        pricing::price_failed(c);
    }
    if c.channel_dm.sending {
        c.channel_dm.error =
            Some("Connection lost. Check the conversation before retrying.".into());
    }
    let changed = c.channel_dm.loading_threads
        || c.channel_dm.loading_messages
        || c.channel_dm.sending
        || c.channel_dm.updating_permission
        || c.channel_dm.reviewing_msg_id.is_some();
    c.channel_dm.loading_threads = false;
    c.channel_dm.loading_messages = false;
    c.channel_dm.sending = false;
    c.channel_dm.updating_permission = false;
    c.channel_dm.reviewing_msg_id = None;
    if changed {
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.channel_dm_requests = InboxRequests::default();
    c.channel_dm = ChannelDirectMessagesState::default();
}

fn decode_threads(
    c: &TelegramClient,
    dialogs: &[enums::SavedDialog],
) -> Vec<ChannelDirectThreadSummary> {
    dialogs
        .iter()
        .map(|dlg| match dlg {
            enums::SavedDialog::MonoForumDialog(m) => {
                let peer = peer_to_chat_id(&m.peer);
                ChannelDirectThreadSummary {
                    peer,
                    title: peer_display_name(c, peer),
                    top_message_id: m.top_message,
                    read_inbox_max_id: m.read_inbox_max_id,
                    read_outbox_max_id: m.read_outbox_max_id,
                    unread_count: m.unread_count,
                    unread_mark: m.unread_mark,
                }
            }
            enums::SavedDialog::SavedDialog(s) => {
                let peer = peer_to_chat_id(&s.peer);
                ChannelDirectThreadSummary {
                    peer,
                    title: peer_display_name(c, peer),
                    top_message_id: s.top_message,
                    read_inbox_max_id: 0,
                    read_outbox_max_id: 0,
                    unread_count: 0,
                    unread_mark: false,
                }
            }
        })
        .collect()
}

fn peer_display_name(c: &TelegramClient, peer: ChatId) -> String {
    match peer {
        ChatId::User(id) => c.users.get(&id).map_or_else(
            || format!("User {id}"),
            crate::updates::UserRecord::display_name,
        ),
        ChatId::Channel(id) | ChatId::Group(id) => c
            .chats
            .get(&id)
            .map_or_else(|| format!("Chat {id}"), |r| r.title.clone()),
        ChatId::Secret(id) => format!("Secret {id}"),
    }
}

fn input_channel_for(c: &TelegramClient, chan_id: i64) -> Option<enums::InputChannel> {
    let rec = c.chats.get(&chan_id)?;
    Some(enums::InputChannel::InputChannel(types::InputChannel {
        channel_id: chan_id,
        access_hash: rec.access_hash,
    }))
}
