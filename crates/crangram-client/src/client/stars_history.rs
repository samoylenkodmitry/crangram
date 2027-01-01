//! Account activity. Transaction pages cannot change the live Stars balance.

use std::{collections::HashMap, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, sync, tracked_rpc};
use crate::{
    AuthStage, DirtySlices, SearchPhase, StarAmount, StarSubscription, StarTransaction,
    StarTransferStatus, StarsList, StarsPage, SubscriptionStatus, updates::peer_to_chat_id,
};

const PAGE_LIMIT: i32 = 30;

fn progress(c: &mut TelegramClient, phase: SearchPhase) {
    c.self_extended_profile.stars_history.phase = phase;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn offset<T>(list: &mut StarsList<T>, page: StarsPage) -> Option<String> {
    if list.phase == SearchPhase::Loading {
        return None;
    }
    match page {
        StarsPage::Latest => {
            // Keep the visible page until a valid replacement arrives.
            list.next_offset = None;
            Some(String::new())
        }
        StarsPage::Older => list.next_offset.clone(),
    }
}

pub(super) fn submit(
    c: &mut TelegramClient,
    request: &impl crangram_tl::TlFunction,
    response: PendingRpc,
) -> SearchPhase {
    if !c.link.is_ready() {
        return SearchPhase::Offline;
    }
    if tracked_rpc(&mut c.link, &mut c.pending_rpcs, request, response).is_ok() {
        SearchPhase::Loading
    } else {
        SearchPhase::Failed
    }
}

pub(super) fn load(c: &mut TelegramClient, page: StarsPage) {
    if !matches!(c.auth_stage, AuthStage::Authorized) {
        return;
    }
    let Some(offset) = offset(&mut c.self_extended_profile.stars_history, page) else {
        return;
    };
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
    let phase = submit(c, &request, response);
    progress(c, phase);
}

pub(super) fn subscriptions(c: &mut TelegramClient, page: StarsPage) {
    if !matches!(c.auth_stage, AuthStage::Authorized) {
        return;
    }
    if super::subscription_change::sending(c) {
        return;
    }
    let Some(offset) = offset(&mut c.self_extended_profile.stars_subscriptions, page) else {
        return;
    };
    c.self_extended_profile.subscription_review = None;
    let request = functions::payments::GetStarsSubscriptions {
        missing_balance: false,
        peer: enums::InputPeer::Self_(types::InputPeerSelf),
        offset,
    };
    c.stars_subscriptions_seq = c.stars_subscriptions_seq.wrapping_add(1);
    let response = PendingRpc::StarsSubscriptions(c.stars_subscriptions_seq);
    c.self_extended_profile.stars_subscriptions.phase = submit(c, &request, response);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

fn pending_subscriptions(c: &TelegramClient, seq: u64) -> bool {
    c.stars_subscriptions_seq == seq
        && c.self_extended_profile.stars_subscriptions.phase == SearchPhase::Loading
}

pub(super) fn subscriptions_failed(c: &mut TelegramClient, seq: u64) {
    if pending_subscriptions(c, seq) {
        c.self_extended_profile.stars_subscriptions.phase = SearchPhase::Failed;
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

fn subscription(c: &TelegramClient, row: types::StarsSubscription) -> Option<StarSubscription> {
    if row.id.is_empty()
        || row.pricing.amount <= 0
        || row.pricing.period <= 0
        || row.until_date <= 0
    {
        return None;
    }
    let status = if row.missing_balance {
        SubscriptionStatus::InsufficientBalance
    } else if row.bot_canceled {
        SubscriptionStatus::CanceledByBot
    } else if row.canceled {
        SubscriptionStatus::Canceled
    } else if row.can_refulfill {
        SubscriptionStatus::CanRejoin
    } else {
        SubscriptionStatus::Renewing
    };
    Some(StarSubscription {
        revision: c.stars_subscriptions_seq,
        can_rejoin: row.can_refulfill
            && !row.missing_balance
            && !row.bot_canceled
            && matches!(row.peer, enums::Peer::Channel(_)),
        id: row.id,
        status,
        until_date: row.until_date,
        title: row.title.filter(|s| !s.trim().is_empty()),
        source: sync::display_name_for_peer(c, peer_to_chat_id(&row.peer)),
        amount: StarAmount::from_parts(row.pricing.amount, 0)?,
        period: std::time::Duration::from_secs(u64::try_from(row.pricing.period).ok()?),
    })
}

pub(super) fn receive_subscriptions(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if !pending_subscriptions(c, seq) {
        return;
    }
    let Ok(status) = types::payments::StarsStatus::from_bytes(body) else {
        return subscriptions_failed(c, seq);
    };
    let next = status
        .subscriptions_next_offset
        .filter(|cursor| !cursor.is_empty());
    if next.is_some() && next == c.self_extended_profile.stars_subscriptions.next_offset {
        return subscriptions_failed(c, seq);
    }
    sync::ingest_users_chats(c, &status.users, &status.chats);
    let Some(rows) = status
        .subscriptions
        .unwrap_or_default()
        .into_iter()
        .map(|row| subscription(c, row))
        .collect::<Option<Vec<_>>>()
    else {
        return subscriptions_failed(c, seq);
    };
    let list = &mut c.self_extended_profile.stars_subscriptions;
    apply_page(list, rows, next, |row| (&row.id, ()));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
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
    apply_page(history, rows, next, |row| (&row.id, row.refund));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

// Telegram can repeat a pending transfer on the next page with a new status.
// A refund and the original charge are separate entries even when their IDs match.
fn apply_page<T: Clone, K: Eq + std::hash::Hash>(
    list: &mut StarsList<T>,
    page: Vec<T>,
    next: Option<String>,
    key: impl Fn(&T) -> (&str, K),
) {
    if list.next_offset.is_none() {
        list.entries = Arc::default();
    }
    list.next_offset = next;
    list.phase = SearchPhase::Ready;
    let entries = Arc::make_mut(&mut list.entries);
    let mut positions = HashMap::new();
    for (index, item) in entries.iter().enumerate() {
        positions.insert(key(item), index);
    }
    let mut changes = Vec::with_capacity(page.len());
    for item in &page {
        let id = key(item);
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
