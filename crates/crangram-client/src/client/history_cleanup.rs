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

impl TelegramClient {
    /// Current deletion rights for messages. Posting permission grants no moderation rights.
    pub fn message_deletion_rights(&self, chat: ChatId) -> crate::MessageDeletionRights {
        let for_everyone = capabilities_for(self, chat).can_revoke_for_everyone
            && !matches!(chat, ChatId::User(id) if !self.users.contains_key(&id));
        let own_messages = match chat {
            ChatId::Group(id) | ChatId::Channel(id) => self
                .chats
                .get(&id)
                .is_some_and(|peer| !peer.left && !peer.history_forbidden && !peer.is_broadcast),
            _ => false,
        };
        crate::MessageDeletionRights {
            for_me: !matches!(chat, ChatId::Channel(_)),
            for_everyone,
            own_messages,
        }
    }
}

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
                can_delete_date_range: false,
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
            let secret = c.secret_chats.iter().find(|s| s.id().0 == cid);
            let ready = secret
                .is_some_and(|s| matches!(s.state(), crangram_secret::SecretChatState::Active));
            let ttl = secret.map_or(0, crangram_secret::SecretChat::ttl_seconds);
            HistoryCleanupCapabilities {
                can_revoke_for_everyone: ready,
                can_delete_date_range: true,
                can_set_auto_delete: ready,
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
        delete_secret_history(c, cid, request.scope, request.audience);
        return;
    }

    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect before deleting chat history".into());
        c.mark_dirty();
        return;
    }

    let audience = request.audience;
    if !audience_available(c, request.chat, audience) {
        c.status_banner =
            Some("Delete for everyone is unavailable. Review the history options again.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }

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
                c.status_banner = Some(crate::updates::CHANNEL_UNAVAILABLE.into());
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
                    max_id,
                },
            );
        }
        ChatId::Group(_) => {
            if matches!(request.scope, HistoryDeleteScope::DateRange(_)) {
                c.status_banner = Some(
                    "Date-range deletion is only supported in private and secret chats".into(),
                );
                c.mark_dirty();
                return;
            }
            let max_id = latest_message_id(c, request.chat);
            send_messages_delete_page(c, request.chat, request.scope, audience, max_id, 0);
        }
        ChatId::User(_) => {
            let max_id = latest_message_id(c, request.chat);
            send_messages_delete_page(c, request.chat, request.scope, audience, max_id, 0);
        }
        ChatId::Secret(_) => {}
    }
}

// A smaller audience still deletes the local copy. It needs separate consent.
fn audience_available(c: &TelegramClient, chat: ChatId, audience: HistoryDeleteAudience) -> bool {
    audience == HistoryDeleteAudience::SelfOnly || capabilities_for(c, chat).can_revoke_for_everyone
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
    if hist.offset > 0 {
        if !audience_available(c, chat, audience) {
            c.status_banner = Some("History deletion stopped after a permission change. Some messages may already be gone.".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
        if page + 1 < MAX_DELETE_HISTORY_PAGES {
            send_messages_delete_page(c, chat, scope, audience, max_id, page + 1);
        } else {
            c.status_banner = Some(
                "History deletion incomplete; retry to continue removing older messages".into(),
            );
            c.mark_dirty();
        }
        return;
    }
    apply_local_prune(c, chat, scope, max_id, None);
    c.status_banner = Some(deletion_summary_banner(scope, audience));
    c.mark_dirty();
}

pub(crate) fn on_channel_history_deleted(
    c: &mut TelegramClient,
    chat: ChatId,
    audience: HistoryDeleteAudience,
    max_id: i32,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        c.status_banner = Some("Unexpected reply while clearing history".into());
        c.mark_dirty();
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    apply_local_prune(c, chat, HistoryDeleteScope::All, max_id, None);
    c.status_banner = Some(deletion_summary_banner(HistoryDeleteScope::All, audience));
    c.mark_dirty();
}

pub(crate) fn on_secret_history_flushed(
    c: &mut TelegramClient,
    cid: i32,
    snapshot_ids: &[i64],
    body: &[u8],
) {
    if enums::messages::SentEncryptedMessage::from_bytes(body).is_err() {
        c.status_banner = Some("Unexpected reply while clearing secret chat history".into());
        c.mark_dirty();
        return;
    }
    prune_secret_local(c, cid, HistoryDeleteScope::All, Some(snapshot_ids));
    c.status_banner = Some("Secret chat history cleared for both sides".into());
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
    let confirmed = enums::Updates::from_bytes(body).is_ok_and(|updates| {
        let matches_chat = |update: &enums::Update| {
            matches!(update, enums::Update::PeerHistoryTtl(ttl) if crate::updates::peer_to_chat_id(&ttl.peer) == chat)
        };
        let present = match &updates {
            enums::Updates::Updates(batch) => batch.updates.iter().any(matches_chat),
            enums::Updates::Combined(batch) => batch.updates.iter().any(matches_chat),
            enums::Updates::UpdateShort(single) => matches_chat(&single.update),
            _ => false,
        };
        sync::process_updates(c, updates, now_ms);
        present
    });
    let actual = capabilities_for(c, chat).auto_delete_ttl;
    c.status_banner = Some(if !confirmed {
        "Telegram did not confirm the auto-delete timer. Reopen chat info to check it.".into()
    } else if actual != period {
        format!(
            "Telegram reports a different auto-delete timer ({})",
            format_auto_delete_ttl(actual)
        )
    } else if actual > 0 {
        format!("Auto-delete set to {}", format_auto_delete_ttl(actual))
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

fn delete_secret_history(
    c: &mut TelegramClient,
    cid: i32,
    scope: HistoryDeleteScope,
    audience: HistoryDeleteAudience,
) {
    match audience {
        HistoryDeleteAudience::SelfOnly => {
            prune_secret_local(c, cid, scope, None);
            c.status_banner = Some(match scope {
                HistoryDeleteScope::All => "Secret chat history cleared locally".into(),
                HistoryDeleteScope::DateRange(_) => {
                    "Deleted secret chat messages in date range".into()
                }
            });
            c.mark_dirty();
        }
        HistoryDeleteAudience::Everyone => {
            if matches!(scope, HistoryDeleteScope::DateRange(_)) {
                c.status_banner =
                    Some("Peer flush in secret chats only supports clearing all history".into());
                c.mark_dirty();
                return;
            }
            if !c.link.is_ready() {
                c.status_banner = Some("Reconnect before clearing secret chat for peer".into());
                c.mark_dirty();
                return;
            }
            let snapshot_ids: Vec<i64> = c
                .secret_messages
                .get(&cid)
                .map_or_default(|list| list.iter().map(|m| m.id).collect());
            if !secret::send_flush_secret_history_tracked(c, cid, snapshot_ids) {
                c.status_banner = Some("Secret chat is not ready to flush peer history".into());
                c.mark_dirty();
            }
        }
    }
}

pub(super) fn prune_secret_local(
    c: &mut TelegramClient,
    cid: i32,
    scope: HistoryDeleteScope,
    snapshot_ids: Option<&[i64]>,
) {
    let chat = ChatId::Secret(cid);
    let mut removed = Vec::new();
    let empty_after = if let Some(list) = c.secret_messages.get_mut(&cid) {
        list.retain(|m| {
            let in_snapshot = snapshot_ids.is_none_or(|ids| ids.contains(&m.id));
            let in_scope = match scope {
                HistoryDeleteScope::All => in_snapshot,
                HistoryDeleteScope::DateRange(dates) => dates.matches(m.date) && in_snapshot,
            };
            if in_scope {
                removed.push(m.id);
                false
            } else {
                true
            }
        });
        list.is_empty()
    } else {
        true
    };
    if empty_after {
        c.secret_messages.remove(&cid);
    }
    for id in removed {
        c.secret_expiry_ms.remove(&(cid, id));
        crate::storage::remove_media(&format!("sec_{cid}_{id}"));
    }
    secret::persist_secret_messages(c, cid);
    refresh_secret_dialog_preview(c, cid);
    if empty_after && c.chat_info.as_ref().is_some_and(|i| i.chat == chat) {
        c.chat_info = None;
        c.channel_boost = None;
    }
}

fn refresh_secret_dialog_preview(c: &mut TelegramClient, cid: i32) {
    let key = ChatId::Secret(cid).stable_key();
    let newest = c
        .secret_messages
        .get(&cid)
        .and_then(|list| list.last())
        .map(|m| (crate::updates::message_preview(m), m.date));
    if let Some(d) = c.dialogs.get_mut(&key) {
        d.preview_thumb_bytes = None;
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

pub(super) fn apply_local_prune(
    c: &mut TelegramClient,
    chat: ChatId,
    scope: HistoryDeleteScope,
    max_id: i32,
    max_date: Option<i32>,
) {
    let key = chat.stable_key();
    let max_i64 = i64::from(max_id);
    let mut removed_ids = Vec::new();
    let matches = |id: i64, date: i32| {
        let within_max = if max_id > 0 {
            id <= max_i64
        } else {
            max_date.is_none_or(|until| date <= until)
        };
        match scope {
            HistoryDeleteScope::All => within_max,
            HistoryDeleteScope::DateRange(dates) => within_max && dates.matches(date),
        }
    };
    // A cold-start response can arrive without the original alert date.
    // Discard it if a deletion could have removed the destination.
    super::notifications::cancel_deleted(c, |owner, id, date| {
        owner == chat && date.map_or_else(|| max_id <= 0 || id <= max_i64, |date| matches(id, date))
    });
    super::device_locations::forget(c, |owner, id, date| owner == key && matches(id, date));
    super::interrupted_edits::forget(c, |owner, id, date| owner == chat && matches(id, date));
    let cloud_empty = if let Some(list) = c.messages.get_mut(&key) {
        list.retain(|m| {
            // A pending request has a local random ID, outside Telegram history.
            if !is_cloud_row(m) {
                return true;
            }
            let in_scope = matches(m.id, m.date);
            if in_scope {
                removed_ids.push(m.id);
                false
            } else {
                true
            }
        });
        !list.iter().any(is_cloud_row)
    } else {
        true
    };
    // The comment date says nothing about the date of the discussion root.
    c.posted_alerts.forget(|owner, id, date| {
        owner == chat
            && match date {
                Some(date) => matches(id, date),
                None if matches!(scope, HistoryDeleteScope::All) && max_date.is_none() => {
                    max_id <= 0 || id <= max_i64
                }
                None => removed_ids.contains(&id),
            }
    });
    if cloud_empty && matches!(scope, HistoryDeleteScope::All) {
        if let Some(dialog) = c.dialogs.get_mut(&key) {
            dialog.unread_count = 0;
            dialog.unread_mark = false;
        }
        super::pinned::clear_chat(c, key);
        super::unread_alerts::clear_chat(c, key);
    } else {
        super::pinned::prune_chat_ids(c, key, &removed_ids);
    }
    refresh_cloud_dialog_preview(c, key);
    if let Some(info) = c.chat_info.as_mut().filter(|i| i.chat == chat) {
        if cloud_empty && matches!(scope, HistoryDeleteScope::All) {
            c.chat_info = None;
            c.channel_boost = None;
        } else if !removed_ids.is_empty() {
            info.shared_items
                .retain(|item| !removed_ids.contains(&item.message_id));
        }
    }
}

pub(crate) fn refresh_cloud_dialog_preview(c: &mut TelegramClient, key: i64) {
    let newest = c.messages.get(&key).and_then(|list| list.last()).map(|m| {
        (
            crate::updates::message_preview(m),
            crate::updates::message_preview_thumb(m),
            m.date,
        )
    });
    if let Some(d) = c.dialogs.get_mut(&key) {
        if let Some((text, thumb, date)) = newest {
            let now_secs = unix_time_secs() as i32;
            d.preview = text;
            d.preview_thumb_bytes = thumb;
            d.last_date = date;
            d.time_label = format_time_label(date, now_secs);
        } else {
            d.preview.clear();
            d.preview_thumb_bytes = None;
        }
    }
}

pub(super) fn is_cloud_row(message: &crate::model::ChatMessage) -> bool {
    matches!(
        message.delivery,
        crate::DeliveryState::Sent | crate::DeliveryState::Read
    )
}

pub(super) fn latest_message_id(c: &TelegramClient, chat: ChatId) -> i32 {
    c.messages
        .get(&chat.stable_key())
        .and_then(|list| {
            list.iter()
                .filter(|m| is_cloud_row(m))
                .filter_map(|m| i32::try_from(m.id).ok())
                .filter(|&id| id > 0)
                .max()
        })
        .unwrap_or(0)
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
