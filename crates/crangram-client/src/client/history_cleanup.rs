// Permission-aware chat history deletion (full and UTC date range) and auto-delete TTL timers.

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, format_rpc_error, secret, sync};
use crate::{
    ChatId, DefaultHistoryTtlState, DirtySlices, HistoryCleanupCapabilities, HistoryDeleteAudience,
    HistoryDeleteRequest, HistoryDeleteScope, format_auto_delete_ttl, updates::format_time_label,
};

const MAX_DELETE_HISTORY_PAGES: u8 = 32;

pub(crate) fn capabilities_for(c: &TelegramClient, chat: ChatId) -> HistoryCleanupCapabilities {
    match chat {
        ChatId::User(uid) => {
            let is_self =
                c.session.user_id == Some(uid) || c.users.get(&uid).is_some_and(|u| u.is_self);
            let is_bot = c.users.get(&uid).is_some_and(|u| u.is_bot);
            let ttl = c
                .peer_history_ttl
                .get(&chat.stable_key())
                .copied()
                .unwrap_or(0);
            HistoryCleanupCapabilities {
                can_revoke_for_everyone: !is_self && !is_bot,
                can_delete_date_range: true,
                can_set_auto_delete: !is_bot,
                auto_delete_ttl: ttl,
            }
        }
        ChatId::Group(gid) => {
            let (can_revoke, can_ttl) = c.chats.get(&gid).map_or((false, false), |r| {
                (r.can_delete_for_everyone, r.can_set_ttl)
            });
            let ttl = c
                .peer_history_ttl
                .get(&chat.stable_key())
                .copied()
                .unwrap_or(0);
            HistoryCleanupCapabilities {
                can_revoke_for_everyone: can_revoke,
                can_delete_date_range: true,
                can_set_auto_delete: can_ttl,
                auto_delete_ttl: ttl,
            }
        }
        ChatId::Channel(cid) => {
            let (can_revoke, can_ttl) = c.chats.get(&cid).map_or((false, false), |r| {
                (r.can_delete_for_everyone, r.can_set_ttl)
            });
            let ttl = c
                .peer_history_ttl
                .get(&chat.stable_key())
                .copied()
                .unwrap_or(0);
            HistoryCleanupCapabilities {
                can_revoke_for_everyone: can_revoke,
                can_delete_date_range: false,
                can_set_auto_delete: can_ttl,
                auto_delete_ttl: ttl,
            }
        }
        ChatId::Secret(cid) => {
            let ttl = c
                .secret_chats
                .iter()
                .find(|s| s.id().0 == cid)
                .map_or(0, crangram_secret::SecretChat::ttl_seconds);
            HistoryCleanupCapabilities {
                can_revoke_for_everyone: false,
                can_delete_date_range: true,
                can_set_auto_delete: true,
                auto_delete_ttl: ttl,
            }
        }
    }
}

pub(crate) fn refresh_chat_info_capabilities(c: &mut TelegramClient, chat: ChatId) {
    let caps = capabilities_for(c, chat);
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat)
        && info.history_cleanup != caps
    {
        info.history_cleanup = caps;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(crate) fn record_peer_ttl(c: &mut TelegramClient, chat: ChatId, ttl_period: Option<i32>) {
    let ttl = ttl_period.unwrap_or(0).max(0);
    let key = chat.stable_key();
    if ttl == 0 {
        c.peer_history_ttl.remove(&key);
    } else {
        c.peer_history_ttl.insert(key, ttl);
    }
    refresh_chat_info_capabilities(c, chat);
}

pub(crate) fn handle_clear_chat_history(c: &mut TelegramClient, chat: ChatId) {
    handle_delete_history(
        c,
        HistoryDeleteRequest {
            chat,
            scope: HistoryDeleteScope::All,
            audience: HistoryDeleteAudience::SelfOnly,
        },
    );
}

pub(crate) fn handle_delete_history(c: &mut TelegramClient, request: HistoryDeleteRequest) {
    if let HistoryDeleteScope::DateRange(dates) = request.scope
        && (dates.is_empty() || !dates.valid())
    {
        c.status_banner = Some("Choose a valid UTC date range to delete".into());
        c.mark_dirty();
        return;
    }

    if let ChatId::Secret(cid) = request.chat {
        delete_secret_history(c, cid, request.scope);
        return;
    }

    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect before deleting chat history".into());
        c.mark_dirty();
        return;
    }

    let caps = capabilities_for(c, request.chat);
    let audience = match request.audience {
        HistoryDeleteAudience::Everyone if caps.can_revoke_for_everyone => {
            HistoryDeleteAudience::Everyone
        }
        _ => HistoryDeleteAudience::SelfOnly,
    };

    match request.chat {
        ChatId::Channel(cid) => {
            if matches!(request.scope, HistoryDeleteScope::DateRange(_)) {
                c.status_banner =
                    Some("Date-range deletion is not supported in channels or supergroups".into());
                c.mark_dirty();
                return;
            }
            let Some(access_hash) = c
                .chats
                .get(&cid)
                .map(|rec| rec.access_hash)
                .filter(|&h| h != 0)
            else {
                c.status_banner = Some("Channel access hash is unavailable".into());
                c.mark_dirty();
                return;
            };
            let max_id = latest_message_id(c, request.chat);
            let req = functions::channels::DeleteHistory {
                for_everyone: matches!(audience, HistoryDeleteAudience::Everyone),
                channel: enums::InputChannel::InputChannel(types::InputChannel {
                    channel_id: cid,
                    access_hash,
                }),
                max_id,
            };
            c.send_rpc_tracked(
                &req,
                PendingRpc::DeleteChannelHistory {
                    chat: request.chat,
                    audience,
                },
            );
        }
        ChatId::User(_) | ChatId::Group(_) => {
            let max_id = match request.scope {
                HistoryDeleteScope::All => 0,
                HistoryDeleteScope::DateRange(_) => 0,
            };
            send_messages_delete_page(c, request.chat, request.scope, audience, max_id, 0);
        }
        ChatId::Secret(_) => {}
    }
}

fn send_messages_delete_page(
    c: &mut TelegramClient,
    chat: ChatId,
    scope: HistoryDeleteScope,
    audience: HistoryDeleteAudience,
    max_id: i32,
    page: u8,
) {
    let Some(peer) = c.input_peer_for(chat) else {
        c.status_banner = Some("Chat peer is unavailable for history deletion".into());
        c.mark_dirty();
        return;
    };
    let (min_date, max_date) = match scope {
        HistoryDeleteScope::All => (None, None),
        HistoryDeleteScope::DateRange(dates) => (
            dates.from.map(crate::HistoryDay::after),
            dates.through.map(crate::HistoryDay::before),
        ),
    };
    let req = functions::messages::DeleteHistory {
        just_clear: true,
        revoke: matches!(audience, HistoryDeleteAudience::Everyone),
        peer,
        max_id,
        min_date,
        max_date,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::DeleteMessagesHistory {
            chat,
            scope,
            audience,
            max_id,
            page,
        },
    );
}

pub(crate) fn on_messages_history_deleted(
    c: &mut TelegramClient,
    chat: ChatId,
    scope: HistoryDeleteScope,
    audience: HistoryDeleteAudience,
    max_id: i32,
    page: u8,
    body: &[u8],
) {
    let Ok(hist) = types::messages::AffectedHistory::from_bytes(body) else {
        c.status_banner = Some("Unexpected reply while clearing history".into());
        c.mark_dirty();
        return;
    };
    c.sync.apply_pts(hist.pts);
    if hist.offset > 0 && page + 1 < MAX_DELETE_HISTORY_PAGES {
        send_messages_delete_page(c, chat, scope, audience, max_id, page + 1);
        return;
    }
    apply_local_prune(c, chat, scope);
    c.status_banner = Some(deletion_summary_banner(scope, audience));
    c.mark_dirty();
}

pub(crate) fn on_channel_history_deleted(
    c: &mut TelegramClient,
    chat: ChatId,
    audience: HistoryDeleteAudience,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    apply_local_prune(c, chat, HistoryDeleteScope::All);
    c.status_banner = Some(deletion_summary_banner(HistoryDeleteScope::All, audience));
    c.mark_dirty();
}

pub(crate) fn on_delete_history_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.status_banner = Some(format!(
        "Failed to clear history: {}",
        format_rpc_error(err)
    ));
    c.mark_dirty();
}

pub(crate) fn handle_set_chat_history_ttl(c: &mut TelegramClient, chat: ChatId, period: i32) {
    let period = period.max(0);
    if let ChatId::Secret(cid) = chat {
        secret::handle_set_secret_ttl(c, cid, period);
        refresh_chat_info_capabilities(c, chat);
        return;
    }
    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect before changing auto-delete timer".into());
        c.mark_dirty();
        return;
    }
    let caps = capabilities_for(c, chat);
    if !caps.can_set_auto_delete {
        c.status_banner =
            Some("You do not have permission to change auto-delete in this chat".into());
        c.mark_dirty();
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let req = functions::messages::SetHistoryTtl { peer, period };
    c.send_rpc_tracked(&req, PendingRpc::SetChatHistoryTtl { chat, period });
}

pub(crate) fn on_chat_ttl_updated(
    c: &mut TelegramClient,
    chat: ChatId,
    period: i32,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    record_peer_ttl(c, chat, (period > 0).then_some(period));
    c.status_banner = Some(if period > 0 {
        format!("Auto-delete set to {}", format_auto_delete_ttl(period))
    } else {
        "Auto-delete turned off".into()
    });
    c.mark_dirty();
}

pub(crate) fn on_chat_ttl_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.status_banner = Some(format!(
        "Auto-delete update failed: {}",
        format_rpc_error(err)
    ));
    c.mark_dirty();
}

pub(crate) fn handle_load_default_history_ttl(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        c.default_history_ttl.loading = false;
        c.default_history_ttl.error = Some("Reconnect to load default auto-delete timer".into());
        c.mark_dirty_slices(DirtySlices::SESSIONS);
        return;
    }
    c.default_history_ttl.loading = true;
    c.default_history_ttl.error = None;
    c.mark_dirty_slices(DirtySlices::SESSIONS);
    let req = functions::messages::GetDefaultHistoryTtl {};
    c.send_rpc_tracked(&req, PendingRpc::GetDefaultHistoryTtl);
}

pub(crate) fn on_default_history_ttl(c: &mut TelegramClient, body: &[u8]) {
    let Ok(resp) = types::DefaultHistoryTtl::from_bytes(body) else {
        c.default_history_ttl.loading = false;
        c.default_history_ttl.error = Some("Unexpected default auto-delete response".into());
        c.mark_dirty_slices(DirtySlices::SESSIONS);
        return;
    };
    c.default_history_ttl = DefaultHistoryTtlState {
        period: resp.period.max(0),
        loaded: true,
        loading: false,
        error: None,
    };
    c.mark_dirty_slices(DirtySlices::SESSIONS);
}

pub(crate) fn on_default_history_ttl_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.default_history_ttl.loading = false;
    c.default_history_ttl.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::SESSIONS);
}

pub(crate) fn handle_set_default_history_ttl(c: &mut TelegramClient, period: i32) {
    let period = period.max(0);
    if !c.link.is_ready() {
        c.default_history_ttl.loading = false;
        c.default_history_ttl.error =
            Some("Reconnect before saving default auto-delete timer".into());
        c.mark_dirty_slices(DirtySlices::SESSIONS);
        return;
    }
    c.default_history_ttl.loading = true;
    c.default_history_ttl.error = None;
    c.mark_dirty_slices(DirtySlices::SESSIONS);
    let req = functions::messages::SetDefaultHistoryTtl { period };
    c.send_rpc_tracked(&req, PendingRpc::SetDefaultHistoryTtl { period });
}

pub(crate) fn on_default_history_ttl_saved(c: &mut TelegramClient, period: i32, body: &[u8]) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.default_history_ttl.loading = false;
        c.default_history_ttl.error = Some("Telegram rejected the auto-delete timer".into());
        c.mark_dirty_slices(DirtySlices::SESSIONS);
        return;
    }
    c.default_history_ttl = DefaultHistoryTtlState {
        period: period.max(0),
        loaded: true,
        loading: false,
        error: None,
    };
    c.status_banner = Some(if period > 0 {
        format!(
            "Default auto-delete for new chats set to {}",
            format_auto_delete_ttl(period)
        )
    } else {
        "Default auto-delete for new chats turned off".into()
    });
    c.mark_dirty();
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.default_history_ttl.loading {
        c.default_history_ttl.loading = false;
        c.default_history_ttl.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::SESSIONS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.peer_history_ttl.clear();
    c.default_history_ttl = DefaultHistoryTtlState::default();
}

fn delete_secret_history(c: &mut TelegramClient, cid: i32, scope: HistoryDeleteScope) {
    let chat = ChatId::Secret(cid);
    let key = chat.stable_key();
    match scope {
        HistoryDeleteScope::All => {
            secret::handle_flush_secret_history(c, cid);
            c.secret_messages.remove(&cid);
            c.secret_expiry_ms.retain(|(id, _), _| *id != cid);
            secret::persist_secret_messages(c, cid);
            if let Some(d) = c.dialogs.get_mut(&key) {
                d.preview.clear();
                d.unread_count = 0;
            }
            if c.chat_info.as_ref().is_some_and(|i| i.chat == chat) {
                c.chat_info = None;
            }
            c.status_banner = Some("Secret chat history cleared".into());
            c.mark_dirty();
        }
        HistoryDeleteScope::DateRange(dates) => {
            if let Some(list) = c.secret_messages.get_mut(&cid) {
                let mut removed = Vec::new();
                list.retain(|m| {
                    if dates.matches(m.date) {
                        removed.push(m.id);
                        false
                    } else {
                        true
                    }
                });
                for id in removed {
                    c.secret_expiry_ms.remove(&(cid, id));
                }
            }
            secret::persist_secret_messages(c, cid);
            refresh_secret_dialog_preview(c, cid);
            c.status_banner = Some("Deleted secret chat messages in date range".into());
            c.mark_dirty();
        }
    }
}

fn refresh_secret_dialog_preview(c: &mut TelegramClient, cid: i32) {
    let key = ChatId::Secret(cid).stable_key();
    let newest = c
        .secret_messages
        .get(&cid)
        .and_then(|list| list.last())
        .map(|m| (m.text.clone(), m.date));
    if let Some(d) = c.dialogs.get_mut(&key) {
        if let Some((text, date)) = newest {
            let now_secs = unix_time_secs() as i32;
            d.preview = text;
            d.last_date = date;
            d.time_label = format_time_label(date, now_secs);
        } else {
            d.preview.clear();
            d.unread_count = 0;
        }
    }
}

fn apply_local_prune(c: &mut TelegramClient, chat: ChatId, scope: HistoryDeleteScope) {
    let key = chat.stable_key();
    match scope {
        HistoryDeleteScope::All => {
            c.messages.insert(key, Vec::new());
            super::pinned::clear_chat(c, key);
            if let Some(d) = c.dialogs.get_mut(&key) {
                d.preview.clear();
                d.unread_count = 0;
            }
            if c.chat_info.as_ref().is_some_and(|i| i.chat == chat) {
                c.chat_info = None;
            }
        }
        HistoryDeleteScope::DateRange(dates) => {
            let mut removed_ids = Vec::new();
            if let Some(list) = c.messages.get_mut(&key) {
                list.retain(|m| {
                    if dates.matches(m.date) {
                        removed_ids.push(m.id);
                        false
                    } else {
                        true
                    }
                });
            }
            super::pinned::prune_chat_ids(c, key, &removed_ids);
            refresh_cloud_dialog_preview(c, key);
            if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat)
                && !removed_ids.is_empty()
            {
                info.shared_items
                    .retain(|item| !removed_ids.contains(&item.message_id));
            }
        }
    }
}

fn refresh_cloud_dialog_preview(c: &mut TelegramClient, key: i64) {
    let newest = c
        .messages
        .get(&key)
        .and_then(|list| list.last())
        .map(|m| (m.text.clone(), m.date));
    if let Some(d) = c.dialogs.get_mut(&key) {
        if let Some((text, date)) = newest {
            let now_secs = unix_time_secs() as i32;
            d.preview = text;
            d.last_date = date;
            d.time_label = format_time_label(date, now_secs);
        } else {
            d.preview.clear();
            d.unread_count = 0;
        }
    }
}

fn latest_message_id(c: &TelegramClient, chat: ChatId) -> i32 {
    c.messages
        .get(&chat.stable_key())
        .and_then(|list| list.last())
        .map_or(0, |m| m.id as i32)
}

fn deletion_summary_banner(scope: HistoryDeleteScope, audience: HistoryDeleteAudience) -> String {
    match (scope, audience) {
        (HistoryDeleteScope::All, HistoryDeleteAudience::Everyone) => {
            "Chat history cleared for everyone".into()
        }
        (HistoryDeleteScope::All, HistoryDeleteAudience::SelfOnly) => "Chat history cleared".into(),
        (HistoryDeleteScope::DateRange(_), HistoryDeleteAudience::Everyone) => {
            "Messages in date range deleted for everyone".into()
        }
        (HistoryDeleteScope::DateRange(_), HistoryDeleteAudience::SelfOnly) => {
            "Messages in date range deleted".into()
        }
    }
}
