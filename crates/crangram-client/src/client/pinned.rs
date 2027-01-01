//! Topic-scoped pinned messages list, pagination, permission-aware unpin-all,
//! rollback on server rejection, and local banner dismissal.

use core::num::NonZeroI32;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, sync};
use crate::{
    model::{ChatId, DirtySlices, MessagePinAction, PinnedMessageSummary, SearchPhase},
    pinned::{PinnedBucket, PinnedListState, PinnedScope},
    updates::message_preview,
};

const PINNED_FETCH_LIMIT: i32 = 20;
const MAX_UNPIN_ALL_CHUNKS: u16 = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FetchMode {
    Initial,
    Refresh,
    Older,
}

#[derive(Clone, Debug)]
pub(crate) struct PinRollback {
    chat: ChatId,
    scope: PinnedScope,
    message_id: i64,
    action: MessagePinAction,
    previous_item: Option<PinnedMessageSummary>,
    previous_msg_pinned: Option<bool>,
    previous_total_count: u32,
    previous_dismissed_head_id: Option<i64>,
}

pub(crate) fn can_pin_in(c: &TelegramClient, chat: ChatId) -> bool {
    match chat {
        ChatId::Secret(_) => false,
        ChatId::User(uid) => c.users.get(&uid).is_none_or(|user| user.can_pin),
        ChatId::Group(id) | ChatId::Channel(id) => c.chats.get(&id).is_some_and(|rec| rec.can_pin),
    }
}

pub(crate) fn snapshot(
    c: &TelegramClient,
    chat: Option<ChatId>,
    topic_id: Option<i32>,
) -> (Vec<PinnedMessageSummary>, PinnedListState) {
    let Some(chat) = chat else {
        return (Vec::new(), PinnedListState::default());
    };
    let can_pin = can_pin_in(c, chat);
    if chat.is_secret() {
        return (
            Vec::new(),
            PinnedListState {
                can_pin: false,
                ..PinnedListState::default()
            },
        );
    }
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    match c.pinned_messages.get(&scope) {
        Some(bucket) => (bucket.items.clone(), bucket.to_state(can_pin)),
        None => (
            Vec::new(),
            PinnedListState {
                can_pin,
                ..PinnedListState::default()
            },
        ),
    }
}

pub(crate) fn ensure_loaded(c: &mut TelegramClient, chat: ChatId, topic_id: Option<i32>) {
    fetch_page(c, chat, topic_id, FetchMode::Initial);
}

pub(crate) fn refresh(c: &mut TelegramClient, chat: ChatId) {
    let topic_id = active_topic_for(c, chat);
    fetch_page(c, chat, topic_id, FetchMode::Refresh);
}

pub(crate) fn load_older(c: &mut TelegramClient, chat: ChatId) {
    let topic_id = active_topic_for(c, chat);
    fetch_page(c, chat, topic_id, FetchMode::Older);
}

fn active_topic_for(c: &TelegramClient, chat: ChatId) -> Option<i32> {
    (c.active_chat == Some(chat))
        .then(|| c.topic_id())
        .flatten()
}

fn fetch_page(c: &mut TelegramClient, chat: ChatId, topic_id: Option<i32>, mode: FetchMode) {
    if chat.is_secret() {
        return;
    }
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    if mode == FetchMode::Initial && c.pinned_loaded.contains(&scope) {
        return;
    }
    let already_loading = c
        .pinned_messages
        .get(&scope)
        .is_some_and(|bucket| bucket.phase == SearchPhase::Loading);
    if already_loading && mode != FetchMode::Refresh {
        return;
    }
    let offset_id = match mode {
        FetchMode::Initial | FetchMode::Refresh => 0,
        FetchMode::Older => {
            if let Some(bucket) = c.pinned_messages.get(&scope) {
                if let Some(next) = bucket.next_offset {
                    next.get()
                } else if bucket.items.is_empty()
                    && matches!(bucket.phase, SearchPhase::Failed | SearchPhase::Offline)
                {
                    0
                } else {
                    return;
                }
            } else {
                0
            }
        }
    };
    if !c.link.is_ready() {
        let bucket = c.pinned_messages.entry(scope).or_default();
        bucket.phase = SearchPhase::Offline;
        bucket.error = Some("Reconnect to load pinned messages".to_owned());
        mark_active_dirty(c, chat, topic_id);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        let bucket = c.pinned_messages.entry(scope).or_default();
        bucket.phase = SearchPhase::Failed;
        bucket.error = Some("Could not access this chat's pinned messages".to_owned());
        mark_active_dirty(c, chat, topic_id);
        return;
    };
    c.pending_rpcs.retain(|_, rpc| {
        !matches!(
            rpc,
            PendingRpc::LoadPinnedMessages {
                chat: pending_chat,
                topic_id: pending_topic,
                ..
            } if *pending_chat == chat && *pending_topic == topic_id
        )
    });
    let req = functions::messages::Search {
        peer,
        q: String::new(),
        from_id: None,
        saved_peer_id: None,
        saved_reaction: None,
        top_msg_id: topic_id,
        filter: enums::MessagesFilter::InputMessagesFilterPinned(types::InputMessagesFilterPinned),
        min_date: 0,
        max_date: 0,
        offset_id,
        add_offset: 0,
        limit: PINNED_FETCH_LIMIT,
        max_id: 0,
        min_id: 0,
        hash: 0,
    };
    let pending = PendingRpc::LoadPinnedMessages {
        chat,
        topic_id,
        offset_id,
    };
    let sent = super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending);
    let bucket = c.pinned_messages.entry(scope).or_default();
    match sent {
        Ok(_) => {
            bucket.phase = SearchPhase::Loading;
            bucket.error = None;
        }
        Err(reason) => {
            bucket.phase = SearchPhase::Failed;
            bucket.error = Some(reason);
        }
    }
    mark_active_dirty(c, chat, topic_id);
}

pub(crate) fn on_page(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    offset_id: i32,
    body: &[u8],
) {
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
        on_load_error(
            c,
            chat,
            topic_id,
            &RpcErrorInfo {
                code: 0,
                message: "INVALID_RESPONSE".to_owned(),
            },
        );
        return;
    };
    let (messages, chats, users, reported_total, complete) = match resp {
        enums::messages::Messages::Messages(m) => {
            let count = m.messages.len() as u32;
            (m.messages, m.chats, m.users, count, true)
        }
        enums::messages::Messages::Slice(m) => {
            let count = u32::try_from(m.count.max(0)).unwrap_or(m.messages.len() as u32);
            (m.messages, m.chats, m.users, count, false)
        }
        enums::messages::Messages::ChannelMessages(m) => {
            let count = u32::try_from(m.count.max(0)).unwrap_or(m.messages.len() as u32);
            (m.messages, m.chats, m.users, count, false)
        }
        enums::messages::Messages::NotModified(_) => {
            if let Some(bucket) = c.pinned_messages.get_mut(&scope) {
                bucket.phase = SearchPhase::Ready;
                bucket.error = None;
            }
            mark_active_dirty(c, chat, topic_id);
            return;
        }
    };
    sync::ingest_users_chats(c, &users, &chats);
    let now_secs = unix_time_secs() as i32;
    let key = chat.stable_key();
    let mut page_items = Vec::with_capacity(messages.len());
    let mut min_id: Option<i32> = None;
    for raw in &messages {
        if let Some(raw_id) = raw_message_id(raw) {
            min_id = Some(min_id.map_or(raw_id, |prev| prev.min(raw_id)));
        }
        if let Some(extracted) = crate::client::sync::visible_message(c, raw, now_secs) {
            let msg_id = extracted.message.id;
            page_items.push(PinnedMessageSummary {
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
    let page_empty = messages.is_empty();
    let bucket = c.pinned_messages.entry(scope).or_default();
    let prev_len = bucket.items.len();
    if offset_id == 0 {
        bucket.items = page_items;
    } else {
        bucket.items.extend(page_items);
    }
    bucket.sort_and_dedup();
    let loaded_count = bucket.items.len() as u32;
    let made_progress = offset_id == 0 || bucket.items.len() > prev_len;
    let has_more = !complete
        && !page_empty
        && made_progress
        && loaded_count < reported_total
        && min_id.is_some_and(|id| id > 0 && (offset_id == 0 || id < offset_id));
    bucket.next_offset = if has_more {
        min_id.and_then(NonZeroI32::new)
    } else {
        None
    };
    bucket.total_count = if has_more {
        reported_total.max(loaded_count)
    } else {
        loaded_count
    };
    bucket.phase = SearchPhase::Ready;
    bucket.error = None;
    c.pinned_loaded.insert(scope);
    mark_active_dirty(c, chat, topic_id);
}

pub(crate) fn on_load_error(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    error: &RpcErrorInfo,
) {
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    let bucket = c.pinned_messages.entry(scope).or_default();
    bucket.phase = SearchPhase::Failed;
    bucket.error = Some(friendly_pin_error(error));
    mark_active_dirty(c, chat, topic_id);
}

pub(crate) fn update_pin(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    action: MessagePinAction,
) {
    if chat.is_secret() {
        return;
    }
    let topic_id = active_topic_for(c, chat);
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    if !can_pin_in(c, chat) {
        let bucket = c.pinned_messages.entry(scope).or_default();
        bucket.error = Some("You don't have permission to manage pinned messages here".to_owned());
        mark_active_dirty(c, chat, topic_id);
        return;
    }
    let Ok(tl_id) = i32::try_from(message_id) else {
        return;
    };
    if tl_id <= 0 {
        return;
    }
    if !c.link.is_ready() {
        let bucket = c.pinned_messages.entry(scope).or_default();
        bucket.error = Some("Reconnect to update pinned messages".to_owned());
        mark_active_dirty(c, chat, topic_id);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        let bucket = c.pinned_messages.entry(scope).or_default();
        bucket.error = Some("Could not access this chat to update pinned messages".to_owned());
        mark_active_dirty(c, chat, topic_id);
        return;
    };
    let previous_msg_pinned = c
        .messages
        .get(&chat.stable_key())
        .and_then(|list| list.iter().find(|m| m.id == message_id).map(|m| m.pinned));
    let (previous_item, previous_total_count, previous_dismissed_head_id) = c
        .pinned_messages
        .get(&scope)
        .map_or((None, 0, None), |bucket| {
            (
                bucket
                    .items
                    .iter()
                    .find(|item| item.message_id == message_id)
                    .cloned(),
                bucket.total_count,
                bucket.dismissed_head_id,
            )
        });
    let rollback = PinRollback {
        chat,
        scope,
        message_id,
        action,
        previous_item,
        previous_msg_pinned,
        previous_total_count,
        previous_dismissed_head_id,
    };
    let req = functions::messages::UpdatePinnedMessage {
        silent: false,
        unpin: action == MessagePinAction::Unpin,
        pm_oneside: false,
        peer,
        id: tl_id,
    };
    match super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UpdatePinnedMessage(rollback),
    ) {
        Ok(_) => {
            if let Some(bucket) = c.pinned_messages.get_mut(&scope) {
                bucket.error = None;
            }
            apply_pin_change(c, chat, &[tl_id], action);
        }
        Err(reason) => {
            let bucket = c.pinned_messages.entry(scope).or_default();
            bucket.error = Some(reason);
            mark_active_dirty(c, chat, topic_id);
        }
    }
}

pub(crate) fn on_update_pin_result(
    c: &mut TelegramClient,
    rollback: &PinRollback,
    body: &[u8],
    now_ms: u64,
) {
    if let Some(bucket) = c.pinned_messages.get_mut(&rollback.scope) {
        bucket.error = None;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    mark_active_dirty(c, rollback.chat, rollback.scope.topic_id);
}

pub(crate) fn on_update_pin_error(
    c: &mut TelegramClient,
    rollback: PinRollback,
    error: &RpcErrorInfo,
) {
    let key = rollback.chat.stable_key();
    if let Some(prev_pinned) = rollback.previous_msg_pinned
        && let Some(list) = c.messages.get_mut(&key)
        && let Some(msg) = list.iter_mut().find(|m| m.id == rollback.message_id)
    {
        msg.pinned = prev_pinned;
    }
    let bucket = c.pinned_messages.entry(rollback.scope).or_default();
    match rollback.action {
        MessagePinAction::Pin => {
            if rollback.previous_item.is_none() {
                bucket
                    .items
                    .retain(|item| item.message_id != rollback.message_id);
            }
        }
        MessagePinAction::Unpin => {
            if let Some(item) = rollback.previous_item
                && !bucket
                    .items
                    .iter()
                    .any(|existing| existing.message_id == item.message_id)
            {
                bucket.items.push(item);
            }
        }
    }
    bucket.sort_and_dedup();
    bucket.total_count = rollback.previous_total_count.max(bucket.items.len() as u32);
    bucket.dismissed_head_id = rollback.previous_dismissed_head_id;
    bucket.error = Some(friendly_pin_error(error));
    mark_active_dirty(c, rollback.chat, rollback.scope.topic_id);
}

pub(crate) fn unpin_all(c: &mut TelegramClient, chat: ChatId) {
    if chat.is_secret() {
        return;
    }
    let topic_id = active_topic_for(c, chat);
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    if !can_pin_in(c, chat) {
        let bucket = c.pinned_messages.entry(scope).or_default();
        bucket.error = Some("You don't have permission to unpin messages here".to_owned());
        mark_active_dirty(c, chat, topic_id);
        return;
    }
    if c.pinned_messages
        .get(&scope)
        .is_some_and(|bucket| bucket.unpinning_all)
    {
        return;
    }
    if !c.link.is_ready() {
        let bucket = c.pinned_messages.entry(scope).or_default();
        bucket.error = Some("Reconnect to unpin all messages".to_owned());
        mark_active_dirty(c, chat, topic_id);
        return;
    }
    dispatch_unpin_all_chunk(c, chat, topic_id, 0);
}

fn dispatch_unpin_all_chunk(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    step: u16,
) {
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    let Some(peer) = c.input_peer_for(chat) else {
        let bucket = c.pinned_messages.entry(scope).or_default();
        bucket.unpinning_all = false;
        bucket.error = Some("Could not access this chat to unpin all messages".to_owned());
        mark_active_dirty(c, chat, topic_id);
        return;
    };
    let req = functions::messages::UnpinAllMessages {
        peer,
        top_msg_id: topic_id,
        saved_peer_id: None,
    };
    let pending = PendingRpc::UnpinAllMessages {
        chat,
        topic_id,
        step,
    };
    match super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending) {
        Ok(_) => {
            let bucket = c.pinned_messages.entry(scope).or_default();
            bucket.unpinning_all = true;
            bucket.error = None;
        }
        Err(reason) => {
            let bucket = c.pinned_messages.entry(scope).or_default();
            bucket.unpinning_all = false;
            bucket.error = Some(reason);
        }
    }
    mark_active_dirty(c, chat, topic_id);
}

pub(crate) fn on_unpin_all_result(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    step: u16,
    body: &[u8],
) {
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    let Ok(hist) = types::messages::AffectedHistory::from_bytes(body) else {
        on_unpin_all_error(
            c,
            chat,
            topic_id,
            step,
            &RpcErrorInfo {
                code: 0,
                message: "INVALID_RESPONSE".to_owned(),
            },
        );
        return;
    };
    match chat {
        ChatId::Channel(channel_id) => sync::record_channel_pts(c, channel_id, hist.pts),
        _ => c.sync.apply_pts(hist.pts),
    }
    if hist.offset > 0 && step.saturating_add(1) < MAX_UNPIN_ALL_CHUNKS {
        dispatch_unpin_all_chunk(c, chat, topic_id, step.saturating_add(1));
        return;
    }
    let key = chat.stable_key();
    let cleared_ids: Vec<i64> = c
        .pinned_messages
        .get(&scope)
        .map_or_else(Vec::new, |bucket| {
            bucket.items.iter().map(|item| item.message_id).collect()
        });
    if let Some(list) = c.messages.get_mut(&key) {
        if topic_id.is_none() {
            for msg in list {
                msg.pinned = false;
            }
        } else {
            let active_topic = c
                .active_topic
                .as_ref()
                .filter(|topic| topic.chat == chat && Some(topic.topic_id) == topic_id);
            for msg in list {
                if cleared_ids.contains(&msg.id)
                    || active_topic.is_some_and(|topic| topic.contains(msg.id))
                {
                    msg.pinned = false;
                }
            }
        }
    }
    if topic_id.is_none() {
        for (bucket_scope, bucket) in &mut c.pinned_messages {
            if bucket_scope.chat_key == key {
                clear_bucket(bucket);
            }
        }
    } else {
        if let Some(bucket) = c.pinned_messages.get_mut(&scope) {
            clear_bucket(bucket);
        }
        let parent_scope = PinnedScope::new(key, None);
        if !cleared_ids.is_empty()
            && let Some(parent) = c.pinned_messages.get_mut(&parent_scope)
        {
            let before = parent.items.len();
            parent
                .items
                .retain(|item| !cleared_ids.contains(&item.message_id));
            let removed = (before - parent.items.len()) as u32;
            parent.total_count = parent
                .total_count
                .saturating_sub(removed)
                .max(parent.items.len() as u32);
            if parent.items.is_empty() {
                parent.dismissed_head_id = None;
            }
        }
    }
    c.pinned_loaded.insert(scope);
    mark_active_dirty(c, chat, topic_id);
}

pub(crate) fn on_unpin_all_error(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    step: u16,
    error: &RpcErrorInfo,
) {
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    let bucket = c.pinned_messages.entry(scope).or_default();
    bucket.unpinning_all = false;
    bucket.error = Some(friendly_pin_error(error));
    mark_active_dirty(c, chat, topic_id);
    if step > 0 {
        // Earlier chunks already unpinned some messages on Telegram; resync from page 0.
        c.pinned_loaded.remove(&scope);
    }
}

pub(crate) fn dismiss_banner(c: &mut TelegramClient, chat: ChatId) {
    if chat.is_secret() {
        return;
    }
    let topic_id = active_topic_for(c, chat);
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    if let Some(bucket) = c.pinned_messages.get_mut(&scope)
        && let Some(head_id) = bucket.items.first().map(|item| item.message_id)
    {
        bucket.dismissed_head_id = Some(head_id);
        mark_active_dirty(c, chat, topic_id);
    }
}

pub(crate) fn restore_banner(c: &mut TelegramClient, chat: ChatId) {
    if chat.is_secret() {
        return;
    }
    let topic_id = active_topic_for(c, chat);
    let scope = PinnedScope::new(chat.stable_key(), topic_id);
    if let Some(bucket) = c.pinned_messages.get_mut(&scope)
        && bucket.dismissed_head_id.take().is_some()
    {
        mark_active_dirty(c, chat, topic_id);
    }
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
    let mut missing_from_cache = false;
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
            } else if pinned_flag {
                missing_from_cache = true;
            }
        }
    } else if pinned_flag && !message_ids.is_empty() {
        missing_from_cache = true;
    }

    if pinned_flag {
        let mut target_scopes = vec![PinnedScope::new(key, None)];
        if let Some(topic) = c.active_topic.as_ref().filter(|topic| topic.chat == chat)
            && message_ids.iter().any(|&id| topic.contains(i64::from(id)))
        {
            target_scopes.push(PinnedScope::new(key, Some(topic.topic_id)));
        }
        for scope in target_scopes {
            let bucket = c.pinned_messages.entry(scope).or_default();
            let mut added = 0_u32;
            for item in &newly_pinned {
                if !bucket
                    .items
                    .iter()
                    .any(|existing| existing.message_id == item.message_id)
                {
                    bucket.items.push(item.clone());
                    added = added.saturating_add(1);
                }
            }
            bucket.sort_and_dedup();
            bucket.total_count = bucket
                .total_count
                .saturating_add(added)
                .max(bucket.items.len() as u32);
        }
        if missing_from_cache && c.active_chat == Some(chat) {
            let active_topic = c.topic_id();
            c.pinned_loaded.remove(&PinnedScope::new(key, active_topic));
            fetch_page(c, chat, active_topic, FetchMode::Refresh);
        }
    } else {
        for (scope, bucket) in &mut c.pinned_messages {
            if scope.chat_key != key {
                continue;
            }
            let before = bucket.items.len();
            bucket
                .items
                .retain(|item| !message_ids.contains(&(item.message_id as i32)));
            let removed = (before - bucket.items.len()) as u32;
            bucket.total_count = bucket
                .total_count
                .saturating_sub(removed)
                .max(bucket.items.len() as u32);
            if bucket.items.is_empty() {
                bucket.dismissed_head_id = None;
            }
        }
    }

    if c.active_chat == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn disconnect(c: &mut TelegramClient) {
    let mut active_changed = false;
    let active_scope = c
        .active_chat
        .map(|chat| PinnedScope::new(chat.stable_key(), c.topic_id()));
    for (&scope, bucket) in &mut c.pinned_messages {
        let mut changed = false;
        if bucket.phase == SearchPhase::Loading {
            bucket.phase = SearchPhase::Offline;
            bucket.error = Some("Reconnect to load pinned messages".to_owned());
            changed = true;
        }
        if bucket.unpinning_all {
            bucket.unpinning_all = false;
            bucket.error = Some("Connection lost while unpinning messages".to_owned());
            changed = true;
        }
        if changed && active_scope == Some(scope) {
            active_changed = true;
        }
    }
    if active_changed {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn clear_chat(c: &mut TelegramClient, chat_key: i64) {
    c.pinned_messages
        .retain(|scope, _| scope.chat_key != chat_key);
    c.pinned_loaded.retain(|scope| scope.chat_key != chat_key);
}

pub(crate) fn prune_chat_ids(c: &mut TelegramClient, chat_key: i64, removed_ids: &[i64]) {
    if removed_ids.is_empty() {
        return;
    }
    prune_matching(c, |key, id| key == chat_key && removed_ids.contains(&id));
}

pub(super) fn prune_matching(c: &mut TelegramClient, removed: impl Fn(i64, i64) -> bool) {
    for (scope, bucket) in &mut c.pinned_messages {
        let before = bucket.items.len();
        bucket
            .items
            .retain(|msg| !removed(scope.chat_key, msg.message_id));
        let removed = before.saturating_sub(bucket.items.len());
        bucket.total_count = bucket.total_count.saturating_sub(removed as u32);
    }
}

fn clear_bucket(bucket: &mut PinnedBucket) {
    bucket.items.clear();
    bucket.total_count = 0;
    bucket.next_offset = None;
    bucket.dismissed_head_id = None;
    bucket.unpinning_all = false;
    bucket.phase = SearchPhase::Ready;
    bucket.error = None;
}

fn mark_active_dirty(c: &mut TelegramClient, chat: ChatId, topic_id: Option<i32>) {
    if c.active_chat == Some(chat) && c.topic_id() == topic_id {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

fn raw_message_id(raw: &enums::Message) -> Option<i32> {
    match raw {
        enums::Message::Message(m) => Some(m.id),
        enums::Message::Service(m) => Some(m.id),
        enums::Message::Empty(m) => Some(m.id),
    }
}

fn friendly_pin_error(error: &RpcErrorInfo) -> String {
    match error.message.as_str() {
        "CHAT_ADMIN_REQUIRED" | "CHAT_WRITE_FORBIDDEN" | "PIN_RESTRICTED" => {
            "You don't have permission to manage pinned messages here".to_owned()
        }
        "MESSAGE_ID_INVALID" | "MESSAGE_NOT_MODIFIED" => {
            "That message can no longer be pinned or unpinned".to_owned()
        }
        "CHANNEL_PRIVATE" | "PEER_ID_INVALID" => {
            "Pinned messages are unavailable in this chat".to_owned()
        }
        other if other.starts_with("FLOOD_WAIT_") => {
            "Telegram asked to slow down. Try again shortly".to_owned()
        }
        _ => format!("Pinned messages request failed: {}", error.message),
    }
}
