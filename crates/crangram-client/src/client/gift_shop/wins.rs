//! Winners may gift different editions to different recipients in one auction.
use std::sync::Arc;

use crangram_tl::{
    TlDeserialize,
    api::{functions::payments, types},
};

use super::{Request, TelegramClient, change, next, request, shop};
use crate::{AuctionWin, AuctionWins, GiftStep, client::sync, updates::peer_to_chat_id};

pub(super) fn open(c: &mut TelegramClient, id: u64) {
    let Some(order) = shop(c).filter(|s| s.session == id) else {
        return;
    };
    let gift_id = match &order.step {
        GiftStep::Auction(a) if a.acquired > 0 => a.gift_id,
        GiftStep::Wins(gift, AuctionWins::Failed) => *gift,
        _ => return,
    };
    let fresh = next(c);
    change(c, id, |s| {
        s.session = fresh;
        s.step = GiftStep::Wins(gift_id, AuctionWins::Loading);
    });
    request(
        c,
        &payments::GetStarGiftAuctionAcquiredGifts { gift_id },
        Request::Wins(fresh, gift_id),
    );
}

pub(super) fn failed(c: &mut TelegramClient, id: u64, gift: i64) {
    change(c, id, |s| {
        if s.step == GiftStep::Wins(gift, AuctionWins::Loading) {
            s.step = GiftStep::Wins(gift, AuctionWins::Failed);
        }
    });
}

pub(super) fn receive(c: &mut TelegramClient, id: u64, gift: i64, bytes: &[u8]) {
    if !shop(c)
        .is_some_and(|s| s.session == id && s.step == GiftStep::Wins(gift, AuctionWins::Loading))
    {
        return;
    }
    let Ok(result) = types::payments::StarGiftAuctionAcquiredGifts::from_bytes(bytes) else {
        return failed(c, id, gift);
    };
    sync::ingest_users_chats(c, &result.users, &result.chats);
    let rows = result
        .gifts
        .into_iter()
        .map(|win| {
            let peer = peer_to_chat_id(&win.peer);
            let recipient = if c
                .session
                .user_id
                .is_some_and(|id| peer == crate::ChatId::User(id))
            {
                "You".to_owned()
            } else {
                sync::display_name_for_peer(c, peer)
            };
            AuctionWin {
                recipient,
                amount: win.bid_amount,
                round: win.round,
                position: win.pos,
                number: win.gift_num,
                date: win.date,
                message: win.message.map(|m| m.text).filter(|t| !t.is_empty()),
                hidden: win.name_hidden,
            }
        })
        .collect();
    change(c, id, |s| {
        s.step = GiftStep::Wins(gift, AuctionWins::Ready(Arc::new(rows)));
    });
}
