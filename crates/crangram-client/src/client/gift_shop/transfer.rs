//! Recheck a personal collectible before exposing one transfer confirmation.
use std::sync::Arc;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::payments, types},
};

use super::{Request as ShopRequest, change, install, next, request, shop};
use crate::{
    ChatId, GiftShop, GiftStep, StarPayment, TransferGift,
    client::{TelegramClient, checkout, profile_gifts, sync},
    updates::{gift_name, peer_to_chat_id},
};

#[derive(Clone, Copy)]
pub(crate) enum Request {
    Inventory(u64),
    Verify(u64),
    Form(u64),
    Free(u64),
    Paid(u64),
}

pub(super) struct Submitted {
    chat: ChatId,
    session: u64,
    result: StarPayment,
}

pub(super) fn target(c: &TelegramClient) -> Option<(ChatId, enums::InputPeer)> {
    let info = c
        .chat_info
        .as_ref()
        .filter(|i| !i.blocked && i.extended.accepts_collectibles)?;
    let owner = c.session.user_id?;
    match info.chat {
        ChatId::User(id) if id != owner => {}
        ChatId::Channel(_) if info.is_channel => {}
        _ => return None,
    }
    Some((info.chat, c.input_peer_for(info.chat)?))
}

fn eligible(owner: i64, row: types::SavedStarGift) -> Option<TransferGift> {
    let enums::StarGift::Unique(gift) = &row.gift else {
        return None;
    };
    if row.refunded
        || gift.burned
        || gift.host_id.is_some()
        || gift.owner_address.is_some()
        || gift.my_sale
        || gift.onchain_sale
        || gift.fixed_sale
        || gift.resell_amount.is_some()
        || gift
            .owner_id
            .as_ref()
            .is_some_and(|p| peer_to_chat_id(p) != ChatId::User(owner))
        || row
            .can_transfer_at
            .is_some_and(|time| i64::from(time) > cranpose_services::unix_time_secs() as i64)
    {
        return None;
    }
    let fee = match row.transfer_stars {
        None => None,
        Some(n) => Some(std::num::NonZeroU64::new(u64::try_from(n).ok()?)?),
    };
    Some(TransferGift {
        id: gift.id,
        name: gift_name(&row.gift)?,
        message_id: row.msg_id.filter(|id| *id > 0)?,
        fee,
    })
}

pub(super) fn open(c: &mut TelegramClient, chat: ChatId) {
    if shop(c).is_some() || !target(c).is_some_and(|(t, _)| t == chat) {
        return;
    }
    let (session, step) = match &c.gift_state.transfer {
        Some(s) if s.chat == chat => (s.session, GiftStep::TransferResult(s.result)),
        Some(s) if s.result == StarPayment::Sending => (
            next(c),
            GiftStep::Error("Wait for your current transfer to finish.".into()),
        ),
        _ => (next(c), GiftStep::Loading),
    };
    let load = step == GiftStep::Loading;
    install(
        c,
        Some(GiftShop {
            session,
            step,
            test: c.session.env == crangram_mtproto::Environment::Test,
            note_limit: None,
            designs: Arc::default(),
        }),
    );
    if load {
        inventory(c, session, String::new());
    }
}

fn inventory(c: &mut TelegramClient, id: u64, offset: String) {
    let req = payments::GetSavedStarGifts {
        peer: enums::InputPeer::Self_(types::InputPeerSelf),
        exclude_unsaved: false,
        exclude_saved: false,
        exclude_unlimited: true,
        exclude_unique: false,
        sort_by_value: false,
        exclude_upgradable: true,
        exclude_unupgradable: true,
        peer_color_available: false,
        exclude_hosted: true,
        collection_id: None,
        offset,
        limit: profile_gifts::PAGE_LIMIT,
    };
    request(c, &req, ShopRequest::Transfer(Request::Inventory(id)));
}

pub(super) fn more(c: &mut TelegramClient, id: u64) {
    let Some(GiftStep::Collectibles(_, Some(cursor))) =
        shop(c).filter(|s| s.session == id).map(|s| &s.step)
    else {
        return;
    };
    let offset = cursor.clone();
    let session = next(c);
    change(c, id, |s| {
        s.session = session;
        s.step = GiftStep::Loading;
    });
    inventory(c, session, offset);
}

fn show(c: &mut TelegramClient, id: u64, body: &[u8]) {
    let Some(owner) = c.session.user_id else {
        return;
    };
    let Ok(page) = types::payments::SavedStarGifts::from_bytes(body) else {
        return failed(c, Request::Inventory(id), "INVALID");
    };
    let mut seen = std::collections::HashSet::new();
    let items = page
        .gifts
        .into_iter()
        .filter_map(|g| eligible(owner, g))
        .filter(|g| seen.insert(g.id))
        .collect();
    change(c, id, |s| {
        s.step =
            GiftStep::Collectibles(Arc::new(items), page.next_offset.filter(|o| !o.is_empty()));
    });
}

fn saved(gift: &TransferGift) -> enums::InputSavedStarGift {
    enums::InputSavedStarGift::User(types::InputSavedStarGiftUser {
        msg_id: gift.message_id,
    })
}

pub(super) fn review(c: &mut TelegramClient, id: u64, selected: i64) {
    let Some(GiftStep::Collectibles(items, _)) =
        shop(c).filter(|s| s.session == id).map(|s| &s.step)
    else {
        return;
    };
    let Some(gift) = items.iter().find(|g| g.id == selected) else {
        return;
    };
    let req = payments::GetSavedStarGift {
        stargift: vec![saved(gift)],
    };
    let summary = Arc::new(gift.clone());
    let session = next(c);
    change(c, id, |s| {
        s.session = session;
        s.step = GiftStep::CheckingTransfer(summary);
    });
    request(c, &req, ShopRequest::Transfer(Request::Verify(session)));
}

fn invoice(stargift: enums::InputSavedStarGift, to_id: enums::InputPeer) -> enums::InputInvoice {
    enums::InputInvoice::StarGiftTransfer(types::InputInvoiceStarGiftTransfer { stargift, to_id })
}

fn verify(c: &mut TelegramClient, id: u64, body: &[u8]) {
    let Some(GiftStep::CheckingTransfer(gift)) =
        shop(c).filter(|s| s.session == id).map(|s| &s.step)
    else {
        return;
    };
    let Some((_, peer)) = target(c) else {
        return failed(c, Request::Verify(id), "INVALID");
    };
    let current = types::payments::SavedStarGifts::from_bytes(body)
        .ok()
        .and_then(|mut p| {
            if p.gifts.len() == 1 {
                p.gifts.pop()
            } else {
                None
            }
        })
        .and_then(|row| eligible(c.session.user_id?, row));
    if current.as_ref() != Some(gift.as_ref()) {
        return failed(c, Request::Verify(id), "CHANGED");
    }
    if gift.fee.is_some() {
        let req = payments::GetPaymentForm {
            invoice: invoice(saved(gift), peer),
            theme_params: None,
        };
        request(c, &req, ShopRequest::Transfer(Request::Form(id)));
    } else {
        authorize(c, id, None);
    }
}

fn authorize(c: &mut TelegramClient, id: u64, body: Option<&[u8]>) {
    let Some(GiftStep::CheckingTransfer(gift)) =
        shop(c).filter(|s| s.session == id).map(|s| &s.step)
    else {
        return;
    };
    let form = match (gift.fee, body) {
        (None, None) => None,
        (Some(fee), Some(bytes)) => {
            let Some(form_id) = checkout::gift_form(bytes, fee.get().cast_signed(), c.session.env)
            else {
                return failed(c, Request::Form(id), "CHANGED");
            };
            Some(form_id)
        }
        _ => return,
    };
    let gift = Arc::clone(gift);
    let session = next(c);
    c.gift_state.form = form.map(|value| (session, value));
    change(c, id, |s| {
        s.session = session;
        s.step = GiftStep::ConfirmTransfer(gift);
    });
}

pub(super) fn confirm(c: &mut TelegramClient, id: u64) {
    let Some(GiftStep::ConfirmTransfer(gift)) =
        shop(c).filter(|s| s.session == id).map(|s| &s.step)
    else {
        return;
    };
    let Some((chat, peer)) = target(c) else {
        return failed(c, Request::Verify(id), "INVALID");
    };
    if c.gift_state
        .transfer
        .as_ref()
        .is_some_and(|s| s.result == StarPayment::Sending)
    {
        return;
    }
    let paid = gift.fee.is_some();
    let stargift = saved(gift);
    let form = if paid {
        let Some((_, form_id)) = c.gift_state.form.filter(|(s, _)| *s == id) else {
            return;
        };
        Some(form_id)
    } else {
        None
    };
    c.gift_state.form = None;
    c.gift_state.transfer = Some(Submitted {
        chat,
        session: id,
        result: StarPayment::Sending,
    });
    change(c, id, |s| {
        s.step = GiftStep::TransferResult(StarPayment::Sending);
    });
    if let Some(form_id) = form {
        let invoice = invoice(stargift, peer);
        request(
            c,
            &payments::SendStarsForm { form_id, invoice },
            ShopRequest::Transfer(Request::Paid(id)),
        );
    } else {
        request(
            c,
            &payments::TransferStarGift {
                stargift,
                to_id: peer,
            },
            ShopRequest::Transfer(Request::Free(id)),
        );
    }
}

fn complete(c: &mut TelegramClient, id: u64, result: StarPayment) {
    if let Some(s) = c
        .gift_state
        .transfer
        .as_mut()
        .filter(|s| s.session == id && s.result == StarPayment::Sending)
    {
        s.result = result;
        change(c, id, |shop| shop.step = GiftStep::TransferResult(result));
    }
}

pub(super) fn receive(c: &mut TelegramClient, req: Request, body: &[u8], now_ms: u64) {
    match req {
        Request::Inventory(id) => show(c, id, body),
        Request::Verify(id) => verify(c, id, body),
        Request::Form(id) => authorize(c, id, Some(body)),
        Request::Free(id) | Request::Paid(id) => {
            let response = if matches!(req, Request::Paid(_)) {
                types::payments::PaymentResult::from_bytes(body)
                    .ok()
                    .map(|p| p.updates)
            } else {
                enums::Updates::from_bytes(body).ok()
            };
            if let Some(updates) = response {
                complete(c, id, StarPayment::Paid);
                sync::process_updates(c, updates, now_ms);
            } else {
                complete(c, id, StarPayment::Unconfirmed);
            }
        }
    }
}

pub(super) fn failed(c: &mut TelegramClient, req: Request, error: &str) {
    match req {
        Request::Inventory(id) | Request::Verify(id) | Request::Form(id) => {
            let text = match error {
                "CHANGED" => "The gift or its price changed. Reopen your collectibles.",
                "OFFLINE" => "Reconnect to Telegram to check your collectibles.",
                _ => "Telegram could not verify this transfer. Reopen your collectibles.",
            };
            change(c, id, |s| s.step = GiftStep::Error(text.into()));
        }
        Request::Free(id) | Request::Paid(id) => {
            let result = match error {
                "OFFLINE" => StarPayment::Offline,
                "STARGIFT_TRANSFER_TOO_EARLY"
                | "STARGIFT_NOT_FOUND"
                | "STARGIFT_INVALID"
                | "PAYMENT_REQUIRED" => StarPayment::RefreshRequired,
                _ => checkout::stars::rejection(error),
            };
            complete(c, id, result);
        }
    }
}

pub(super) fn close(c: &mut TelegramClient, id: u64) {
    if c.gift_state
        .transfer
        .as_ref()
        .is_some_and(|s| s.session == id && s.result != StarPayment::Sending)
    {
        c.gift_state.transfer = None;
    }
}

pub(super) fn disconnect(c: &mut TelegramClient) {
    if let Some(s) = &c.gift_state.transfer {
        complete(c, s.session, StarPayment::Unconfirmed);
    }
}
