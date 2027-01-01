//! The public round and the account's standing bid have independent updates.
use std::sync::Arc;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::payments, types},
};

use super::{Request, TelegramClient, change, fail, next, purchase, request, shop};
use crate::{AuctionBid, AuctionRound, BidReview, GiftAuction, GiftPrice, GiftStep, StandingBid};

fn now() -> i64 {
    cranpose_services::unix_time_secs() as i64
}

pub(super) fn open(c: &mut TelegramClient, id: u64, gift_id: i64) {
    let Some(order) = shop(c).filter(|s| s.session == id) else {
        return;
    };
    if !matches!(&order.step, GiftStep::Choose)
        && !matches!(&order.step, GiftStep::Auction(a) if a.gift_id == gift_id)
        && !matches!(&order.step, GiftStep::Wins(gift,_) if *gift == gift_id)
        || !order
            .designs
            .iter()
            .any(|d| d.id == gift_id && d.price == GiftPrice::Auction)
    {
        return;
    }
    let needs_config = order.note_limit.is_none();
    let fresh = next(c);
    change(c, id, |s| {
        s.session = fresh;
        s.step = GiftStep::LoadingAuction(gift_id);
    });
    if needs_config {
        request(
            c,
            &crangram_tl::api::functions::help::GetAppConfig { hash: 0 },
            Request::Config(fresh),
        );
    }
    request(
        c,
        &payments::GetStarGiftAuctionState {
            auction: types::InputStarGiftAuction { gift_id }.into(),
            version: 0,
        },
        Request::Auction(fresh, gift_id),
    );
}

fn round(state: &enums::StarGiftAuctionState) -> Option<(Option<i32>, AuctionRound)> {
    use enums::StarGiftAuctionState as State;
    match state {
        State::Finished(end) if end.average_price >= 0 => {
            Some((None, AuctionRound::Finished(end.average_price)))
        }
        State::StarGiftAuctionState(r) if r.end_date > r.start_date && r.version >= 0 => {
            if now() < i64::from(r.start_date) {
                return Some((Some(r.version), AuctionRound::Upcoming(r.start_date)));
            }
            let until = r.next_round_at.min(r.end_date);
            (r.gifts_left > 0
                && r.min_bid_amount > 0
                && (1..=r.total_rounds).contains(&r.current_round)
                && now() < i64::from(until))
            .then_some((
                Some(r.version),
                AuctionRound::Open {
                    number: r.current_round,
                    total: r.total_rounds,
                    left: r.gifts_left,
                    until,
                    minimum: r.min_bid_amount,
                },
            ))
        }
        _ => None,
    }
}

fn user(a: &mut GiftAuction, u: &types::StarGiftAuctionUserState) -> Option<()> {
    a.acquired = u.acquired_count;
    a.returned = u.returned;
    a.standing = match (&u.bid_peer, u.bid_amount, u.min_bid_amount) {
        _ if u.returned || matches!(a.round, AuctionRound::Finished(_)) => None,
        (None, None, None) => None,
        (Some(peer), Some(amount), Some(minimum)) if amount > 0 && minimum > 0 => {
            Some(StandingBid {
                amount,
                minimum,
                recipient: crate::updates::peer_to_chat_id(peer),
            })
        }
        _ => return None,
    };
    Some(())
}

fn decode(gift_id: i64, body: &[u8]) -> Option<GiftAuction> {
    let reply = types::payments::StarGiftAuctionState::from_bytes(body).ok()?;
    if !matches!(&reply.gift,enums::StarGift::StarGift(g) if g.auction && g.id==gift_id) {
        return None;
    }
    snapshot(gift_id, &reply)
}

pub(in crate::client) fn linked(slug: String, body: &[u8]) -> Option<crate::DeepLinkPreview> {
    let reply = types::payments::StarGiftAuctionState::from_bytes(body).ok()?;
    let enums::StarGift::StarGift(gift) = &reply.gift else {
        return None;
    };
    if !gift.auction || gift.auction_slug.as_deref() != Some(slug.as_str()) {
        return None;
    }
    let auction = snapshot(gift.id, &reply)?;
    Some(crate::DeepLinkPreview::Auction {
        slug,
        title: gift.title.clone().filter(|title| !title.trim().is_empty()),
        auction: Arc::new(auction),
    })
}

fn snapshot(gift_id: i64, reply: &types::payments::StarGiftAuctionState) -> Option<GiftAuction> {
    let (version, round) = round(&reply.state)?;
    if reply.timeout <= 0 && !matches!(round, AuctionRound::Finished(_)) {
        return None;
    }
    let mut data = GiftAuction {
        gift_id,
        version,
        round,
        standing: None,
        returned: false,
        acquired: 0,
        expires: now().checked_add(i64::from(reply.timeout))?,
    };
    user(&mut data, &reply.user_state)?;
    Some(data)
}

pub(super) fn receive(c: &mut TelegramClient, id: u64, gift: i64, bytes: &[u8]) {
    if !shop(c).is_some_and(|s| s.session == id && s.step == GiftStep::LoadingAuction(gift)) {
        return;
    }
    if let Some(data) = decode(gift, bytes) {
        change(c, id, |s| s.step = GiftStep::Auction(Arc::new(data)));
    } else {
        fail(c, Request::Auction(id, gift), "INVALID");
    }
}

pub(super) fn review(c: &mut TelegramClient, id: u64, bid: AuctionBid) {
    let Some(order) = shop(c).filter(|s| s.session == id) else {
        return;
    };
    let GiftStep::Auction(a) = &order.step else {
        return;
    };
    let Some(chat) = c.chat_info.as_ref().map(|i| i.chat) else {
        return;
    };
    if a.minimum(chat).is_none_or(|min| bid.amount < min)
        || bid.message.encode_utf16().count() > order.note_limit.unwrap_or_default() as usize
        || (a.standing.is_some() && (!bid.message.is_empty() || bid.hide_name))
    {
        return;
    }
    if a.deadline().is_none_or(|end| now() >= end) {
        return fail(c, Request::Auction(id, a.gift_id), "STALE");
    }
    let charge = bid.amount - a.standing.map_or(0, |b| b.amount);
    let quote = Arc::new(BidReview {
        auction: Arc::clone(a),
        bid,
        charge,
    });
    let fresh = next(c);
    change(c, id, |s| {
        s.session = fresh;
        s.step = GiftStep::CheckingBid(quote);
    });
    purchase::fetch(c, fresh);
}

pub(super) fn invoice(c: &TelegramClient, quote: &BidReview) -> Option<enums::InputInvoice> {
    let a = &quote.auction;
    let bid = &quote.bid;
    let chat = c.chat_info.as_ref()?.chat;
    if now() >= a.deadline()? || bid.amount < a.minimum(chat)? {
        return None;
    }
    // The server keeps the original peer and message when the bidder raises.
    let update_bid = a.standing.is_some();
    let peer = if update_bid {
        None
    } else {
        Some(c.input_peer_for(chat)?)
    };
    Some(
        types::InputInvoiceStarGiftAuctionBid {
            update_bid,
            peer,
            gift_id: a.gift_id,
            bid_amount: bid.amount,
            hide_name: bid.hide_name,
            message: (!bid.message.is_empty()).then(|| types::TextWithEntities {
                text: bid.message.clone(),
                entities: Vec::new(),
            }),
        }
        .into(),
    )
}

fn current(c: &TelegramClient, gift_id: i64) -> Option<(u64, &GiftAuction)> {
    let s = shop(c)?;
    let a = match &s.step {
        GiftStep::Auction(a) => a,
        GiftStep::CheckingBid(q) | GiftStep::ConfirmBid(q) => &q.auction,
        _ => return None,
    };
    (a.gift_id == gift_id).then_some((s.session, a))
}

fn replace(c: &mut TelegramClient, id: u64, a: GiftAuction) {
    let fresh = next(c);
    change(c, id, |s| {
        s.session = fresh;
        s.step = GiftStep::Auction(Arc::new(a));
    });
}

fn update(c: &mut TelegramClient, gift_id: i64, apply: impl Fn(&mut GiftAuction) -> Option<()>) {
    if let Some(crate::DeepLinkPreview::Auction { auction, .. }) = &mut c.deep_link_preview.preview
        && auction.gift_id == gift_id
    {
        let mut updated = auction.as_ref().clone();
        if apply(&mut updated).is_none() {
            // Discard an incomplete change. The link can request fresh terms.
            Arc::make_mut(auction).expires = now();
        } else if updated != **auction {
            *Arc::make_mut(auction) = updated;
        }
        c.mark_dirty_slices(crate::DirtySlices::DEEP_LINK);
    }
    let Some((id, old)) = current(c, gift_id) else {
        return;
    };
    let mut updated = old.clone();
    if apply(&mut updated).is_none() {
        return fail(c, Request::Auction(id, gift_id), "STALE");
    }
    if updated == *old {
        return;
    }
    if updated.version != old.version && updated.round == old.round {
        // A revision alone leaves the reviewed price and recipient intact.
        change(c, id, |s| {
            let data = match &mut s.step {
                GiftStep::Auction(a) => a,
                GiftStep::CheckingBid(q) | GiftStep::ConfirmBid(q) => &mut Arc::make_mut(q).auction,
                _ => return,
            };
            Arc::make_mut(data).version = updated.version;
        });
    } else {
        replace(c, id, updated);
    }
}

pub(in crate::client) fn changed(c: &mut TelegramClient, u: &types::UpdateStarGiftAuctionState) {
    update(c, u.gift_id, |data| {
        if matches!(data.round, AuctionRound::Finished(_))
            || matches!(&u.state, enums::StarGiftAuctionState::StarGiftAuctionState(r) if Some(r.version) <= data.version)
        {
            return Some(());
        }
        (data.version, data.round) = round(&u.state)?;
        if matches!(data.round, AuctionRound::Finished(_)) {
            data.standing = None;
        }
        Some(())
    });
}

pub(in crate::client) fn user_changed(
    c: &mut TelegramClient,
    u: &types::UpdateStarGiftAuctionUserState,
) {
    update(c, u.gift_id, |data| user(data, &u.user_state));
}
