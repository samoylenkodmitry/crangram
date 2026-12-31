//! A query owns its placements. Either RPC can arrive first.
use std::{collections::HashSet, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{enums, types},
};

use super::{TelegramClient, directory_row, sync};
use crate::{DirtySlices, SponsoredKey, SponsoredPeer};

#[derive(Default)]
pub(in crate::client) struct Placements {
    pending: Vec<types::SponsoredPeer>,
    after_mine: Option<usize>,
    pub(in crate::client) viewed: HashSet<SponsoredKey>,
}

pub(in crate::client) fn receive(c: &mut TelegramClient, bytes: &[u8]) {
    let Ok(enums::contacts::SponsoredPeers::SponsoredPeers(result)) =
        enums::contacts::SponsoredPeers::from_bytes(bytes)
    else {
        return;
    };
    sync::ingest_users_chats(c, &result.users, &result.chats);
    c.placements.pending = result.peers;
    place(c);
}

pub(super) fn directory_ready(c: &mut TelegramClient, count: usize) {
    c.placements.after_mine = Some(count);
    place(c);
}

fn place(c: &mut TelegramClient) {
    let Some(mut index) = c.placements.after_mine else {
        return;
    };
    if c.placements.pending.is_empty() || index > c.search_results.len() {
        return;
    }
    let mut placements = Vec::new();
    for item in std::mem::take(&mut c.placements.pending) {
        let chat = crate::updates::peer_to_chat_id(&item.peer);
        if item.random_id.is_empty()
            || !super::known_peer(c, chat)
            || c.search_results[..index].iter().any(|d| d.id == chat)
        {
            continue;
        }
        let row = directory_row(c, chat);
        if !c.dialog_search.filters.includes_dialog(&row) {
            continue;
        }
        c.search_results.retain(|d| d.id != chat);
        c.search_results.insert(index, row);
        index += 1;
        placements.push(SponsoredPeer {
            key: SponsoredKey {
                chat,
                random_id: item.random_id.into(),
            },
            sponsor: item.sponsor_info.filter(|s| !s.trim().is_empty()),
            additional: item.additional_info.filter(|s| !s.trim().is_empty()),
        });
    }
    c.dialog_search.placements = placements.into();
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(in crate::client) fn current(c: &TelegramClient, key: &SponsoredKey) -> bool {
    c.dialog_search.placements.iter().any(|p| p.key == *key)
}

pub(in crate::client) fn remove(c: &mut TelegramClient, key: Option<&SponsoredKey>) {
    let rows = &mut c.dialog_search.placements;
    if rows.is_empty() {
        return;
    }
    c.search_results.retain(|d| {
        !rows
            .iter()
            .any(|p| p.key.chat == d.id && key.is_none_or(|k| *k == p.key))
    });
    Arc::make_mut(rows).retain(|p| key.is_some_and(|k| *k != p.key));
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}
