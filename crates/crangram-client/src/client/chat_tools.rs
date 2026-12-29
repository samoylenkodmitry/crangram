//! Pinned messages banner/pin-unpin, in-chat message search, and jump-to-message history loading.

use core::cmp::Reverse;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, messaging::MessageOrigin, sync};
use crate::{
    model::{
        ChatId, ChatSearchHit, DirtySlices, InChatSearchState, MessagePinAction,
        PinnedMessageSummary, SearchPhase,
    },
    updates::{extract_chat_message, message_preview},
};

const PINNED_FETCH_LIMIT: i32 = 20;
const IN_CHAT_SEARCH_LIMIT: i32 = 50;
use crate::topic_history::{CONTEXT_ADD_OFFSET, CONTEXT_LIMIT};

pub(crate) fn fetch_pinned_messages(c: &mut TelegramClient, chat: ChatId) {
    if chat.is_secret() {
        return;
    }
    let key = chat.stable_key();
    if c.pinned_loaded.contains(&key) {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    c.pinned_loaded.insert(key);
    let req = functions::messages::Search {
        peer,
        q: String::new(),
        from_id: None,
        saved_peer_id: None,
        saved_reaction: None,
        top_msg_id: None,
        filter: enums::MessagesFilter::InputMessagesFilterPinned(types::InputMessagesFilterPinned),
        min_date: 0,
        max_date: 0,
        offset_id: 0,
        add_offset: 0,
        limit: PINNED_FETCH_LIMIT,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    c.send_rpc_tracked(&req, PendingRpc::LoadPinnedMessages { chat });
}

pub(crate) fn on_pinned_messages(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
        return;
    };
    let (messages, chats, users) = match resp {
        enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
        enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
        enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
        enums::messages::Messages::NotModified(_) => return,
    };
    sync::ingest_users_chats(c, &users, &chats);
    let now_secs = unix_time_secs() as i32;
    let key = chat.stable_key();
    let mut summaries = Vec::with_capacity(messages.len());
    for raw in &messages {
        if let Some(extracted) = extract_chat_message(raw, &c.users, &c.chats, now_secs) {
            let msg_id = extracted.message.id;
            summaries.push(PinnedMessageSummary {
                message_id: msg_id,
                sender_name: extracted.message.sender_name.clone(),
                preview: message_preview(&extracted.message),
            });
            if let Some(list) = c.messages.get_mut(&key)
                && let Some(existing) = list.iter_mut().find(|m| m.id == msg_id)
            {
                existing.pinned = true;
            }
        }
    }
    summaries.sort_by_key(|a| Reverse(a.message_id));
    c.pinned_messages.insert(key, summaries);
    if c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn handle_update_message_pin(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    action: MessagePinAction,
) {
    if chat.is_secret() {
        return;
    }
    let Ok(tl_id) = i32::try_from(message_id) else {
        return;
    };
    if tl_id <= 0 {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    apply_pin_change(c, chat, &[tl_id], action);
    let req = functions::messages::UpdatePinnedMessage {
        silent: false,
        unpin: action == MessagePinAction::Unpin,
        pm_oneside: false,
        peer,
        id: tl_id,
    };
    c.send_rpc_tracked(&req, PendingRpc::UpdatePinnedMessage);
}

pub(crate) fn apply_pin_change(
    c: &mut TelegramClient,
    chat: ChatId,
    message_ids: &[i32],
    action: MessagePinAction,
) {
    let key = chat.stable_key();
    let pinned_flag = action == MessagePinAction::Pin;
    let mut newly_pinned: Vec<PinnedMessageSummary> = Vec::new();
    if let Some(list) = c.messages.get_mut(&key) {
        for &id in message_ids {
            let id64 = i64::from(id);
            if let Some(msg) = list.iter_mut().find(|m| m.id == id64) {
                msg.pinned = pinned_flag;
                if pinned_flag {
                    newly_pinned.push(PinnedMessageSummary {
                        message_id: msg.id,
                        sender_name: msg.sender_name.clone(),
                        preview: message_preview(msg),
                    });
                }
            }
        }
    }
    let entry = c.pinned_messages.entry(key).or_default();
    if pinned_flag {
        for item in newly_pinned {
            if !entry.iter().any(|p| p.message_id == item.message_id) {
                entry.push(item);
            }
        }
        entry.sort_by_key(|a| Reverse(a.message_id));
    } else {
        entry.retain(|p| !message_ids.contains(&(p.message_id as i32)));
    }
    if c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn cancel_chat_navigation(c: &mut TelegramClient) {
    if matches!(c.history_loading, Some((_, Some(_)))) {
        c.history_loading = None;
    }
    c.pending_rpcs.retain(|_, rpc| {
        !matches!(
            rpc,
            PendingRpc::SearchChatMessages { .. }
                | PendingRpc::JumpToDate(_)
                | PendingRpc::JumpToMessage { .. }
                | PendingRpc::ResolveUsername { .. }
                | PendingRpc::GetForumTopicMessages { .. }
        )
    });
    super::member_directory::close(c);
    c.in_chat_search = None;
    c.jump_target_message_id = None;
}

pub(super) fn disconnect_searches(c: &mut TelegramClient) {
    for phase in [&mut c.dialog_search.phase, &mut c.contact_search.phase]
        .into_iter()
        .chain(c.in_chat_search.as_mut().map(|s| &mut s.phase))
        .chain(c.member_directory.as_mut().map(|s| &mut s.phase))
    {
        if *phase == SearchPhase::Loading {
            *phase = SearchPhase::Offline;
        }
    }
}

pub(crate) fn handle_search_chat_messages(
    c: &mut TelegramClient,
    chat: ChatId,
    query: crate::ChatQuery,
) {
    if c.active_chat != Some(chat) {
        return;
    }
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc, PendingRpc::SearchChatMessages { .. }));
    if query.is_empty() {
        c.in_chat_search = None;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let history = match chat {
        ChatId::Secret(secret_id) => c.secret_messages.get(&secret_id),
        other => c.messages.get(&other.stable_key()),
    };
    c.in_chat_search = Some(InChatSearchState::filtered(
        query,
        history.map_or(&[], Vec::as_slice),
        c.active_topic.as_ref(),
    ));
    if !chat.is_secret() {
        request_search_page(c, chat);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn load_older_search_matches(
    c: &mut TelegramClient,
    chat: ChatId,
    query: &crate::ChatQuery,
) {
    if c.active_chat == Some(chat)
        && !chat.is_secret()
        && let Some(search) = &c.in_chat_search
        && &search.query == query
        && search.phase != SearchPhase::Loading
        && search.next_offset.is_some()
    {
        request_search_page(c, chat);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

// Telegram permits a sender seen only as a minimal peer to be referenced
// through a message. Never silently widen an unresolved sender to everyone.
fn search_sender(c: &TelegramClient, chat: ChatId, sender: ChatId) -> Option<enums::InputPeer> {
    if let ChatId::User(id) = sender
        && Some(id) == c.session.user_id
    {
        return Some(enums::InputPeer::Self_(types::InputPeerSelf));
    }
    if sender == chat || c.access_hash_for(sender) != 0 {
        return c.input_peer_for(sender);
    }
    let msg_id = c
        .messages
        .get(&chat.stable_key())?
        .iter()
        .rev()
        .filter(|m| m.sender_id == Some(sender))
        .find_map(|m| i32::try_from(m.id).ok().filter(|id| *id > 0))?;
    let peer = c.input_peer_for(chat)?;
    match sender {
        ChatId::User(user_id) => Some(enums::InputPeer::UserFromMessage(Box::new(
            types::InputPeerUserFromMessage {
                peer: Box::new(peer),
                msg_id,
                user_id,
            },
        ))),
        ChatId::Channel(channel_id) => Some(enums::InputPeer::ChannelFromMessage(Box::new(
            types::InputPeerChannelFromMessage {
                peer: Box::new(peer),
                msg_id,
                channel_id,
            },
        ))),
        _ => None,
    }
}

fn request_search_page(c: &mut TelegramClient, chat: ChatId) {
    let topic_id = c.topic_id();
    let peer = c.input_peer_for(chat);
    let sender = c
        .in_chat_search
        .as_ref()
        .and_then(|search| search.query.filters.sender);
    let from_id = sender.and_then(|id| search_sender(c, chat, id));
    let Some(search) = &mut c.in_chat_search else {
        return;
    };
    if !c.link.is_ready() {
        search.phase = SearchPhase::Offline;
        return;
    }
    let Some(peer) = peer.filter(|_| sender.is_none() || from_id.is_some()) else {
        search.phase = SearchPhase::Failed;
        return;
    };
    if !search.query.filters.dates.valid() {
        search.phase = SearchPhase::Failed;
        return;
    }
    let req = functions::messages::Search {
        peer,
        q: search.query.text.clone(),
        from_id,
        saved_peer_id: None,
        saved_reaction: None,
        top_msg_id: topic_id,
        filter: search.query.filters.kind.telegram(),
        min_date: search.query.filters.dates.min_date(),
        max_date: search.query.filters.dates.max_date(),
        offset_id: search.next_offset.map_or(0, core::num::NonZeroI32::get),
        add_offset: 0,
        limit: IN_CHAT_SEARCH_LIMIT,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    let rpc = PendingRpc::SearchChatMessages {
        chat,
        query: search.query.clone(),
    };
    search.phase = match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, rpc) {
        Ok(_) => SearchPhase::Loading,
        Err(_) => SearchPhase::Failed,
    };
}

pub(crate) fn on_chat_search_results(
    c: &mut TelegramClient,
    chat: ChatId,
    query: &crate::ChatQuery,
    body: &[u8],
) {
    if c.active_chat != Some(chat) {
        return;
    }
    if c.in_chat_search.as_ref().map(|s| &s.query) != Some(query) {
        return;
    }
    let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
        on_chat_search_error(c, chat, query);
        return;
    };
    let (messages, chats, users, total_count) = match resp {
        enums::messages::Messages::Messages(m) => {
            let count = m.messages.len() as u32;
            (m.messages, m.chats, m.users, count)
        }
        enums::messages::Messages::Slice(m) => {
            let count = u32::try_from(m.count.max(0)).unwrap_or(m.messages.len() as u32);
            (m.messages, m.chats, m.users, count)
        }
        enums::messages::Messages::ChannelMessages(m) => {
            let count = u32::try_from(m.count.max(0)).unwrap_or(m.messages.len() as u32);
            (m.messages, m.chats, m.users, count)
        }
        enums::messages::Messages::NotModified(_) => {
            on_chat_search_error(c, chat, query);
            return;
        }
    };
    sync::ingest_users_chats(c, &users, &chats);
    let now_secs = unix_time_secs() as i32;
    let mut hits = Vec::with_capacity(messages.len());
    for raw in &messages {
        if let Some(extracted) = extract_chat_message(raw, &c.users, &c.chats, now_secs) {
            if extracted.chat != chat {
                continue;
            }
            hits.push(ChatSearchHit {
                message_id: extracted.message.id,
                sender_name: extracted.message.sender_name.clone(),
                preview: message_preview(&extracted.message),
                time_label: extracted.message.time_label,
            });
        }
    }
    if let Some(search) = &mut c.in_chat_search {
        search.apply_page(hits, total_count);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_chat_search_error(c: &mut TelegramClient, chat: ChatId, query: &crate::ChatQuery) {
    if c.active_chat == Some(chat)
        && let Some(search) = c.in_chat_search.as_mut()
        && &search.query == query
    {
        search.phase = SearchPhase::Failed;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn cancel_jump(c: &mut TelegramClient) {
    c.pending_rpcs.retain(|_, rpc| {
        !matches!(
            rpc,
            PendingRpc::JumpToDate(_) | PendingRpc::JumpToMessage { .. }
        )
    });
    // A topic uses its regular history request to fetch a jump target. A newer
    // selection must not scroll to that old target when its page arrives.
    if let Some(topic) = &mut c.active_topic {
        topic.cancel_seek();
    }
    if c.jump_target_message_id.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn handle_jump_to_message(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if c.active_chat != Some(chat) {
        return;
    }
    cancel_jump(c);
    if let Some(topic) = &mut c.active_topic
        && !topic.contains(message_id)
    {
        if let Ok(id) = i32::try_from(message_id)
            && id > 0
        {
            topic.seek(Some(id));
            super::expressions::request_topic(c, chat);
        }
        return;
    }
    let already_loaded = match chat {
        ChatId::Secret(secret_id) => c
            .secret_messages
            .get(&secret_id)
            .is_some_and(|list| list.iter().any(|m| m.id == message_id)),
        other => c
            .messages
            .get(&other.stable_key())
            .is_some_and(|list| list.iter().any(|m| m.id == message_id)),
    };
    if already_loaded || chat.is_secret() {
        c.jump_target_message_id = Some(message_id);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let Ok(tl_id) = i32::try_from(message_id) else {
        return;
    };
    if tl_id <= 0 {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let req = functions::messages::GetHistory {
        peer,
        offset_id: tl_id.saturating_add(1),
        offset_date: 0,
        add_offset: CONTEXT_ADD_OFFSET,
        limit: CONTEXT_LIMIT,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::JumpToMessage {
            chat,
            target_id: message_id,
        },
    );
}

pub(crate) fn on_jump_history(c: &mut TelegramClient, chat: ChatId, target_id: i64, body: &[u8]) {
    let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
        return;
    };
    let (messages, chats, users) = match resp {
        enums::messages::Messages::Messages(m) => (m.messages, m.chats, m.users),
        enums::messages::Messages::Slice(m) => (m.messages, m.chats, m.users),
        enums::messages::Messages::ChannelMessages(m) => (m.messages, m.chats, m.users),
        enums::messages::Messages::NotModified(_) => return,
    };
    sync::ingest_users_chats(c, &users, &chats);
    let now_secs = unix_time_secs() as i32;
    for raw in &messages {
        sync::ingest_message(c, raw, now_secs, MessageOrigin::History);
    }
    if c.active_chat == Some(chat) {
        if c.messages
            .get(&chat.stable_key())
            .is_some_and(|rows| rows.iter().any(|row| row.id == target_id))
        {
            c.jump_target_message_id = Some(target_id);
        } else {
            c.status_banner = Some("Message unavailable in this chat".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}
