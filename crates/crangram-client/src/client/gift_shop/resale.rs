//! A collectible is sold by slug. An ordinary catalog design ID cannot buy it.
use std::{collections::HashSet, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{
        enums,
        functions::{help, payments},
        types,
    },
};

use super::{
    Request, TelegramClient, change, fail, next, profile_gifts, purchase, request, shop, transfer,
};
use crate::{
    ChatId, GiftDesign, GiftPrice, GiftStep, ResaleDraft, ResaleGift, ResalePage, ResaleReview,
    updates::gift_name,
};

pub(super) fn catalog(c: &mut TelegramClient, id: u64, body: &[u8]) {
    if transfer::target(c).is_none()
        || !shop(c).is_some_and(|s| s.session == id && s.step == GiftStep::Loading)
    {
        return;
    }
    let Ok(list) = types::payments::StarGifts::from_bytes(body) else {
        return fail(c, Request::Market(id), "INVALID");
    };
    let mut seen = HashSet::new();
    let designs = list
        .gifts
        .into_iter()
        .filter_map(|gift| {
            let title = gift_name(&gift)?;
            let enums::StarGift::StarGift(g) = gift else {
                return None;
            };
            let price = g.resell_min_stars.filter(|v| *v > 0)?;
            let count = g.availability_resale.filter(|n| *n > 0)?;
            if g.id == 0 || !seen.insert(g.id) {
                return None;
            }
            Some(GiftDesign {
                id: g.id,
                title,
                thumbnail: profile_gifts::thumbnail(&g.sticker),
                price: GiftPrice::Resale(price),
                upgrade: None,
                remaining: i32::try_from(count).ok(),
                premium: false,
                check_access: false,
            })
        })
        .collect();
    change(c, id, |s| {
        s.designs = Arc::new(designs);
        s.step = GiftStep::Choose;
    });
}

pub(super) fn load(c: &mut TelegramClient, id: u64, design: i64) {
    let Some(s) = shop(c).filter(|s| s.session == id) else {
        return;
    };
    if transfer::target(c).is_none()
        || !s
            .designs
            .iter()
            .any(|d| d.id == design && matches!(d.price, GiftPrice::Resale(_)))
    {
        return;
    }
    let page = match &s.step {
        GiftStep::Choose => Arc::new(ResalePage {
            design,
            items: Vec::new(),
            next: None,
        }),
        GiftStep::Market(previous) if previous.design == design && previous.next.is_some() => {
            Arc::clone(previous)
        }
        _ => return,
    };
    let query = payments::GetResaleStarGifts {
        gift_id: design,
        offset: page.next.clone().unwrap_or_default(),
        limit: profile_gifts::PAGE_LIMIT,
        sort_by_price: true,
        sort_by_num: false,
        for_craft: false,
        stars_only: true,
        ton_only: false,
        fragment_only: false,
        attributes_hash: None,
        attributes: None,
    };
    let missing = s.note_limit.is_none();
    let fresh = next(c);
    change(c, id, |s| {
        s.session = fresh;
        s.step = GiftStep::LoadingResale(page);
    });
    if missing {
        request(c, &help::GetAppConfig { hash: 0 }, Request::Config(fresh));
    }
    request(c, &query, Request::Listings(fresh));
}

fn listing(gift: &enums::StarGift, design: i64) -> Option<ResaleGift> {
    let enums::StarGift::Unique(g) = gift else {
        return None;
    };
    if g.gift_id != design
        || g.id == 0
        || g.slug.trim().is_empty()
        || g.burned
        || g.resale_ton_only
        || g.onchain_sale
        || g.my_sale
    {
        return None;
    }
    let mut prices = g.resell_amount.as_ref()?.iter().filter_map(|v| match v {
        enums::StarsAmount::StarsAmount(a) if a.nanos == 0 && a.amount > 0 => Some(a.amount),
        _ => None,
    });
    let stars = prices.next()?;
    if prices.next().is_some() {
        return None;
    }
    Some(ResaleGift {
        id: g.id,
        name: gift_name(gift)?,
        slug: g.slug.clone(),
        stars,
        premium: g.require_premium,
    })
}

pub(super) fn receive(c: &mut TelegramClient, id: u64, body: &[u8]) {
    let Some(order) = shop(c).filter(|s| s.session == id) else {
        return;
    };
    let GiftStep::LoadingResale(prev) = &order.step else {
        return;
    };
    let Ok(response) = types::payments::ResaleStarGifts::from_bytes(body) else {
        return fail(c, Request::Listings(id), "INVALID");
    };
    let mut page = Arc::clone(prev);
    let data = Arc::make_mut(&mut page);
    let mut ids: HashSet<_> = data.items.iter().map(|i| i.id).collect();
    let mut slugs: HashSet<_> = data.items.iter().map(|i| i.slug.clone()).collect();
    let premium = c.is_premium();
    data.items.extend(
        response
            .gifts
            .iter()
            .filter_map(|item| listing(item, data.design))
            .filter(|gift| !gift.premium || premium)
            .filter(|gift| ids.insert(gift.id) && slugs.insert(gift.slug.clone())),
    );
    data.next = response
        .next_offset
        .filter(|o| !o.is_empty() && Some(o) != data.next.as_ref());
    change(c, id, |s| s.step = GiftStep::Market(page));
}

pub(super) fn review(c: &mut TelegramClient, id: u64, draft: ResaleDraft) {
    let Some(order) = shop(c).filter(|s| s.session == id) else {
        return;
    };
    let GiftStep::Market(page) = &order.step else {
        return;
    };
    let Some(item) = page.items.iter().find(|i| i.id == draft.id) else {
        return;
    };
    if transfer::target(c).is_none()
        || (item.premium && !c.is_premium())
        || draft.message.encode_utf16().count() > order.note_limit.unwrap_or_default() as usize
    {
        return;
    }
    let quote = Arc::new(ResaleReview {
        item: item.clone(),
        draft,
    });
    let fresh = next(c);
    change(c, id, |s| {
        s.session = fresh;
        s.step = GiftStep::CheckingResale(quote);
    });
    purchase::fetch(c, fresh);
}

pub(super) fn invoice(
    c: &TelegramClient,
    q: &ResaleReview,
) -> Option<(ChatId, enums::InputInvoice)> {
    let (chat, to_id) = transfer::target(c)?;
    if q.item.premium && !c.is_premium() {
        return None;
    }
    let message = (!q.draft.message.is_empty()).then(|| types::TextWithEntities {
        text: q.draft.message.clone(),
        entities: Vec::new(),
    });
    Some((
        chat,
        enums::InputInvoice::StarGiftResale(types::InputInvoiceStarGiftResale {
            ton: false,
            to_id,
            slug: q.item.slug.clone(),
            show_name: q.draft.signed,
            message,
        }),
    ))
}
