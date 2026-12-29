//! Client orchestration for synchronized frequent peers (`contacts.getTopPeers`,
//! `contacts.resetTopPeerRating`, `contacts.toggleTopPeers`) (`D10`).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    ChatId, DirtySlices, TopPeerCategoryKind, TopPeerEntry, TopPeersState, updates::peer_to_chat_id,
};

const TOP_PEERS_LIMIT: i32 = 20;

pub(crate) fn fetch(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        c.top_peers.loading = false;
        c.top_peers.error = Some("Reconnect to refresh frequent peers".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    if c.top_peers.loading {
        return;
    }
    c.top_peers.loading = true;
    c.top_peers.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);

    let req = functions::contacts::GetTopPeers {
        correspondents: true,
        bots_pm: true,
        bots_inline: false,
        phone_calls: false,
        forward_users: false,
        forward_chats: false,
        groups: true,
        channels: true,
        bots_app: false,
        bots_guestchat: false,
        offset: 0,
        limit: TOP_PEERS_LIMIT,
        hash: 0,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetTopPeers,
    ) {
        c.top_peers.loading = false;
        c.top_peers.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn on_top_peers_result(c: &mut TelegramClient, body: &[u8]) {
    c.top_peers.loading = false;
    let Ok(resp) = enums::contacts::TopPeers::from_bytes(body) else {
        c.top_peers.error = Some("Unexpected frequent peers reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    };
    c.top_peers.error = None;
    match resp {
        enums::contacts::TopPeers::NotModified(_) => {
            c.top_peers.enabled = true;
        }
        enums::contacts::TopPeers::Disabled(_) => {
            c.top_peers.enabled = false;
            c.top_peers.peers.clear();
        }
        enums::contacts::TopPeers::TopPeers(data) => {
            c.top_peers.enabled = true;
            sync::ingest_users_chats(c, &data.users, &data.chats);
            let mut best_by_chat: HashMap<i64, TopPeerEntry> = HashMap::new();
            for group in &data.categories {
                let Some(category) = TopPeerCategoryKind::from_tl(&group.category) else {
                    continue;
                };
                for item in &group.peers {
                    let chat_id = peer_to_chat_id(&item.peer);
                    let key = chat_id.stable_key();
                    let (title, username) = peer_display(c, chat_id);
                    let avatar_bytes = c.avatar_cache.get(&key).cloned();
                    let rating = if item.rating.is_finite() {
                        item.rating
                    } else {
                        0.0
                    };
                    let entry = TopPeerEntry {
                        chat_id,
                        category,
                        title,
                        username,
                        avatar_color: (key.unsigned_abs() % 7) as u8,
                        avatar_bytes,
                        rating,
                    };
                    match best_by_chat.get(&key) {
                        Some(existing) if existing.rating >= entry.rating => {}
                        _ => {
                            best_by_chat.insert(key, entry);
                        }
                    }
                }
            }
            let mut peers: Vec<TopPeerEntry> = best_by_chat.into_values().collect();
            peers.sort_by(|a, b| {
                b.rating
                    .total_cmp(&a.rating)
                    .then_with(|| a.title.cmp(&b.title))
            });
            c.top_peers.peers = peers;
        }
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_top_peers_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.top_peers.loading = false;
    c.top_peers.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_remove_top_peer(
    c: &mut TelegramClient,
    chat: ChatId,
    category: TopPeerCategoryKind,
) {
    if !c.link.is_ready() {
        c.top_peers.error = Some("Reconnect to remove a frequent peer".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        c.top_peers.error = Some("Peer is unavailable for rating reset".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    };
    let Some(pos) = c.top_peers.peers.iter().position(|p| p.chat_id == chat) else {
        return;
    };
    let removed = c.top_peers.peers.remove(pos);
    c.top_peers.busy = true;
    c.top_peers.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);

    let req = functions::contacts::ResetTopPeerRating {
        category: category.to_tl(),
        peer,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ResetTopPeerRating {
            removed: Box::new(removed.clone()),
        },
    ) {
        restore_entry(c, removed);
        c.top_peers.busy = has_pending_mutations(c);
        c.top_peers.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn handle_clear_all_top_peers(c: &mut TelegramClient) {
    if c.top_peers.peers.is_empty() {
        return;
    }
    if !c.link.is_ready() {
        c.top_peers.error = Some("Reconnect to clear frequent peers".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    let entries = std::mem::take(&mut c.top_peers.peers);
    c.top_peers.busy = true;
    c.top_peers.error = None;
    let mut first_error: Option<String> = None;

    for entry in entries {
        let Some(peer) = c.input_peer_for(entry.chat_id) else {
            restore_entry(c, entry);
            first_error.get_or_insert_with(|| "Some peers could not be resolved".into());
            continue;
        };
        let req = functions::contacts::ResetTopPeerRating {
            category: entry.category.to_tl(),
            peer,
        };
        if let Err(reason) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::ResetTopPeerRating {
                removed: Box::new(entry.clone()),
            },
        ) {
            restore_entry(c, entry);
            first_error.get_or_insert(reason);
        }
    }
    c.top_peers.busy = has_pending_mutations(c);
    c.top_peers.error = first_error;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_reset_rating_result(c: &mut TelegramClient, removed: TopPeerEntry, body: &[u8]) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        restore_entry(c, removed);
        c.top_peers.error = Some("Telegram declined removing the frequent peer".into());
    }
    c.top_peers.busy = has_pending_mutations(c);
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_reset_rating_error(
    c: &mut TelegramClient,
    removed: TopPeerEntry,
    err: &RpcErrorInfo,
) {
    restore_entry(c, removed);
    c.top_peers.busy = has_pending_mutations(c);
    c.top_peers.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TopPeersToggle {
    Enabled,
    Disabled,
}

#[derive(Clone, Debug)]
pub(crate) struct ToggleTopPeersPending {
    pub(crate) enabled: bool,
    pub(crate) previous_enabled: bool,
    pub(crate) previous_peers: Vec<TopPeerEntry>,
}

pub(crate) fn handle_toggle_top_peers(c: &mut TelegramClient, toggle: TopPeersToggle) {
    let enabled = toggle == TopPeersToggle::Enabled;
    if !c.link.is_ready() {
        c.top_peers.error = Some("Reconnect to change frequent peer suggestions".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    let previous_enabled = c.top_peers.enabled;
    let previous_peers = c.top_peers.peers.clone();
    c.top_peers.enabled = enabled;
    if !enabled {
        c.top_peers.peers.clear();
    }
    c.top_peers.busy = true;
    c.top_peers.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);

    let pending = ToggleTopPeersPending {
        enabled,
        previous_enabled,
        previous_peers: previous_peers.clone(),
    };
    let req = functions::contacts::ToggleTopPeers { enabled };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ToggleTopPeers(Box::new(pending)),
    ) {
        c.top_peers.enabled = previous_enabled;
        c.top_peers.peers = previous_peers;
        c.top_peers.busy = has_pending_mutations(c);
        c.top_peers.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn on_toggle_top_peers_result(
    c: &mut TelegramClient,
    pending: ToggleTopPeersPending,
    body: &[u8],
) {
    c.top_peers.busy = has_pending_mutations(c);
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.top_peers.enabled = pending.previous_enabled;
        c.top_peers.peers = pending.previous_peers;
        c.top_peers.error = Some("Telegram rejected the frequent peers setting".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    c.top_peers.error = None;
    c.status_banner = Some(if pending.enabled {
        "Frequent peer suggestions enabled".into()
    } else {
        "Frequent peer suggestions turned off".into()
    });
    if pending.enabled {
        fetch(c);
    }
    c.mark_dirty();
}

pub(crate) fn on_toggle_top_peers_error(
    c: &mut TelegramClient,
    pending: ToggleTopPeersPending,
    err: &RpcErrorInfo,
) {
    c.top_peers.enabled = pending.previous_enabled;
    c.top_peers.peers = pending.previous_peers;
    c.top_peers.busy = has_pending_mutations(c);
    c.top_peers.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut dirty = false;
    if c.top_peers.loading {
        c.top_peers.loading = false;
        dirty = true;
    }
    let mut restored_entries = Vec::new();
    let mut toggle_rollback: Option<(bool, Vec<TopPeerEntry>)> = None;
    for pending in c.pending_rpcs.values() {
        match pending {
            PendingRpc::ResetTopPeerRating { removed } => {
                restored_entries.push((**removed).clone());
            }
            PendingRpc::ToggleTopPeers(pending) => {
                toggle_rollback = Some((pending.previous_enabled, pending.previous_peers.clone()));
            }
            _ => {}
        }
    }
    for entry in restored_entries {
        restore_entry(c, entry);
        dirty = true;
    }
    if let Some((prev_enabled, prev_peers)) = toggle_rollback {
        c.top_peers.enabled = prev_enabled;
        c.top_peers.peers = prev_peers;
        dirty = true;
    }
    if c.top_peers.busy {
        c.top_peers.busy = false;
        c.top_peers.error = Some("Disconnected from Telegram".into());
        dirty = true;
    }
    if dirty {
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.top_peers = TopPeersState::default();
}

fn has_pending_mutations(c: &TelegramClient) -> bool {
    c.pending_rpcs.values().any(|p| {
        matches!(
            p,
            PendingRpc::ResetTopPeerRating { .. } | PendingRpc::ToggleTopPeers { .. }
        )
    })
}

fn restore_entry(c: &mut TelegramClient, entry: TopPeerEntry) {
    if !c.top_peers.peers.iter().any(|p| p.chat_id == entry.chat_id) {
        c.top_peers.peers.push(entry);
        c.top_peers.peers.sort_by(|a, b| {
            b.rating
                .total_cmp(&a.rating)
                .then_with(|| a.title.cmp(&b.title))
        });
    }
}

fn peer_display(c: &TelegramClient, chat: ChatId) -> (String, Option<String>) {
    match chat {
        ChatId::User(uid) => c.users.get(&uid).map_or_else(
            || (format!("User {uid}"), None),
            |u| {
                let full = format!("{} {}", u.first_name, u.last_name)
                    .trim()
                    .to_owned();
                let title = if full.is_empty() {
                    u.username
                        .as_deref()
                        .map_or_else(|| format!("User {uid}"), |n| format!("@{n}"))
                } else {
                    full
                };
                (title, u.username.clone())
            },
        ),
        ChatId::Group(cid) | ChatId::Channel(cid) => c.chats.get(&cid).map_or_else(
            || (format!("Chat {cid}"), None),
            |ch| (ch.title.clone(), ch.username.clone()),
        ),
        ChatId::Secret(sid) => (format!("Secret {sid}"), None),
    }
}
