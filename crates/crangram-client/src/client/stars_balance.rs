//! Read the current user's balance only on demand. Never authorize a charge.
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{AuthStage, DirtySlices, StarAmount, StarsBalance};

fn publish(c: &mut TelegramClient, balance: StarsBalance) {
    c.self_extended_profile.stars_balance = balance;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn load(c: &mut TelegramClient) {
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || c.self_extended_profile.stars_balance == StarsBalance::Loading
    {
        return;
    }
    c.stars_balance_seq = c.stars_balance_seq.wrapping_add(1);
    let request = functions::payments::GetStarsStatus {
        ton: false,
        peer: enums::InputPeer::Self_(types::InputPeerSelf),
    };
    if c.link.is_ready()
        && tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &request,
            PendingRpc::StarsBalance(c.stars_balance_seq),
        )
        .is_ok()
    {
        publish(c, StarsBalance::Loading);
    } else {
        publish(c, StarsBalance::Unavailable);
    }
}

fn decode(amount: &enums::StarsAmount) -> Option<StarsBalance> {
    let enums::StarsAmount::StarsAmount(stars) = amount else {
        return None;
    };
    StarAmount::from_parts(stars.amount, stars.nanos).map(StarsBalance::Available)
}

fn waiting(c: &TelegramClient, seq: u64) -> bool {
    c.stars_balance_seq == seq && c.self_extended_profile.stars_balance == StarsBalance::Loading
}

pub(super) fn receive(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if waiting(c, seq) {
        let balance = types::payments::StarsStatus::from_bytes(body)
            .ok()
            .and_then(|status| decode(&status.balance))
            .unwrap_or(StarsBalance::Unavailable);
        publish(c, balance);
    }
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64) {
    if waiting(c, seq) {
        publish(c, StarsBalance::Unavailable);
    }
}

pub(super) fn changed(c: &mut TelegramClient, amount: &enums::StarsAmount) {
    // A push can arrive before an older status reply. Publishing it ends that request.
    if c.self_extended_profile.stars_balance != StarsBalance::Hidden
        && let Some(balance) = decode(amount)
    {
        publish(c, balance);
    }
}
