//! The search panel records the peer the user chose, never the typed search.
use std::sync::Arc;

use super::{TelegramClient, sync};
use crate::{
    AuthStage, ChatId, DirtySlices, RecentPeer,
    storage::{
        SessionRecord,
        recent_searches::{load_recent_searches, save_recent_searches},
    },
};

struct Entry {
    key: i64,
    // A remote match can precede the dialog page that contains its chat.
    peer: Option<RecentPeer>,
}

#[derive(Default)]
pub(super) struct RecentSearches(Vec<Entry>);

impl RecentSearches {
    pub(super) fn restore(session: &SessionRecord) -> Self {
        let ids = load_recent_searches(session).unwrap_or_else(|err| {
            log::warn!("Could not restore recent searches: {err}");
            Vec::new()
        });
        Self(
            ids.into_iter()
                .map(|key| Entry { key, peer: None })
                .collect(),
        )
    }

    pub(super) fn visible(&self, c: &TelegramClient) -> Arc<[RecentPeer]> {
        self.0
            .iter()
            .filter_map(|entry| {
                c.dialogs
                    .get(&entry.key)
                    .filter(|d| !d.id.is_secret())
                    .map(RecentPeer::from)
                    .or_else(|| {
                        let mut peer = entry.peer.clone()?;
                        if let Some(bytes) = c.avatar_cache.get(&entry.key) {
                            peer.avatar_bytes = Some(bytes.clone());
                        }
                        Some(peer)
                    })
            })
            .collect()
    }
}

fn changed(c: &mut TelegramClient) {
    if let Err(err) = save_recent_searches(&c.session, c.recent_searches.0.iter().map(|e| e.key)) {
        log::warn!("Could not save recent searches: {err}");
        c.status_banner = Some("Could not save search history changes on this device".to_owned());
        c.mark_dirty();
    } else {
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(super) fn record(c: &mut TelegramClient, peer: RecentPeer) {
    if peer.id.is_secret() || !matches!(c.auth_stage, AuthStage::Authorized) {
        return;
    }
    let key = peer.id.stable_key();
    let entries = &mut c.recent_searches.0;
    entries.retain(|e| e.key != key);
    entries.insert(
        0,
        Entry {
            key,
            peer: Some(peer),
        },
    );
    changed(c);
}

pub(super) fn open(c: &mut TelegramClient, chat: ChatId) {
    let peer = c
        .dialogs
        .get(&chat.stable_key())
        .filter(|d| d.id == chat)
        .or_else(|| c.search_results.iter().find(|d| d.id == chat))
        .map(RecentPeer::from)
        .or_else(|| {
            // Telegram can return frequent contacts before their dialog page.
            c.top_peers
                .peers
                .iter()
                .find(|entry| c.top_peers.enabled && entry.chat_id == chat)
                .map(|entry| RecentPeer {
                    id: chat,
                    title: entry.title.clone(),
                    avatar_color: entry.avatar_color,
                    avatar_bytes: entry.avatar_bytes.clone(),
                    detail: entry.username.as_ref().map(|name| format!("@{name}")),
                    is_saved: chat.is_saved_messages(c.session.user_id),
                })
        })
        .or_else(|| {
            c.recent_searches
                .0
                .iter()
                .filter_map(|e| e.peer.as_ref())
                .find(|p| p.id == chat)
                .cloned()
        });
    let Some(peer) = peer else { return };
    record(c, peer);
    c.pending_notification = None;
    sync::handle_open_chat(c, Some(chat));
}

pub(super) fn forget(c: &mut TelegramClient, chat: ChatId) {
    let entries = &mut c.recent_searches.0;
    if let Some(index) = entries.iter().position(|e| e.key == chat.stable_key()) {
        entries.remove(index);
        changed(c);
    }
}

pub(super) fn clear(c: &mut TelegramClient) {
    c.recent_searches.0.clear();
    changed(c);
}
