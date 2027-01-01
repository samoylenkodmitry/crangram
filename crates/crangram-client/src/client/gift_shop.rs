//! Gift ordering follows the open full profile. A submitted payment outlives the sheet.
pub(super) mod auction;
mod purchase;
mod resale;
mod transfer;
mod wins;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{
        enums,
        functions::{help, payments},
        types,
    },
};

use super::{PendingRpc, TelegramClient, profile_gifts, tracked_rpc};
use crate::{
    AuthStage, ChatId, DirtySlices, GiftAccess, GiftAction, GiftDesign, GiftShop, GiftStep,
    StarPayment,
};

#[derive(Default)]
pub(super) struct State {
    serial: u64,
    transfer: Option<transfer::Submitted>,
    form: Option<(u64, i64)>,
    payments: HashMap<ChatId, (u64, StarPayment)>,
}

#[derive(Clone, Copy)]
pub(crate) enum Request {
    Transfer(transfer::Request),
    Auction(u64, i64),
    Wins(u64, i64),
    Catalog(u64),
    Market(u64),
    Listings(u64),
    Config(u64),
    Check(u64),
    Form(u64),
    Pay(ChatId, u64),
}

pub(super) fn user_access(settings: Option<&types::DisallowedGiftsSettings>) -> Option<GiftAccess> {
    let Some(s) = settings else {
        return Some(GiftAccess::All);
    };
    match (s.disallow_limited_stargifts, s.disallow_unlimited_stargifts) {
        (true, true) => None,
        (true, false) => Some(GiftAccess::Unlimited),
        (false, true) => Some(GiftAccess::Limited),
        (false, false) => Some(GiftAccess::All),
    }
}

fn shop(c: &TelegramClient) -> Option<&GiftShop> {
    c.chat_info.as_ref()?.extended.gift_shop.as_deref()
}

fn install(c: &mut TelegramClient, value: Option<GiftShop>) {
    if let Some(info) = c.chat_info.as_mut() {
        info.extended.gift_shop = value.map(Arc::new);
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

fn change(c: &mut TelegramClient, session: u64, apply: impl FnOnce(&mut GiftShop)) {
    if let Some(value) = c
        .chat_info
        .as_mut()
        .and_then(|info| info.extended.gift_shop.as_mut())
        .filter(|s| s.session == session)
    {
        apply(Arc::make_mut(value));
        c.mark_dirty_slices(DirtySlices::CHAT_INFO);
    }
}

fn next(c: &mut TelegramClient) -> u64 {
    c.gift_state.serial = c.gift_state.serial.wrapping_add(1);
    c.gift_state.form = None;
    c.gift_state.serial
}

fn request(c: &mut TelegramClient, method: &impl TlFunction, req: Request) {
    if !c.link.is_ready()
        || tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            method,
            PendingRpc::GiftShop(req),
        )
        .is_err()
    {
        fail(c, req, "OFFLINE");
    }
}

fn open(c: &mut TelegramClient, chat: ChatId, catalog: fn(u64) -> Request) {
    if c.input_peer_for(chat).is_none() || shop(c).is_some() {
        return;
    }
    let pending = c.gift_state.payments.get(&chat).copied();
    let (session, step) = pending.map_or_else(
        || (next(c), GiftStep::Loading),
        |(id, status)| (id, GiftStep::Payment(status)),
    );
    install(
        c,
        Some(GiftShop {
            test: c.session.env == crangram_mtproto::Environment::Test,
            session,
            step,
            designs: Arc::default(),
            note_limit: None,
        }),
    );
    if pending.is_none() {
        request(c, &help::GetAppConfig { hash: 0 }, Request::Config(session));
        request(c, &payments::GetStarGifts { hash: 0 }, catalog(session));
    }
}

pub(super) fn act(c: &mut TelegramClient, action: GiftAction) {
    if !matches!(c.auth_stage, AuthStage::Authorized) || !c.app_lock.admits_content() {
        return;
    }
    match action {
        GiftAction::OpenTransfers(chat) => transfer::open(c, chat),
        GiftAction::MoreTransfers(id) => transfer::more(c, id),
        GiftAction::ReviewTransfer(id, gift) => transfer::review(c, id, gift),
        GiftAction::ConfirmTransfer(id) => transfer::confirm(c, id),
        GiftAction::Open(chat) => {
            if c.chat_info
                .as_ref()
                .is_some_and(|i| i.chat == chat && i.extended.gift_access.is_some() && !i.blocked)
            {
                open(c, chat, Request::Catalog);
            }
        }
        GiftAction::Market(chat) => {
            if transfer::target(c).is_some_and(|(peer, _)| peer == chat) {
                open(c, chat, Request::Market);
            }
        }
        GiftAction::Listings(id, design) => resale::load(c, id, design),
        GiftAction::ReviewResale(id, draft) => resale::review(c, id, draft),
        GiftAction::Auction(id, gift) => auction::open(c, id, gift),
        GiftAction::ReviewBid(id, bid) => auction::review(c, id, bid),
        GiftAction::Wins(id) => wins::open(c, id),
        GiftAction::Review(id, draft) => purchase::review(c, id, draft),
        GiftAction::Confirm(id) => purchase::confirm(c, id),
        GiftAction::Close(id) => {
            if shop(c).is_some_and(|s| s.session == id) {
                transfer::close(c, id);
                if let Some(info) = &c.chat_info {
                    let chat = info.chat;
                    if c.gift_state
                        .payments
                        .get(&chat)
                        .is_some_and(|(seq, status)| *seq == id && *status != StarPayment::Sending)
                    {
                        c.gift_state.payments.remove(&chat);
                    }
                }
                c.gift_state.form = None;
                install(c, None);
            }
        }
        GiftAction::Back(id) => {
            if !shop(c).is_some_and(|s| {
                s.session == id
                    && matches!(
                        s.step,
                        GiftStep::Checking(_)
                            | GiftStep::Market(_)
                            | GiftStep::CheckingResale(_)
                            | GiftStep::ConfirmResale(_)
                            | GiftStep::Confirm(_)
                            | GiftStep::Error(_)
                            | GiftStep::Auction(_)
                            | GiftStep::ConfirmBid(_)
                            | GiftStep::CheckingBid(_)
                            | GiftStep::LoadingAuction(_)
                    )
            }) {
                return;
            }
            let fresh = next(c);
            change(c, id, |s| {
                s.session = fresh;
                s.step = GiftStep::Choose;
            });
            if shop(c).is_some_and(|s| s.note_limit.is_none()) {
                request(c, &help::GetAppConfig { hash: 0 }, Request::Config(fresh));
            }
        }
    }
}

fn design(gift: enums::StarGift, access: GiftAccess) -> Option<GiftDesign> {
    let enums::StarGift::StarGift(g) = gift else {
        return None;
    };
    if g.sold_out
        || (!g.auction && g.stars <= 0)
        || g.id == 0
        || (!g.auction && g.limited && g.availability_remains.is_none_or(|n| n <= 0))
        || (g.limited_per_user && g.per_user_remains.is_none_or(|n| n <= 0))
        || matches!(
            (access, g.limited || g.auction),
            (GiftAccess::Unlimited, true) | (GiftAccess::Limited, false)
        )
    {
        return None;
    }
    let emoji = || match &g.sticker {
        enums::Document::Document(d) => d.attributes.iter().find_map(|attr| match attr {
            enums::DocumentAttribute::Sticker(s) if !s.alt.trim().is_empty() => Some(s.alt.clone()),
            _ => None,
        }),
        enums::Document::Empty(_) => None,
    };
    Some(GiftDesign {
        id: g.id,
        title: g
            .title
            .filter(|t| !t.trim().is_empty())
            .or_else(emoji)
            .unwrap_or_else(|| "Star gift".into()),
        thumbnail: profile_gifts::thumbnail(&g.sticker),
        price: if g.auction {
            crate::GiftPrice::Auction
        } else {
            crate::GiftPrice::Fixed(g.stars)
        },
        upgrade: g
            .upgrade_stars
            .filter(|v| *v > 0 && g.stars.checked_add(*v).is_some()),
        remaining: g.availability_remains,
        check_access: g.locked_until_date.is_some(),
        premium: g.require_premium,
    })
}

fn catalog(c: &mut TelegramClient, id: u64, body: &[u8]) {
    let Some(access) = c
        .chat_info
        .as_ref()
        .and_then(|info| info.extended.gift_access)
    else {
        return;
    };
    if !shop(c).is_some_and(|s| s.session == id && s.step == GiftStep::Loading) {
        return;
    }
    let Ok(types::payments::StarGifts { gifts, .. }) = types::payments::StarGifts::from_bytes(body)
    else {
        return fail(c, Request::Catalog(id), "INVALID");
    };
    let mut seen = HashSet::new();
    let entries = gifts
        .into_iter()
        .filter_map(|g| design(g, access))
        .filter(|d| seen.insert(d.id))
        .collect();
    change(c, id, |s| {
        s.designs = Arc::new(entries);
        s.step = GiftStep::Choose;
    });
}

pub(super) fn receive(c: &mut TelegramClient, req: Request, body: &[u8], now_ms: u64) {
    match req {
        Request::Transfer(req) => transfer::receive(c, req, body, now_ms),
        Request::Catalog(id) => catalog(c, id, body),
        Request::Market(id) => resale::catalog(c, id, body),
        Request::Listings(id) => resale::receive(c, id, body),
        Request::Auction(id, gift) => auction::receive(c, id, gift, body),
        Request::Wins(id, gift) => wins::receive(c, id, gift, body),
        Request::Config(id) => {
            if let Ok(types::help::AppConfig {
                config: enums::JsonValue::JsonObject(object),
                ..
            }) = types::help::AppConfig::from_bytes(body)
            {
                let limit =
                    crate::account_limits::quota(&object.value, "stargifts_message_length_max");
                change(c, id, |s| s.note_limit = limit);
            }
        }
        Request::Check(id) => purchase::eligibility(c, id, body),
        Request::Form(id) => purchase::form(c, id, body),
        Request::Pay(chat, id) => purchase::result(c, chat, id, body, now_ms),
    }
}

pub(super) fn fail(c: &mut TelegramClient, req: Request, error: &str) {
    match req {
        Request::Transfer(req) => transfer::failed(c, req, error),
        Request::Wins(id, gift) => wins::failed(c, id, gift),
        Request::Config(_) => {}
        Request::Pay(chat, id) => purchase::failed(c, chat, id, error),
        Request::Auction(id, _)
        | Request::Catalog(id)
        | Request::Market(id)
        | Request::Listings(id)
        | Request::Check(id)
        | Request::Form(id) => {
            let text = match error {
                "OFFLINE" => "Reconnect to Telegram to load gifts.",
                "STALE" => "Auction terms expired. Open the auction again.",
                "STARGIFT_USAGE_LIMITED" | "STARGIFT_SOLD_OUT" => "This gift sold out.",
                "PREMIUM_ACCOUNT_REQUIRED" => "This gift requires Telegram Premium.",
                "STARGIFT_NOT_FOUND" | "STARGIFT_INVALID" => "This gift is unavailable.",
                "GIFT_STARS_NOT_ALLOWED" | "STARGIFT_SEND_DISALLOWED" => {
                    "This recipient cannot accept this gift."
                }
                _ => "Telegram could not verify the gift. Review a new offer.",
            };
            change(c, id, |s| s.step = GiftStep::Error(text.into()));
        }
    }
}

pub(super) fn disconnect(c: &mut TelegramClient) {
    transfer::disconnect(c);
    for (_, status) in c.gift_state.payments.values_mut() {
        if *status == StarPayment::Sending {
            *status = StarPayment::Unconfirmed;
        }
    }
    c.gift_state.form = None;
    if let Some(order) = shop(c) {
        let id = order.session;
        match order.step {
            GiftStep::Wins(gift, crate::AuctionWins::Loading) => wins::failed(c, id, gift),
            GiftStep::Payment(StarPayment::Sending) => change(c, id, |s| {
                s.step = GiftStep::Payment(StarPayment::Unconfirmed);
            }),
            GiftStep::Loading
            | GiftStep::LoadingResale(_)
            | GiftStep::CheckingResale(_)
            | GiftStep::ConfirmResale(_)
            | GiftStep::Checking(_)
            | GiftStep::Confirm(_)
            | GiftStep::LoadingAuction(_)
            | GiftStep::Auction(_)
            | GiftStep::CheckingBid(_)
            | GiftStep::ConfirmBid(_)
            | GiftStep::CheckingTransfer(_)
            | GiftStep::ConfirmTransfer(_) => {
                fail(c, Request::Form(id), "OFFLINE");
            }
            _ => {}
        }
    }
}
