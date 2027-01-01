//! Owner-only revenue reads. Closing the statistics pane invalidates pending requests.
use crangram_tl::{
    TlDeserialize,
    api::{functions::payments, types},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{
    ChannelBalances, ChannelRevenue as Revenue, ChatId, ChatStatsPayload, DirtySlices,
    RevenueAmount, RevenueUnit, StarAmount,
};

pub(super) fn initial(c: &TelegramClient, chat: ChatId) -> Revenue {
    if let ChatId::Channel(id) = chat
        && c.chats.get(&id).is_some_and(|r| {
            r.is_creator && r.is_broadcast && !r.is_megagroup && !r.history_forbidden
        })
    {
        Revenue::Unloaded
    } else {
        Revenue::Hidden
    }
}

fn current(c: &TelegramClient, chat: ChatId) -> Option<Revenue> {
    let state = &c.chat_stats.state;
    if state.open
        && state.chat == Some(chat)
        && let Some(ChatStatsPayload::Broadcast(summary)) = &state.payload
    {
        return Some(*summary.revenue);
    }
    None
}

fn publish(c: &mut TelegramClient, value: Revenue) {
    if let Some(ChatStatsPayload::Broadcast(summary)) = &mut c.chat_stats.state.payload {
        summary.revenue = value.into();
        c.mark_dirty_slices(DirtySlices::CHAT_STATS);
    }
}

pub(super) fn check_owner(c: &mut TelegramClient, chat: ChatId) {
    if let Some(value) = current(c, chat) {
        let initial = initial(c, chat);
        if (value == Revenue::Hidden) != (initial == Revenue::Hidden) {
            c.chat_stats.revenue_seq = c.chat_stats.revenue_seq.wrapping_add(1);
            publish(c, initial);
        }
    }
}

pub(super) fn resume(c: &mut TelegramClient) {
    if let Some(chat) = c.chat_stats.state.chat
        && let Some(Revenue::Ready(balances)) = current(c, chat)
    {
        load(c, chat, balances.current.unit());
    }
}

pub(super) fn load(c: &mut TelegramClient, chat: ChatId, unit: RevenueUnit) {
    if !matches!(
        current(c, chat),
        Some(Revenue::Unloaded | Revenue::Failed(_) | Revenue::Ready(_))
    ) || initial(c, chat) == Revenue::Hidden
    {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return publish(c, Revenue::Failed(unit));
    };
    let req = payments::GetStarsRevenueStats {
        dark: c.dark_theme_override.unwrap_or(false),
        ton: unit == RevenueUnit::Ton,
        peer,
    };
    c.chat_stats.revenue_seq = c.chat_stats.revenue_seq.wrapping_add(1);
    let pending = PendingRpc::ChannelRevenue {
        chat,
        seq: c.chat_stats.revenue_seq,
    };
    let status = if tracked_rpc(&mut c.link, &mut c.pending_rpcs, &req, pending).is_ok() {
        Revenue::Loading(unit)
    } else {
        Revenue::Failed(unit)
    };
    publish(c, status);
}

fn balances(status: &types::StarsRevenueStatus, unit: RevenueUnit) -> Option<ChannelBalances> {
    let amount = |value: &crangram_tl::api::enums::StarsAmount| match (unit, value) {
        (RevenueUnit::Ton, crangram_tl::api::enums::StarsAmount::StarsTonAmount(ton)) => {
            Some(RevenueAmount::Ton(ton.amount))
        }
        (RevenueUnit::Stars, stars) => StarAmount::from_wire(stars).map(RevenueAmount::Stars),
        _ => None,
    };
    Some(ChannelBalances {
        overall: amount(&status.overall_revenue)?,
        current: amount(&status.current_balance)?,
        available: amount(&status.available_balance)?,
        withdrawal_enabled: status.withdrawal_enabled,
        next_withdrawal_at: status.next_withdrawal_at,
    })
}

pub(super) fn finish(c: &mut TelegramClient, chat: ChatId, seq: u64, body: Option<&[u8]>) {
    let Some(Revenue::Loading(unit)) = current(c, chat) else {
        return;
    };
    if seq != c.chat_stats.revenue_seq {
        return;
    }
    if initial(c, chat) == Revenue::Hidden {
        return publish(c, Revenue::Hidden);
    }
    let details = body
        .and_then(|bytes| types::payments::StarsRevenueStats::from_bytes(bytes).ok())
        .and_then(|stats| balances(&stats.status, unit));
    publish(c, details.map_or(Revenue::Failed(unit), Revenue::Ready));
}

pub(super) fn changed(c: &mut TelegramClient, update: &types::UpdateStarsRevenueStatus) {
    let chat = crate::updates::peer_to_chat_id(&update.peer);
    let unit = match current(c, chat) {
        Some(Revenue::Ready(values)) => values.overall.unit(),
        Some(Revenue::Loading(unit)) => unit,
        _ => return,
    };
    if initial(c, chat) != Revenue::Hidden
        && let Some(data) = balances(&update.status, unit)
    {
        publish(c, Revenue::Ready(data));
    }
}
