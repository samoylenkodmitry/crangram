//! Pinned messages banner/pin-unpin, in-chat message search, and jump-to-message history loading.

use core::cmp::Reverse;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{
    PendingRpc, TelegramClient,
    messaging::MessageOrigin,
    sync::{self, SyncNotify},
};
use crate::{
    model::{
        ChatId, ChatSearchHit, DirtySlices, InChatSearchState, MessagePinAction,
        PinnedMessageSummary,
    },
    updates::{extract_chat_message, message_preview},
};

const PINNED_FETCH_LIMIT: i32 = 20;
const IN_CHAT_SEARCH_LIMIT: i32 = 50;
const JUMP_CONTEXT_LIMIT: i32 = 40;
const JUMP_CONTEXT_ADD_OFFSET: i32 = -12;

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

pub(crate) fn handle_search_chat_messages(c: &mut TelegramClient, chat: ChatId, query: String) {
    let trimmed = query.trim().to_owned();
    if trimmed.is_empty() {
        c.in_chat_search = None;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let needle = trimmed.to_lowercase();
    let local_hits: Vec<ChatSearchHit> = match chat {
        ChatId::Secret(secret_id) => c
            .secret_messages
            .get(&secret_id)
            .map_or_default(|list| collect_local_hits(list, &needle)),
        other => c
            .messages
            .get(&other.stable_key())
            .map_or_default(|list| collect_local_hits(list, &needle)),
    };

    if chat.is_secret() {
        let total = local_hits.len() as u32;
        c.in_chat_search = Some(InChatSearchState {
            query: trimmed,
            loading: false,
            hits: local_hits,
            total_count: total,
        });
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }

    let local_total = local_hits.len() as u32;
    let Some(peer) = c.input_peer_for(chat) else {
        c.in_chat_search = Some(InChatSearchState {
            query: trimmed,
            loading: false,
            hits: local_hits,
            total_count: local_total,
        });
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    c.in_chat_search = Some(InChatSearchState {
        query: trimmed.clone(),
        loading: true,
        hits: local_hits,
        total_count: local_total,
    });
    let req = functions::messages::Search {
        peer,
        q: trimmed.clone(),
        from_id: None,
        saved_peer_id: None,
        saved_reaction: None,
        top_msg_id: None,
        filter: enums::MessagesFilter::InputMessagesFilterEmpty(types::InputMessagesFilterEmpty),
        min_date: 0,
        max_date: 0,
        offset_id: 0,
        add_offset: 0,
        limit: IN_CHAT_SEARCH_LIMIT,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::SearchChatMessages {
            chat,
            query: trimmed,
        },
    );
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_chat_search_results(
    c: &mut TelegramClient,
    chat: ChatId,
    query: &str,
    body: &[u8],
) {
    if c.active_chat != Some(chat) {
        return;
    }
    if c.in_chat_search.as_ref().map(|s| s.query.as_str()) != Some(query) {
        return;
    }
    let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
        if let Some(search) = c.in_chat_search.as_mut() {
            search.loading = false;
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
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
            if let Some(search) = c.in_chat_search.as_mut() {
                search.loading = false;
                c.mark_dirty_slices(DirtySlices::MESSAGES);
            }
            return;
        }
    };
    sync::ingest_users_chats(c, &users, &chats);
    let now_secs = unix_time_secs() as i32;
    let mut hits = Vec::with_capacity(messages.len());
    for raw in &messages {
        if let Some(extracted) = extract_chat_message(raw, &c.users, &c.chats, now_secs) {
            hits.push(ChatSearchHit {
                message_id: extracted.message.id,
                sender_name: extracted.message.sender_name.clone(),
                preview: message_preview(&extracted.message),
                time_label: extracted.message.time_label,
            });
        }
    }
    hits.sort_by_key(|a| Reverse(a.message_id));
    c.in_chat_search = Some(InChatSearchState {
        query: query.to_owned(),
        loading: false,
        total_count: total_count.max(hits.len() as u32),
        hits,
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_chat_search_error(c: &mut TelegramClient, chat: ChatId, query: &str) {
    if c.active_chat == Some(chat)
        && let Some(search) = c.in_chat_search.as_mut()
        && search.query == query
    {
        search.loading = false;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn handle_jump_to_message(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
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
        add_offset: JUMP_CONTEXT_ADD_OFFSET,
        limit: JUMP_CONTEXT_LIMIT,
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
        sync::ingest_message(c, raw, now_secs, SyncNotify::Silent, MessageOrigin::History);
    }
    if c.active_chat == Some(chat) {
        c.jump_target_message_id = Some(target_id);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

fn collect_local_hits(list: &[crate::model::ChatMessage], needle: &str) -> Vec<ChatSearchHit> {
    let mut hits: Vec<ChatSearchHit> = list
        .iter()
        .rev()
        .filter(|m| !m.is_service && message_matches_query(m, needle))
        .take(IN_CHAT_SEARCH_LIMIT as usize)
        .map(|m| ChatSearchHit {
            message_id: m.id,
            sender_name: m.sender_name.clone(),
            preview: message_preview(m),
            time_label: m.time_label.clone(),
        })
        .collect();
    hits.sort_by_key(|a| Reverse(a.message_id));
    hits
}

fn message_matches_query(msg: &crate::model::ChatMessage, needle: &str) -> bool {
    if msg.text.to_lowercase().contains(needle) {
        return true;
    }
    message_preview(msg).to_lowercase().contains(needle)
}
