//! Unread mentions and unread reactions discovery, sequential jump queues,
//! multi-chunk bulk read clearing, and cross-device read state sync.

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, chat_tools, messaging::MessageOrigin, sync};
use crate::{
    model::{ChatId, DirtySlices, ForumTopicSummary, MessageAttachment},
    unread_alerts::{UnreadAlertBucket, UnreadAlertKind, UnreadAlertScope, UnreadAlertsState},
};

const ALERT_PAGE_LIMIT: i32 = 20;
const MAX_READ_CHUNKS: u16 = 64;

pub(crate) fn snapshot(
    c: &TelegramClient,
    chat: Option<ChatId>,
    topic_id: Option<i32>,
) -> UnreadAlertsState {
    let Some(chat) = chat else {
        return UnreadAlertsState::default();
    };
    if chat.is_secret() {
        return UnreadAlertsState::default();
    }
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    c.unread_alerts
        .get(&scope)
        .map_or_else(UnreadAlertsState::default, UnreadAlertBucket::to_state)
}

pub(crate) fn sync_dialog_counts(
    c: &mut TelegramClient,
    chat: ChatId,
    mentions: u32,
    reactions: u32,
) {
    if chat.is_secret() {
        return;
    }
    let scope = UnreadAlertScope::new(chat.stable_key(), None);
    let bucket = c.unread_alerts.entry(scope).or_default();
    bucket.mentions_count = mentions;
    bucket.reactions_count = reactions;
    if mentions == 0 {
        bucket.mention_ids.clear();
        bucket.known_mentions.clear();
    }
    if reactions == 0 {
        c.posted_alerts.reactions.read(chat, None);
        bucket.reaction_ids.clear();
        bucket.known_reactions.clear();
        bucket.reactions_next_offset = 0;
    }
}

pub(crate) fn sync_forum_topics(c: &mut TelegramClient, chat: ChatId, rows: &[ForumTopicSummary]) {
    if chat.is_secret() {
        return;
    }
    let key = chat.stable_key();
    for row in rows {
        let scope = UnreadAlertScope::new(key, Some(row.id));
        let bucket = c.unread_alerts.entry(scope).or_default();
        bucket.mentions_count = row.unread_mentions_count;
        bucket.reactions_count = row.unread_reactions_count;
        if row.unread_mentions_count == 0 {
            bucket.mention_ids.clear();
            bucket.known_mentions.clear();
        }
        if row.unread_reactions_count == 0 {
            c.posted_alerts.reactions.read(chat, Some(row.id));
            bucket.reaction_ids.clear();
            bucket.known_reactions.clear();
            bucket.reactions_next_offset = 0;
        }
    }
}

pub(crate) fn observe_live_message(
    c: &mut TelegramClient,
    raw: &enums::Message,
    chat: ChatId,
    topic_id: Option<i32>,
) {
    if chat.is_secret() {
        return;
    }
    let enums::Message::Message(msg) = raw else {
        return;
    };
    if msg.out || !msg.mentioned || !msg.media_unread || msg.id <= 0 {
        return;
    }
    let key = chat.stable_key();
    let mut scopes = vec![UnreadAlertScope::new(key, None)];
    if let Some(tid) = topic_id {
        scopes.push(UnreadAlertScope::new(key, Some(tid)));
    }
    let mut changed_any = false;
    for scope in scopes {
        let bucket = c.unread_alerts.entry(scope).or_default();
        if bucket.known_mentions.insert(msg.id) {
            if !bucket.mention_ids.contains(&msg.id) {
                bucket.mention_ids.push_front(msg.id);
            }
            bucket.mentions_count = bucket
                .mentions_count
                .saturating_add(1)
                .max(bucket.mention_ids.len() as u32);
            changed_any = true;
            sync_counts_to_rows(c, chat, scope.topic_id);
        }
    }
    if changed_any {
        mark_dirty_for(c, chat);
    }
}

fn reaction_thread(c: &TelegramClient, chat: ChatId, root: Option<i32>) -> Option<i32> {
    if matches!(chat, ChatId::Channel(id) if c.chats.get(&id).is_some_and(|row| row.is_forum)) {
        Some(
            root.filter(|id| *id > 0)
                .unwrap_or(crate::TopicHistory::GENERAL),
        )
    } else {
        root
    }
}

pub(crate) fn observe_reactions_update(
    c: &mut TelegramClient,
    chat: ChatId,
    top_msg_id: Option<i32>,
    msg_id: i32,
    reactions: &types::MessageReactions,
) {
    if chat.is_secret() || msg_id <= 0 {
        return;
    }
    let top_msg_id = reaction_thread(c, chat, top_msg_id);
    let has_unread = reactions
        .recent_reactions
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|r| r.unread && !r.my);
    let key = chat.stable_key();
    let dialog_scope = UnreadAlertScope::new(key, None);
    let first = !c
        .unread_alerts
        .get(&dialog_scope)
        .is_some_and(|slot| slot.known_reactions.contains(&msg_id));
    if !has_unread {
        c.posted_alerts.reactions.dismiss(chat, msg_id);
    } else if first || c.posted_alerts.reactions.waiting_for(chat, msg_id) {
        super::reaction_alerts::incoming(c, chat, top_msg_id, msg_id, reactions);
    }
    let mut scopes = vec![dialog_scope];
    if let Some(tid) = top_msg_id {
        scopes.push(UnreadAlertScope::new(key, Some(tid)));
    }
    let mut changed_any = false;
    for scope in scopes {
        let bucket = c.unread_alerts.entry(scope).or_default();
        if has_unread {
            if bucket.known_reactions.insert(msg_id) {
                if !bucket.reaction_ids.contains(&msg_id) {
                    bucket.reaction_ids.push_front(msg_id);
                }
                bucket.reactions_count = bucket
                    .reactions_count
                    .saturating_add(1)
                    .max(bucket.reaction_ids.len() as u32);
                changed_any = true;
                sync_counts_to_rows(c, chat, scope.topic_id);
            }
        } else {
            let was_known = bucket.known_reactions.remove(&msg_id);
            let before = bucket.reaction_ids.len();
            bucket.reaction_ids.retain(|&id| id != msg_id);
            if was_known || bucket.reaction_ids.len() < before {
                bucket.reactions_count = bucket
                    .reactions_count
                    .saturating_sub(1)
                    .max(bucket.reaction_ids.len() as u32);
                if bucket.reactions_count == 0 {
                    bucket.reactions_next_offset = 0;
                }
                changed_any = true;
                sync_counts_to_rows(c, chat, scope.topic_id);
            }
        }
    }
    if changed_any {
        mark_dirty_for(c, chat);
    }
}

pub(crate) fn on_read_messages_contents(c: &mut TelegramClient, message_ids: &[i32]) {
    if message_ids.is_empty() {
        return;
    }
    let mut updated_chats = Vec::new();
    let scopes: Vec<UnreadAlertScope> = c
        .unread_alerts
        .keys()
        .copied()
        .filter(|scope| scope.chat_key >= 0 && scope.topic_id.is_none())
        .collect();
    for scope in scopes {
        let mut decrements = 0_u32;
        for &msg_id in message_ids {
            let Some(bucket) = c.unread_alerts.get_mut(&scope) else {
                continue;
            };
            let was_known = bucket.known_mentions.remove(&msg_id);
            let before = bucket.mention_ids.len();
            bucket.mention_ids.retain(|&id| id != msg_id);
            if was_known || bucket.mention_ids.len() < before {
                decrements = decrements.saturating_add(1);
                continue;
            }
            if bucket.mentions_count > 0
                && is_loaded_in_chat(c, scope.chat_key, msg_id)
                && !is_voice_or_round_video(c, scope.chat_key, msg_id)
            {
                decrements = decrements.saturating_add(1);
            }
        }
        if decrements > 0
            && let Some(bucket) = c.unread_alerts.get_mut(&scope)
        {
            bucket.mentions_count = bucket
                .mentions_count
                .saturating_sub(decrements)
                .max(bucket.mention_ids.len() as u32);
            if let Some(chat) = chat_for_key(c, scope.chat_key) {
                updated_chats.push((chat, scope.topic_id));
            }
        }
    }
    for (chat, topic_id) in updated_chats {
        sync_counts_to_rows(c, chat, topic_id);
        mark_dirty_for(c, chat);
    }
}

pub(crate) fn on_channel_read_messages_contents(
    c: &mut TelegramClient,
    channel_id: i64,
    top_msg_id: Option<i32>,
    message_ids: &[i32],
) {
    if message_ids.is_empty() {
        return;
    }
    let chat = ChatId::Channel(channel_id);
    let top_msg_id = reaction_thread(c, chat, top_msg_id);
    let key = chat.stable_key();
    let mut scopes = vec![UnreadAlertScope::new(key, None)];
    if let Some(tid) = top_msg_id {
        scopes.push(UnreadAlertScope::new(key, Some(tid)));
    }
    let mut changed = false;
    for scope in scopes {
        let mut decrements = 0_u32;
        for &msg_id in message_ids {
            let Some(bucket) = c.unread_alerts.get_mut(&scope) else {
                continue;
            };
            let was_known = bucket.known_mentions.remove(&msg_id);
            let before = bucket.mention_ids.len();
            bucket.mention_ids.retain(|&id| id != msg_id);
            if was_known
                || bucket.mention_ids.len() < before
                || (bucket.mentions_count > 0 && !is_voice_or_round_video(c, key, msg_id))
            {
                decrements = decrements.saturating_add(1);
            }
        }
        if decrements > 0
            && let Some(bucket) = c.unread_alerts.get_mut(&scope)
        {
            bucket.mentions_count = bucket
                .mentions_count
                .saturating_sub(decrements)
                .max(bucket.mention_ids.len() as u32);
            sync_counts_to_rows(c, chat, scope.topic_id);
            changed = true;
        }
    }
    if changed {
        mark_dirty_for(c, chat);
    }
}

pub(crate) fn jump_next(c: &mut TelegramClient, chat: ChatId, kind: UnreadAlertKind) {
    if chat.is_secret() {
        return;
    }
    let topic_id = active_topic_for(c, chat);
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    if c.unread_alerts
        .get(&scope)
        .is_some_and(|bucket| bucket.is_busy(kind))
    {
        return;
    }
    let queued_id = c
        .unread_alerts
        .get_mut(&scope)
        .and_then(|bucket| match kind {
            UnreadAlertKind::Mentions => bucket.mention_ids.pop_front(),
            UnreadAlertKind::Reactions => bucket.reaction_ids.pop_front(),
        });
    if let Some(msg_id) = queued_id {
        visit_alert_message(c, chat, topic_id, kind, msg_id);
        return;
    }
    let remaining = c.unread_alerts.get(&scope).map_or(0, |bucket| match kind {
        UnreadAlertKind::Mentions => bucket.mentions_count,
        UnreadAlertKind::Reactions => bucket.reactions_count,
    });
    if remaining == 0 {
        return;
    }
    if !c.link.is_ready() {
        let bucket = c.unread_alerts.entry(scope).or_default();
        bucket.error = Some(offline_message(kind));
        mark_dirty_for(c, chat);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        let bucket = c.unread_alerts.entry(scope).or_default();
        bucket.error = Some("Could not access this chat for unread alerts".to_owned());
        mark_dirty_for(c, chat);
        return;
    };
    let offset_id = match kind {
        UnreadAlertKind::Mentions => 0,
        UnreadAlertKind::Reactions => c
            .unread_alerts
            .get(&scope)
            .map_or(0, |bucket| bucket.reactions_next_offset),
    };
    let pending = PendingRpc::LoadUnreadAlerts {
        chat,
        topic_id,
        kind,
        offset_id,
    };
    let sent = match kind {
        UnreadAlertKind::Mentions => {
            let req = functions::messages::GetUnreadMentions {
                peer,
                top_msg_id: topic_id,
                offset_id,
                add_offset: 0,
                limit: ALERT_PAGE_LIMIT,
                max_id: 0,
                min_id: 0,
            };
            super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending)
        }
        UnreadAlertKind::Reactions => {
            let req = functions::messages::GetUnreadReactions {
                peer,
                top_msg_id: topic_id,
                saved_peer_id: None,
                offset_id,
                add_offset: 0,
                limit: ALERT_PAGE_LIMIT,
                max_id: 0,
                min_id: 0,
            };
            super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending)
        }
    };
    let bucket = c.unread_alerts.entry(scope).or_default();
    match sent {
        Ok(_) => {
            bucket.mark_busy(kind);
            bucket.error = None;
        }
        Err(reason) => {
            bucket.clear_busy(kind);
            bucket.error = Some(reason);
        }
    }
    mark_dirty_for(c, chat);
}

pub(crate) fn on_load_page_result(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    kind: UnreadAlertKind,
    offset_id: i32,
    body: &[u8],
) {
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    let Ok(resp) = enums::messages::Messages::from_bytes(body) else {
        on_load_page_error(
            c,
            chat,
            topic_id,
            kind,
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
            if let Some(bucket) = c.unread_alerts.get_mut(&scope) {
                bucket.clear_busy(kind);
            }
            mark_dirty_for(c, chat);
            return;
        }
    };
    sync::ingest_users_chats(c, &users, &chats);
    let now_secs = unix_time_secs() as i32;
    let mut ids = Vec::with_capacity(messages.len());
    let mut min_id: Option<i32> = None;
    for raw in &messages {
        if let Some(raw_id) = raw_message_id(raw)
            && raw_id > 0
        {
            min_id = Some(min_id.map_or(raw_id, |prev| prev.min(raw_id)));
            if !ids.contains(&raw_id) {
                ids.push(raw_id);
            }
        }
        sync::ingest_message(c, raw, now_secs, MessageOrigin::History);
    }

    let first_id = {
        let bucket = c.unread_alerts.entry(scope).or_default();
        bucket.clear_busy(kind);
        bucket.error = None;
        match kind {
            UnreadAlertKind::Mentions => {
                bucket.mention_ids.clear();
                for &id in &ids {
                    bucket.known_mentions.insert(id);
                    bucket.mention_ids.push_back(id);
                }
                if ids.is_empty() {
                    bucket.mentions_count = 0;
                    bucket.known_mentions.clear();
                } else {
                    bucket.mentions_count = reported_total.max(ids.len() as u32);
                }
                bucket.mention_ids.pop_front()
            }
            UnreadAlertKind::Reactions => {
                bucket.reaction_ids.clear();
                for &id in &ids {
                    bucket.known_reactions.insert(id);
                    bucket.reaction_ids.push_back(id);
                }
                if ids.is_empty() {
                    bucket.reactions_count = 0;
                    bucket.known_reactions.clear();
                    bucket.reactions_next_offset = 0;
                } else {
                    if offset_id == 0 {
                        bucket.reactions_count = reported_total.max(ids.len() as u32);
                    } else {
                        bucket.reactions_count = bucket.reactions_count.max(ids.len() as u32);
                    }
                    let has_more = !complete
                        && min_id.is_some_and(|id| id > 0 && (offset_id == 0 || id < offset_id));
                    bucket.reactions_next_offset = if has_more { min_id.unwrap_or(0) } else { 0 };
                }
                bucket.reaction_ids.pop_front()
            }
        }
    };

    if let Some(msg_id) = first_id {
        visit_alert_message(c, chat, topic_id, kind, msg_id);
    } else {
        sync_counts_to_rows(c, chat, topic_id);
        mark_dirty_for(c, chat);
    }
}

pub(crate) fn on_load_page_error(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    kind: UnreadAlertKind,
    error: &RpcErrorInfo,
) {
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    let bucket = c.unread_alerts.entry(scope).or_default();
    bucket.clear_busy(kind);
    bucket.error = Some(friendly_alert_error(error));
    mark_dirty_for(c, chat);
}

fn visit_alert_message(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    kind: UnreadAlertKind,
    msg_id: i32,
) {
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    if kind == UnreadAlertKind::Reactions {
        c.posted_alerts.reactions.dismiss(chat, msg_id);
    }
    let finish_reactions = {
        let bucket = c.unread_alerts.entry(scope).or_default();
        bucket.error = None;
        match kind {
            UnreadAlertKind::Mentions => {
                bucket.known_mentions.remove(&msg_id);
                bucket.mentions_count = bucket
                    .mentions_count
                    .saturating_sub(1)
                    .max(bucket.mention_ids.len() as u32);
                false
            }
            UnreadAlertKind::Reactions => {
                bucket.known_reactions.remove(&msg_id);
                bucket.reactions_count = bucket
                    .reactions_count
                    .saturating_sub(1)
                    .max(bucket.reaction_ids.len() as u32);
                if bucket.reactions_count == 0 {
                    bucket.reactions_next_offset = 0;
                }
                bucket.reactions_count == 0 && bucket.reaction_ids.is_empty()
            }
        }
    };

    if topic_id.is_some() {
        let parent_scope = UnreadAlertScope::new(chat.stable_key(), None);
        if let Some(parent) = c.unread_alerts.get_mut(&parent_scope) {
            match kind {
                UnreadAlertKind::Mentions => {
                    parent.known_mentions.remove(&msg_id);
                    parent.mention_ids.retain(|&id| id != msg_id);
                    parent.mentions_count = parent
                        .mentions_count
                        .saturating_sub(1)
                        .max(parent.mention_ids.len() as u32);
                }
                UnreadAlertKind::Reactions => {
                    parent.known_reactions.remove(&msg_id);
                    parent.reaction_ids.retain(|&id| id != msg_id);
                    parent.reactions_count = parent
                        .reactions_count
                        .saturating_sub(1)
                        .max(parent.reaction_ids.len() as u32);
                }
            }
        }
        sync_counts_to_rows(c, chat, None);
    }

    sync_counts_to_rows(c, chat, topic_id);
    chat_tools::handle_jump_to_message(c, chat, i64::from(msg_id));

    match kind {
        UnreadAlertKind::Mentions => send_read_single_mention(c, chat, topic_id, msg_id),
        UnreadAlertKind::Reactions if finish_reactions => {
            dispatch_read_all_chunk(c, chat, topic_id, UnreadAlertKind::Reactions, 0);
        }
        UnreadAlertKind::Reactions => {}
    }

    mark_dirty_for(c, chat);
}

fn send_read_single_mention(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    msg_id: i32,
) {
    if !c.link.is_ready() {
        return;
    }
    let pending = PendingRpc::ReadMessageContents {
        chat,
        topic_id,
        message_id: msg_id,
    };
    let sent = match chat {
        ChatId::Channel(channel_id) => {
            let Some(access_hash) = c.chats.get(&channel_id).map(|rec| rec.access_hash) else {
                return;
            };
            let req = functions::channels::ReadMessageContents {
                channel: enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id,
                    access_hash,
                }),
                id: vec![msg_id],
            };
            super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending)
        }
        ChatId::User(_) | ChatId::Group(_) => {
            let req = functions::messages::ReadMessageContents { id: vec![msg_id] };
            super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending)
        }
        ChatId::Secret(_) => return,
    };
    if let Err(reason) = sent {
        let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
        let bucket = c.unread_alerts.entry(scope).or_default();
        bucket.error = Some(reason);
        mark_dirty_for(c, chat);
    }
}

pub(crate) fn on_read_contents_result(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    body: &[u8],
) {
    if !matches!(chat, ChatId::Channel(_))
        && let Ok(affected) = types::messages::AffectedMessages::from_bytes(body)
    {
        c.sync.apply_pts(affected.pts);
    }
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    if let Some(bucket) = c.unread_alerts.get_mut(&scope) {
        bucket.error = None;
    }
}

pub(crate) fn on_read_contents_error(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    message_id: i32,
    error: &RpcErrorInfo,
) {
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    let bucket = c.unread_alerts.entry(scope).or_default();
    if bucket.known_mentions.insert(message_id) {
        bucket.mention_ids.push_front(message_id);
    }
    bucket.mentions_count = bucket
        .mentions_count
        .saturating_add(1)
        .max(bucket.mention_ids.len() as u32);
    bucket.error = Some(friendly_alert_error(error));
    sync_counts_to_rows(c, chat, topic_id);
    mark_dirty_for(c, chat);
}

pub(crate) fn read_all(c: &mut TelegramClient, chat: ChatId, kind: UnreadAlertKind) {
    if chat.is_secret() {
        return;
    }
    let topic_id = active_topic_for(c, chat);
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    if c.unread_alerts
        .get(&scope)
        .is_some_and(|bucket| bucket.is_busy(kind))
    {
        return;
    }
    if !c.link.is_ready() {
        let bucket = c.unread_alerts.entry(scope).or_default();
        bucket.error = Some(offline_message(kind));
        mark_dirty_for(c, chat);
        return;
    }
    dispatch_read_all_chunk(c, chat, topic_id, kind, 0);
}

fn dispatch_read_all_chunk(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    kind: UnreadAlertKind,
    step: u16,
) {
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    let Some(peer) = c.input_peer_for(chat) else {
        let bucket = c.unread_alerts.entry(scope).or_default();
        bucket.clear_busy(kind);
        bucket.error = Some("Could not access this chat to clear unread alerts".to_owned());
        mark_dirty_for(c, chat);
        return;
    };
    let pending = PendingRpc::ReadAllUnreadAlerts {
        chat,
        topic_id,
        kind,
        step,
    };
    let sent = match kind {
        UnreadAlertKind::Mentions => {
            let req = functions::messages::ReadMentions {
                peer,
                top_msg_id: topic_id,
            };
            super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending)
        }
        UnreadAlertKind::Reactions => {
            let req = functions::messages::ReadReactions {
                peer,
                top_msg_id: topic_id,
                saved_peer_id: None,
            };
            super::tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending)
        }
    };
    let bucket = c.unread_alerts.entry(scope).or_default();
    match sent {
        Ok(_) => {
            bucket.mark_busy(kind);
            bucket.error = None;
        }
        Err(reason) => {
            bucket.clear_busy(kind);
            bucket.error = Some(reason);
        }
    }
    mark_dirty_for(c, chat);
}

pub(crate) fn on_read_all_result(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    kind: UnreadAlertKind,
    step: u16,
    body: &[u8],
) {
    let Ok(hist) = types::messages::AffectedHistory::from_bytes(body) else {
        on_read_all_error(
            c,
            chat,
            topic_id,
            kind,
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
    if hist.offset > 0 && step.saturating_add(1) < MAX_READ_CHUNKS {
        dispatch_read_all_chunk(c, chat, topic_id, kind, step.saturating_add(1));
        return;
    }
    let key = chat.stable_key();
    let scope = UnreadAlertScope::new(key, topic_id);
    if kind == UnreadAlertKind::Reactions {
        c.posted_alerts.reactions.read(chat, topic_id);
    }
    let cleared_count = c.unread_alerts.get(&scope).map_or(0, |bucket| match kind {
        UnreadAlertKind::Mentions => bucket.mentions_count,
        UnreadAlertKind::Reactions => bucket.reactions_count,
    });
    if topic_id.is_none() {
        let matching_scopes: Vec<UnreadAlertScope> = c
            .unread_alerts
            .keys()
            .copied()
            .filter(|s| s.chat_key == key)
            .collect();
        for s in matching_scopes {
            if let Some(bucket) = c.unread_alerts.get_mut(&s) {
                clear_bucket_kind(bucket, kind);
            }
            sync_counts_to_rows(c, chat, s.topic_id);
        }
        if let Some(forum) = c.forum_topics.get_mut(&key) {
            for row in &mut forum.rows {
                match kind {
                    UnreadAlertKind::Mentions => row.unread_mentions_count = 0,
                    UnreadAlertKind::Reactions => row.unread_reactions_count = 0,
                }
            }
        }
    } else {
        if let Some(bucket) = c.unread_alerts.get_mut(&scope) {
            clear_bucket_kind(bucket, kind);
        }
        sync_counts_to_rows(c, chat, topic_id);
        let parent_scope = UnreadAlertScope::new(key, None);
        if let Some(parent) = c.unread_alerts.get_mut(&parent_scope) {
            match kind {
                UnreadAlertKind::Mentions => {
                    parent.mentions_count = parent.mentions_count.saturating_sub(cleared_count);
                }
                UnreadAlertKind::Reactions => {
                    parent.reactions_count = parent.reactions_count.saturating_sub(cleared_count);
                }
            }
        }
        sync_counts_to_rows(c, chat, None);
    }
    mark_dirty_for(c, chat);
}

pub(crate) fn on_read_all_error(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
    kind: UnreadAlertKind,
    error: &RpcErrorInfo,
) {
    let scope = UnreadAlertScope::new(chat.stable_key(), topic_id);
    let bucket = c.unread_alerts.entry(scope).or_default();
    bucket.clear_busy(kind);
    bucket.error = Some(friendly_alert_error(error));
    mark_dirty_for(c, chat);
}

pub(crate) fn disconnect(c: &mut TelegramClient) {
    let mut active_changed = false;
    let active_scope = c
        .active_chat
        .map(|chat| UnreadAlertScope::new(chat.stable_key(), c.topic_id()));
    for (&scope, bucket) in &mut c.unread_alerts {
        if bucket.mentions_busy || bucket.reactions_busy {
            bucket.mentions_busy = false;
            bucket.reactions_busy = false;
            bucket.error = Some("Connection lost while updating unread alerts".to_owned());
            if active_scope == Some(scope) {
                active_changed = true;
            }
        }
    }
    if active_changed {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn clear_chat(c: &mut TelegramClient, chat_key: i64) {
    c.unread_alerts
        .retain(|scope, _| scope.chat_key != chat_key);
}

fn clear_bucket_kind(bucket: &mut UnreadAlertBucket, kind: UnreadAlertKind) {
    match kind {
        UnreadAlertKind::Mentions => {
            bucket.mentions_count = 0;
            bucket.mention_ids.clear();
            bucket.known_mentions.clear();
            bucket.mentions_busy = false;
        }
        UnreadAlertKind::Reactions => {
            bucket.reactions_count = 0;
            bucket.reaction_ids.clear();
            bucket.known_reactions.clear();
            bucket.reactions_next_offset = 0;
            bucket.reactions_busy = false;
        }
    }
    bucket.error = None;
}

fn sync_counts_to_rows(c: &mut TelegramClient, chat: ChatId, topic_id: Option<i32>) {
    let key = chat.stable_key();
    let scope = UnreadAlertScope::new(key, topic_id);
    let (mentions, reactions) = c
        .unread_alerts
        .get(&scope)
        .map_or((0, 0), |b| (b.mentions_count, b.reactions_count));
    match topic_id {
        None => {
            if let Some(dialog) = c.dialogs.get_mut(&key) {
                dialog.unread_mentions_count = mentions;
                dialog.unread_reactions_count = reactions;
            }
        }
        Some(tid) => {
            if let Some(forum) = c.forum_topics.get_mut(&key)
                && let Some(row) = forum.rows.iter_mut().find(|r| r.id == tid)
            {
                row.unread_mentions_count = mentions;
                row.unread_reactions_count = reactions;
            }
        }
    }
}

fn mark_dirty_for(c: &mut TelegramClient, chat: ChatId) {
    let dirty = if c.active_chat == Some(chat) {
        DirtySlices::DIALOGS.union(DirtySlices::MESSAGES)
    } else {
        DirtySlices::DIALOGS
    };
    c.mark_dirty_slices(dirty);
}

fn active_topic_for(c: &TelegramClient, chat: ChatId) -> Option<i32> {
    (c.active_chat == Some(chat))
        .then(|| c.topic_id())
        .flatten()
}

fn chat_for_key(c: &TelegramClient, chat_key: i64) -> Option<ChatId> {
    c.dialogs.get(&chat_key).map(|d| d.id).or_else(|| {
        c.active_chat
            .filter(|active| active.stable_key() == chat_key)
    })
}

fn is_loaded_in_chat(c: &TelegramClient, chat_key: i64, msg_id: i32) -> bool {
    c.messages
        .get(&chat_key)
        .is_some_and(|list| list.iter().any(|m| m.id == i64::from(msg_id)))
}

fn is_voice_or_round_video(c: &TelegramClient, chat_key: i64, msg_id: i32) -> bool {
    c.messages.get(&chat_key).is_some_and(|list| {
        list.iter()
            .find(|m| m.id == i64::from(msg_id))
            .is_some_and(|m| {
                matches!(
                    m.attachment,
                    Some(
                        MessageAttachment::VoiceNote { .. }
                            | MessageAttachment::Video { is_round: true, .. }
                    )
                )
            })
    })
}

fn raw_message_id(raw: &enums::Message) -> Option<i32> {
    match raw {
        enums::Message::Message(m) => Some(m.id),
        enums::Message::Service(m) => Some(m.id),
        enums::Message::Empty(m) => Some(m.id),
    }
}

fn offline_message(kind: UnreadAlertKind) -> String {
    match kind {
        UnreadAlertKind::Mentions => "Reconnect to update unread mentions".to_owned(),
        UnreadAlertKind::Reactions => "Reconnect to update unread reactions".to_owned(),
    }
}

fn friendly_alert_error(error: &RpcErrorInfo) -> String {
    match error.message.as_str() {
        "CHANNEL_PRIVATE" | "PEER_ID_INVALID" => {
            "Unread alerts are unavailable in this chat".to_owned()
        }
        other if other.starts_with("FLOOD_WAIT_") => {
            "Telegram asked to slow down. Try again shortly".to_owned()
        }
        _ => format!("Unread alerts request failed: {}", error.message),
    }
}
