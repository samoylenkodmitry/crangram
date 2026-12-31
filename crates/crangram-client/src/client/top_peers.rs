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

const TOP_PEERS_PAGE_LIMIT: i32 = 20;
const MAX_TOP_PEERS_PER_CATEGORY: i32 = 200;

const INITIAL_CATEGORIES: [TopPeerCategoryKind; 4] = [
    TopPeerCategoryKind::Correspondents,
    TopPeerCategoryKind::BotsPm,
    TopPeerCategoryKind::Groups,
    TopPeerCategoryKind::Channels,
];

/// Client-side storage of raw `(chat_id, category)` memberships and pagination state
/// kept outside the deduplicated UI display rows.
#[derive(Clone, Debug, Default)]
pub(crate) struct TopPeerStore {
    pub(crate) memberships: Vec<TopPeerEntry>,
    pub(crate) fetch_generation: u64,
    pub(crate) staged: Vec<TopPeerEntry>,
    pub(crate) queued_pages: Vec<(TopPeerCategoryKind, i32)>,
}

#[derive(Clone, Debug)]
pub(crate) struct TopPeersPagePending {
    pub(crate) generation: u64,
    pub(crate) offset: i32,
}

pub(crate) fn fetch(c: &mut TelegramClient) {
    if !c.top_peers.enabled || has_pending_disable(c) {
        c.top_peers.loading = false;
        c.top_peers.peers.clear();
        c.top_peer_store.memberships.clear();
        c.top_peer_store.staged.clear();
        c.top_peer_store.queued_pages.clear();
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    if !c.link.is_ready() {
        c.top_peers.loading = false;
        c.top_peers.error = Some("Reconnect to refresh frequent peers".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    if c.top_peers.loading {
        return;
    }
    c.top_peer_store.fetch_generation = c.top_peer_store.fetch_generation.wrapping_add(1);
    let generation = c.top_peer_store.fetch_generation;
    c.top_peer_store.staged.clear();
    c.top_peer_store.queued_pages.clear();
    c.top_peers.loading = true;
    c.top_peers.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);

    if let Err(reason) = send_page(c, generation, 0, &INITIAL_CATEGORIES) {
        c.top_peers.loading = false;
        c.top_peers.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(super) fn load_avatar(c: &mut TelegramClient, chat: ChatId) {
    if c.top_peers.enabled
        && !has_pending_disable(c)
        && c.top_peers
            .peers
            .iter()
            .any(|peer| peer.chat_id == chat && peer.avatar_bytes.is_none())
    {
        sync::queue_peer_avatar(c, chat);
    }
}

pub(crate) fn on_top_peers_result(
    c: &mut TelegramClient,
    pending: TopPeersPagePending,
    body: &[u8],
) {
    if pending.generation != c.top_peer_store.fetch_generation
        || !c.top_peers.enabled
        || has_pending_disable(c)
    {
        return;
    }
    let Ok(resp) = enums::contacts::TopPeers::from_bytes(body) else {
        abort_fetch(
            c,
            Some("Unexpected frequent peers reply from Telegram".into()),
        );
        return;
    };
    c.top_peers.error = None;
    match resp {
        enums::contacts::TopPeers::NotModified(_) => {
            c.top_peers.loading = false;
            c.top_peer_store.staged.clear();
            c.top_peer_store.queued_pages.clear();
            rebuild_display_peers(c);
        }
        enums::contacts::TopPeers::Disabled(_) => {
            c.top_peers.enabled = false;
            c.top_peers.loading = false;
            c.top_peer_store.memberships.clear();
            c.top_peer_store.staged.clear();
            c.top_peer_store.queued_pages.clear();
            c.top_peers.peers.clear();
        }
        enums::contacts::TopPeers::TopPeers(data) => {
            sync::ingest_users_chats(c, &data.users, &data.chats);
            for group in &data.categories {
                let Some(category) = TopPeerCategoryKind::from_tl(&group.category) else {
                    continue;
                };
                for item in &group.peers {
                    let chat_id = peer_to_chat_id(&item.peer);
                    let key = chat_id.stable_key();
                    let (title, username) = peer_display(c, chat_id);
                    let rating = if item.rating.is_finite() {
                        item.rating
                    } else {
                        0.0
                    };
                    upsert_membership(
                        &mut c.top_peer_store.staged,
                        TopPeerEntry {
                            chat_id,
                            category,
                            title,
                            username,
                            avatar_color: (key.unsigned_abs() % 7) as u8,
                            online: false,
                            avatar_bytes: None,
                            rating,
                        },
                    );
                }
                let received = i32::try_from(group.peers.len()).unwrap_or(i32::MAX);
                let next_offset = pending.offset.saturating_add(received);
                if received > 0
                    && next_offset < group.count
                    && next_offset < MAX_TOP_PEERS_PER_CATEGORY
                {
                    if let Some(slot) = c
                        .top_peer_store
                        .queued_pages
                        .iter_mut()
                        .find(|(cat, _)| *cat == category)
                    {
                        slot.1 = next_offset;
                    } else {
                        c.top_peer_store.queued_pages.push((category, next_offset));
                    }
                }
            }

            if let Some((next_offset, next_categories)) = take_next_page_batch(c) {
                if let Err(reason) = send_page(c, pending.generation, next_offset, &next_categories)
                {
                    abort_fetch(c, Some(reason));
                }
                return;
            }

            c.top_peer_store.memberships = std::mem::take(&mut c.top_peer_store.staged);
            c.top_peers.loading = false;
            rebuild_display_peers(c);
        }
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_top_peers_error(
    c: &mut TelegramClient,
    pending: &TopPeersPagePending,
    err: &RpcErrorInfo,
) {
    if pending.generation != c.top_peer_store.fetch_generation {
        return;
    }
    abort_fetch(c, Some(format_rpc_error(err)));
}

pub(crate) fn handle_remove_top_peer(
    c: &mut TelegramClient,
    chat: ChatId,
    preferred_category: TopPeerCategoryKind,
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
    let mut removed_entries = Vec::new();
    let mut kept = Vec::with_capacity(c.top_peer_store.memberships.len());
    for entry in std::mem::take(&mut c.top_peer_store.memberships) {
        if entry.chat_id == chat {
            removed_entries.push(entry);
        } else {
            kept.push(entry);
        }
    }
    c.top_peer_store.memberships = kept;
    if removed_entries.is_empty() {
        return;
    }
    removed_entries.sort_by_key(|entry| entry.category != preferred_category);
    invalidate_in_flight_fetch(c);
    rebuild_display_peers(c);
    c.top_peers.busy = true;
    c.top_peers.error = None;

    let mut first_error: Option<String> = None;
    for entry in removed_entries {
        let req = functions::contacts::ResetTopPeerRating {
            category: entry.category.to_tl(),
            peer: peer.clone(),
        };
        if let Err(reason) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::ResetTopPeerRating {
                removed: Box::new(entry.clone()),
            },
        ) {
            restore_membership(c, entry);
            first_error.get_or_insert(reason);
        }
    }
    c.top_peers.busy = has_pending_mutations(c);
    c.top_peers.error = first_error;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_clear_all_top_peers(c: &mut TelegramClient) {
    if c.top_peer_store.memberships.is_empty() {
        return;
    }
    if !c.link.is_ready() {
        c.top_peers.error = Some("Reconnect to clear frequent peers".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    invalidate_in_flight_fetch(c);
    let entries = std::mem::take(&mut c.top_peer_store.memberships);
    c.top_peers.peers.clear();
    c.top_peers.busy = true;
    c.top_peers.error = None;
    let mut first_error: Option<String> = None;

    for entry in entries {
        let Some(peer) = c.input_peer_for(entry.chat_id) else {
            restore_membership(c, entry);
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
            restore_membership(c, entry);
            first_error.get_or_insert(reason);
        }
    }
    c.top_peers.busy = has_pending_mutations(c);
    c.top_peers.error = first_error;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_reset_rating_result(c: &mut TelegramClient, removed: TopPeerEntry, body: &[u8]) {
    if !matches!(bool::from_bytes(body), Ok(true)) {
        restore_membership(c, removed);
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
    restore_membership(c, removed);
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
    pub(crate) previous_memberships: Vec<TopPeerEntry>,
}

pub(crate) fn handle_toggle_top_peers(c: &mut TelegramClient, toggle: TopPeersToggle) {
    let enabled = toggle == TopPeersToggle::Enabled;
    if !c.link.is_ready() {
        c.top_peers.error = Some("Reconnect to change frequent peer suggestions".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    invalidate_in_flight_fetch(c);
    let previous_enabled = c.top_peers.enabled;
    let previous_memberships = c.top_peer_store.memberships.clone();
    c.top_peers.enabled = enabled;
    if !enabled {
        c.top_peer_store.memberships.clear();
        c.top_peers.peers.clear();
    }
    c.top_peers.busy = true;
    c.top_peers.error = None;
    c.mark_dirty_slices(DirtySlices::DIALOGS);

    let pending = ToggleTopPeersPending {
        enabled,
        previous_enabled,
        previous_memberships: previous_memberships.clone(),
    };
    let req = functions::contacts::ToggleTopPeers { enabled };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ToggleTopPeers(Box::new(pending)),
    ) {
        c.top_peers.enabled = previous_enabled;
        c.top_peer_store.memberships = previous_memberships;
        rebuild_display_peers(c);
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
        c.top_peer_store.memberships = pending.previous_memberships;
        rebuild_display_peers(c);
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
    } else {
        c.top_peer_store.memberships.clear();
        c.top_peers.peers.clear();
    }
    c.mark_dirty();
}

pub(crate) fn on_toggle_top_peers_error(
    c: &mut TelegramClient,
    pending: ToggleTopPeersPending,
    err: &RpcErrorInfo,
) {
    c.top_peers.enabled = pending.previous_enabled;
    c.top_peer_store.memberships = pending.previous_memberships;
    rebuild_display_peers(c);
    c.top_peers.busy = has_pending_mutations(c);
    c.top_peers.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut dirty = false;
    if c.top_peers.loading {
        invalidate_in_flight_fetch(c);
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
                toggle_rollback = Some((
                    pending.previous_enabled,
                    pending.previous_memberships.clone(),
                ));
            }
            _ => {}
        }
    }
    for entry in restored_entries {
        restore_membership(c, entry);
        dirty = true;
    }
    if let Some((prev_enabled, prev_memberships)) = toggle_rollback {
        c.top_peers.enabled = prev_enabled;
        c.top_peer_store.memberships = prev_memberships;
        rebuild_display_peers(c);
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
    c.top_peer_store = TopPeerStore::default();
}

fn send_page(
    c: &mut TelegramClient,
    generation: u64,
    offset: i32,
    categories: &[TopPeerCategoryKind],
) -> Result<(), String> {
    let req = functions::contacts::GetTopPeers {
        correspondents: categories.contains(&TopPeerCategoryKind::Correspondents),
        bots_pm: categories.contains(&TopPeerCategoryKind::BotsPm),
        bots_inline: false,
        phone_calls: categories.contains(&TopPeerCategoryKind::PhoneCalls),
        forward_users: categories.contains(&TopPeerCategoryKind::ForwardUsers),
        forward_chats: categories.contains(&TopPeerCategoryKind::ForwardChats),
        groups: categories.contains(&TopPeerCategoryKind::Groups),
        channels: categories.contains(&TopPeerCategoryKind::Channels),
        bots_app: false,
        bots_guestchat: false,
        offset,
        limit: TOP_PEERS_PAGE_LIMIT,
        hash: 0,
    };
    tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetTopPeers(TopPeersPagePending { generation, offset }),
    )
    .map(|_| ())
}

fn take_next_page_batch(c: &mut TelegramClient) -> Option<(i32, Vec<TopPeerCategoryKind>)> {
    let next_offset = c
        .top_peer_store
        .queued_pages
        .iter()
        .map(|(_, offset)| *offset)
        .min()?;
    let mut batch = Vec::new();
    let mut remaining = Vec::new();
    for (cat, offset) in std::mem::take(&mut c.top_peer_store.queued_pages) {
        if offset == next_offset {
            batch.push(cat);
        } else {
            remaining.push((cat, offset));
        }
    }
    c.top_peer_store.queued_pages = remaining;
    Some((next_offset, batch))
}

fn invalidate_in_flight_fetch(c: &mut TelegramClient) {
    c.top_peer_store.fetch_generation = c.top_peer_store.fetch_generation.wrapping_add(1);
    c.top_peer_store.staged.clear();
    c.top_peer_store.queued_pages.clear();
    c.top_peers.loading = false;
}

fn abort_fetch(c: &mut TelegramClient, error: Option<String>) {
    c.top_peers.loading = false;
    c.top_peer_store.staged.clear();
    c.top_peer_store.queued_pages.clear();
    c.top_peers.error = error;
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

fn upsert_membership(entries: &mut Vec<TopPeerEntry>, entry: TopPeerEntry) {
    if let Some(existing) = entries
        .iter_mut()
        .find(|e| e.chat_id == entry.chat_id && e.category == entry.category)
    {
        if entry.rating > existing.rating {
            *existing = entry;
        }
    } else {
        entries.push(entry);
    }
}

fn restore_membership(c: &mut TelegramClient, entry: TopPeerEntry) {
    upsert_membership(&mut c.top_peer_store.memberships, entry);
    rebuild_display_peers(c);
}

fn rebuild_display_peers(c: &mut TelegramClient) {
    if !c.top_peers.enabled {
        c.top_peers.peers.clear();
        return;
    }
    let mut best_by_chat: HashMap<i64, TopPeerEntry> = HashMap::new();
    for entry in &c.top_peer_store.memberships {
        let key = entry.chat_id.stable_key();
        match best_by_chat.get(&key) {
            Some(existing) if existing.rating >= entry.rating => {}
            _ => {
                // A ranking page or a failed removal can predate the avatar download.
                let mut row = entry.clone();
                row.avatar_bytes = c.avatar_cache.get(&key).cloned();
                best_by_chat.insert(key, row);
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

/// The frequent contacts as the screen shows them, with who is online now.
pub(super) fn visible(c: &TelegramClient) -> TopPeersState {
    let mut state = c.top_peers.clone();
    for entry in &mut state.peers {
        if let ChatId::User(id) = entry.chat_id {
            entry.online = c.users.get(&id).is_some_and(|user| user.online);
        }
    }
    state
}

fn has_pending_mutations(c: &TelegramClient) -> bool {
    c.pending_rpcs.values().any(|p| {
        matches!(
            p,
            PendingRpc::ResetTopPeerRating { .. } | PendingRpc::ToggleTopPeers { .. }
        )
    })
}

fn has_pending_disable(c: &TelegramClient) -> bool {
    c.pending_rpcs
        .values()
        .any(|p| matches!(p, PendingRpc::ToggleTopPeers(pending) if !pending.enabled))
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
