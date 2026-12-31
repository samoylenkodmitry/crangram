//! On-demand public gifts for the open user or channel.
use std::{collections::HashSet, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::payments, types},
};

use super::{PendingRpc, TelegramClient, stars_history, sync};
use crate::{
    AuthStage, ChatId, DirtySlices, GiftCollection, ProfileGift, ProfileGiftKey, ProfileGifts,
    SearchPhase, SharedBytes, StarsPage,
    updates::{gift_name, inline_photo_preview, peer_to_chat_id},
};

pub(super) const PAGE_LIMIT: i32 = 30;

fn current(c: &mut TelegramClient) -> Option<&mut ProfileGifts> {
    c.chat_info
        .as_mut()?
        .extended
        .gifts
        .as_mut()
        .map(Arc::make_mut)
}

fn peer(c: &TelegramClient, chat: ChatId) -> Option<enums::InputPeer> {
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || !matches!(chat, ChatId::User(_) | ChatId::Channel(_))
    {
        return None;
    }
    c.chat_info
        .as_ref()
        .filter(|info| info.chat == chat)?
        .extended
        .gifts
        .as_ref()?;
    c.input_peer_for(chat)
}

pub(super) fn load(c: &mut TelegramClient, chat: ChatId, collection: Option<i32>, page: StarsPage) {
    let Some(target) = peer(c, chat) else { return };
    let Some(state) = current(c) else { return };
    if collection.is_some_and(|id| !state.collections.iter().any(|row| row.id == id)) {
        return;
    }
    let first = state.page.is_none();
    if collection != state.collection {
        if page == StarsPage::Older {
            return;
        }
        state.collection = collection;
        state.page = None;
    }
    if state.page.is_none() && page == StarsPage::Older {
        return;
    }
    let Some(offset) = stars_history::offset(state.page.get_or_insert_default(), page) else {
        return;
    };
    c.profile_gifts_seq = c.profile_gifts_seq.wrapping_add(1);
    let request = payments::GetSavedStarGifts {
        exclude_unsaved: true,
        exclude_saved: false,
        exclude_unlimited: false,
        exclude_unique: false,
        sort_by_value: false,
        exclude_upgradable: false,
        exclude_unupgradable: false,
        peer_color_available: false,
        exclude_hosted: false,
        peer: target,
        collection_id: collection,
        offset,
        limit: PAGE_LIMIT,
    };
    let phase = stars_history::submit(c, &request, PendingRpc::ProfileGifts(c.profile_gifts_seq));
    if let Some(list) = current(c).and_then(|s| s.page.as_mut()) {
        list.phase = phase;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    if first {
        request_collections(c, chat);
    }
}

pub(super) fn retry_collections(c: &mut TelegramClient, chat: ChatId) {
    if current(c).is_some_and(|s| {
        matches!(
            s.collection_phase,
            SearchPhase::Offline | SearchPhase::Failed
        )
    }) {
        request_collections(c, chat);
    }
}

fn request_collections(c: &mut TelegramClient, chat: ChatId) {
    let Some(peer) = peer(c, chat) else { return };
    c.gift_collections_seq = c.gift_collections_seq.wrapping_add(1);
    let phase = stars_history::submit(
        c,
        &payments::GetStarGiftCollections { peer, hash: 0 },
        PendingRpc::GiftCollections(c.gift_collections_seq),
    );
    if let Some(state) = current(c) {
        state.collection_phase = phase;
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn collections_failed(c: &mut TelegramClient, seq: u64) {
    if c.gift_collections_seq == seq
        && let Some(state) = current(c)
        && state.collection_phase == SearchPhase::Loading
    {
        state.collection_phase = SearchPhase::Failed;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(super) fn collections(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if c.gift_collections_seq != seq {
        return;
    }
    let Ok(tabs) = types::payments::StarGiftCollections::from_bytes(body) else {
        return collections_failed(c, seq);
    };
    if let Some(state) = current(c)
        && state.collection_phase == SearchPhase::Loading
    {
        let mut seen = HashSet::new();
        state.collections = tabs
            .collections
            .into_iter()
            .filter(|t| !t.title.trim().is_empty() && seen.insert(t.collection_id))
            .map(|t| GiftCollection {
                id: t.collection_id,
                title: t.title,
            })
            .collect();
        state.collection_phase = SearchPhase::Ready;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64) {
    if c.profile_gifts_seq == seq
        && let Some(list) = current(c).and_then(|s| s.page.as_mut())
        && list.phase == SearchPhase::Loading
    {
        list.phase = SearchPhase::Failed;
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

pub(super) fn receive(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if c.profile_gifts_seq != seq {
        return;
    }
    let Some(list) = c
        .chat_info
        .as_ref()
        .and_then(|i| i.extended.gifts.as_ref())
        .and_then(|s| s.page.as_ref())
        .filter(|p| p.phase == SearchPhase::Loading)
    else {
        return;
    };
    let Ok(response) = types::payments::SavedStarGifts::from_bytes(body) else {
        return failed(c, seq);
    };
    let next = response.next_offset.filter(|v| !v.is_empty());
    if next.is_some() && next == list.next_offset {
        return failed(c, seq);
    }
    sync::ingest_users_chats(c, &response.users, &response.chats);
    let rows = response
        .gifts
        .into_iter()
        .filter_map(|g| visible(c, g))
        .collect::<Vec<_>>();
    let Some(list) = current(c).and_then(|s| s.page.as_mut()) else {
        return;
    };
    if list.next_offset.is_none() {
        list.entries = Arc::default();
    }
    let entries = Arc::make_mut(&mut list.entries);
    let mut seen: HashSet<_> = entries.iter().filter_map(|row| row.key).collect();
    entries.extend(
        rows.into_iter()
            .filter(|r| r.key.is_none_or(|k| seen.insert(k))),
    );
    list.phase = SearchPhase::Ready;
    list.next_offset = next;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn thumbnail(doc: &enums::Document) -> Option<SharedBytes> {
    match doc {
        enums::Document::Document(d) => inline_photo_preview(d.thumbs.as_deref()?),
        enums::Document::Empty(_) => None,
    }
}

fn visible(c: &TelegramClient, row: types::SavedStarGift) -> Option<ProfileGift> {
    if row.unsaved || row.refunded {
        return None;
    }
    let sender = if row.name_hidden {
        None
    } else {
        row.from_id
            .as_ref()
            .map(|peer| sync::display_name_for_peer(c, peer_to_chat_id(peer)))
    };
    let name = gift_name(&row.gift);
    let mut attributes = Vec::new();
    let (key, name, preview, hosted) = match row.gift {
        enums::StarGift::StarGift(g) => {
            let key = row
                .saved_id
                .map(ProfileGiftKey::Saved)
                .or_else(|| row.msg_id.map(ProfileGiftKey::Message));
            let label = name.unwrap_or_else(|| {
                if g.birthday {
                    "Birthday gift".into()
                } else {
                    "Star gift".into()
                }
            });
            if g.stars > 0 {
                attributes.push(format!("{} Stars", g.stars));
            }
            (key, label, thumbnail(&g.sticker), false)
        }
        enums::StarGift::Unique(g) => {
            if g.burned {
                return None;
            }
            let mut image = None;
            for attr in g.attributes {
                use enums::StarGiftAttribute as A;
                match attr {
                    A::Model(m) => {
                        image = thumbnail(&m.document);
                        attributes.push(format!("Model · {}", m.name));
                    }
                    A::Pattern(p) => attributes.push(format!("Symbol · {}", p.name)),
                    A::Backdrop(b) => attributes.push(format!("Backdrop · {}", b.name)),
                    A::OriginalDetails(_) => {}
                }
            }
            (
                Some(ProfileGiftKey::Collectible(g.id)),
                name.unwrap_or_else(|| "Collectible".into()),
                image,
                g.host_id.is_some(),
            )
        }
    };
    Some(ProfileGift {
        key,
        name,
        sender,
        preview,
        attributes,
        pinned: row.pinned_to_top,
        hosted,
    })
}
