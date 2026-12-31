//! Read-only account activity. Transaction pages cannot change the live Stars balance.

use std::{collections::HashMap, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, sync, tracked_rpc};
use crate::{
    AuthStage, DirtySlices, SearchPhase, StarAmount, StarTransaction, StarTransferStatus,
    StarsPage, updates::peer_to_chat_id,
};

const PAGE_LIMIT: i32 = 30;

fn progress(c: &mut TelegramClient, phase: SearchPhase) {
    c.self_extended_profile.stars_history.phase = phase;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn load(c: &mut TelegramClient, page: StarsPage) {
    let history = &mut c.self_extended_profile.stars_history;
    if !matches!(c.auth_stage, AuthStage::Authorized) || history.phase == SearchPhase::Loading {
        return;
    }
    let offset = match page {
        StarsPage::Latest => {
            *history = Default::default();
            String::new()
        }
        StarsPage::Older => {
            let Some(offset) = &history.next_offset else {
                return;
            };
            offset.to_owned()
        }
    };
    if !c.link.is_ready() {
        progress(c, SearchPhase::Offline);
        return;
    }
    let request = functions::payments::GetStarsTransactions {
        ton: false,
        inbound: false,
        outbound: false,
        ascending: false,
        subscription_id: None,
        peer: enums::InputPeer::Self_(types::InputPeerSelf),
        offset,
        limit: PAGE_LIMIT,
    };
    c.stars_history_seq = c.stars_history_seq.wrapping_add(1);
    let response = PendingRpc::StarsHistory(c.stars_history_seq);
    if tracked_rpc(&mut c.link, &mut c.pending_rpcs, &request, response).is_ok() {
        progress(c, SearchPhase::Loading);
    } else {
        progress(c, SearchPhase::Failed);
    }
}

fn source(c: &TelegramClient, peer: &enums::StarsTransactionPeer) -> String {
    use enums::StarsTransactionPeer as Peer;
    match peer {
        Peer::AppStore(_) => "App Store",
        Peer::PlayMarket(_) => "Google Play",
        Peer::PremiumBot(_) => "Premium Bot",
        Peer::Fragment(_) => "Fragment",
        Peer::Ads(_) => "Telegram Ads",
        Peer::Api(_) => "Telegram API",
        Peer::Unsupported(_) => "Unknown source",
        Peer::StarsTransactionPeer(p) => {
            return sync::display_name_for_peer(c, peer_to_chat_id(&p.peer));
        }
    }
    .to_owned()
}

fn transaction(c: &TelegramClient, row: types::StarsTransaction) -> Option<StarTransaction> {
    let enums::StarsAmount::StarsAmount(amount) = row.amount else {
        return None;
    };
    if row.id.is_empty() {
        return None;
    }
    Some(StarTransaction {
        id: row.id,
        amount: StarAmount::from_parts(amount.amount, amount.nanos)?,
        refund: row.refund,
        date: row.date,
        source: source(c, &row.peer),
        title: row.title.filter(|s| !s.trim().is_empty()),
        status: if row.failed {
            StarTransferStatus::Failed
        } else if row.pending {
            StarTransferStatus::Pending
        } else {
            StarTransferStatus::Complete
        },
    })
}

fn waiting(c: &TelegramClient, seq: u64) -> bool {
    c.stars_history_seq == seq
        && c.self_extended_profile.stars_history.phase == SearchPhase::Loading
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64) {
    if waiting(c, seq) {
        progress(c, SearchPhase::Failed);
    }
}

pub(super) fn receive(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if !waiting(c, seq) {
        return;
    }
    let Ok(status) = types::payments::StarsStatus::from_bytes(body) else {
        return failed(c, seq);
    };
    let next = status.next_offset.filter(|cursor| !cursor.is_empty());
    if next.is_some() && next == c.self_extended_profile.stars_history.next_offset {
        return failed(c, seq);
    }
    sync::ingest_users_chats(c, &status.users, &status.chats);
    let Some(rows) = status
        .history
        .unwrap_or_default()
        .into_iter()
        .map(|row| transaction(c, row))
        .collect::<Option<Vec<_>>>()
    else {
        return failed(c, seq);
    };
    let history = &mut c.self_extended_profile.stars_history;
    merge(Arc::make_mut(&mut history.entries), rows);
    history.next_offset = next;
    progress(c, SearchPhase::Ready);
}

// Telegram can repeat a pending transfer on the next page with a new status.
// A refund and the original charge are separate entries even when their IDs match.
fn merge(entries: &mut Vec<StarTransaction>, page: Vec<StarTransaction>) {
    let mut positions = HashMap::new();
    for (index, item) in entries.iter().enumerate() {
        positions.insert((item.id.as_str(), item.refund), index);
    }
    let mut changes = Vec::with_capacity(page.len());
    for item in &page {
        let id = (item.id.as_str(), item.refund);
        let index = positions.len();
        changes.push(*positions.entry(id).or_insert(index));
    }
    for (index, item) in changes.into_iter().zip(page) {
        if let Some(previous) = entries.get_mut(index) {
            *previous = item;
        } else {
            entries.push(item);
        }
    }
}
