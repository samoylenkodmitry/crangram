//! Freeze the chosen options before eligibility and invoice requests. Only a new token can pay.
use std::sync::Arc;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions::payments, types},
};

use super::{Request, change, fail, next, request, shop};
use crate::{
    ChatId, GiftDraft, GiftQuote, GiftStep, StarPayment,
    client::{PendingRpc, TelegramClient, checkout, sync, tracked_rpc},
};

fn invoice(c: &TelegramClient, id: u64) -> Option<(ChatId, enums::InputInvoice)> {
    let order = shop(c).filter(|s| s.session == id)?;
    if let GiftStep::CheckingResale(q) | GiftStep::ConfirmResale(q) = &order.step {
        return super::resale::invoice(c, q);
    }
    let info = c
        .chat_info
        .as_ref()
        .filter(|info| !info.blocked && info.extended.gift_access.is_some())?;
    let gift = match &order.step {
        GiftStep::CheckingBid(bid) | GiftStep::ConfirmBid(bid) => bid.auction.gift_id,
        GiftStep::Checking(q) | GiftStep::Confirm(q) => q.draft.id,
        _ => return None,
    };
    let design = order.designs.iter().find(|d| d.id == gift)?;
    if design.premium
        && !c
            .session
            .user_id
            .and_then(|uid| c.users.get(&uid))
            .is_some_and(|user| user.premium)
    {
        return None;
    }
    if let GiftStep::CheckingBid(bid) | GiftStep::ConfirmBid(bid) = &order.step {
        return Some((info.chat, super::auction::invoice(c, bid)?));
    }
    let (GiftStep::Checking(quote) | GiftStep::Confirm(quote)) = &order.step else {
        return None;
    };
    let draft = &quote.draft;
    let message = (!draft.message.is_empty()).then(|| types::TextWithEntities {
        text: draft.message.clone(),
        entities: Vec::new(),
    });
    Some((
        info.chat,
        enums::InputInvoice::StarGift(types::InputInvoiceStarGift {
            peer: c.input_peer_for(info.chat)?,
            gift_id: draft.id,
            hide_name: draft.hide_name,
            include_upgrade: draft.upgrade,
            message,
        }),
    ))
}

pub(super) fn review(c: &mut TelegramClient, id: u64, draft: GiftDraft) {
    let Some(order) = shop(c).filter(|s| s.session == id && s.step == GiftStep::Choose) else {
        return;
    };
    let Some(design) = order.designs.iter().find(|d| d.id == draft.id) else {
        return;
    };
    let crate::GiftPrice::Fixed(stars) = design.price else {
        return;
    };
    if draft.message.encode_utf16().count() > order.note_limit.unwrap_or_default() as usize {
        return;
    }
    let total = if draft.upgrade {
        let Some(total) = design.upgrade.and_then(|price| price.checked_add(stars)) else {
            return;
        };
        total
    } else {
        stars
    };
    let check = design.check_access;
    let gift_id = design.id;
    let fresh = next(c);
    change(c, id, |s| {
        s.session = fresh;
        s.step = GiftStep::Checking(Arc::new(GiftQuote { draft, total }));
    });
    if check {
        request(
            c,
            &payments::CheckCanSendGift { gift_id },
            Request::Check(fresh),
        );
    } else {
        fetch(c, fresh);
    }
}

pub(super) fn fetch(c: &mut TelegramClient, id: u64) {
    let Some((_, invoice)) = invoice(c, id) else {
        return fail(c, Request::Form(id), "PREMIUM_ACCOUNT_REQUIRED");
    };
    request(
        c,
        &payments::GetPaymentForm {
            invoice,
            theme_params: None,
        },
        Request::Form(id),
    );
}

pub(super) fn eligibility(c: &mut TelegramClient, id: u64, bytes: &[u8]) {
    use enums::payments::CheckCanSendGiftResult as Check;
    if !shop(c).is_some_and(|s| s.session == id && matches!(s.step, GiftStep::Checking(_))) {
        return;
    }
    match Check::from_bytes(bytes) {
        Ok(Check::Ok(_)) => fetch(c, id),
        Ok(Check::Fail(f)) if !f.reason.text.trim().is_empty() => {
            change(c, id, |s| s.step = GiftStep::Error(f.reason.text));
        }
        _ => fail(c, Request::Check(id), "INVALID"),
    }
}

pub(super) fn form(c: &mut TelegramClient, id: u64, bytes: &[u8]) {
    let Some(step) = shop(c).filter(|s| s.session == id).map(|s| &s.step) else {
        return;
    };
    let (total, confirmed) = match step {
        GiftStep::Checking(quote) => (quote.total, GiftStep::Confirm(Arc::clone(quote))),
        GiftStep::CheckingResale(q) => (q.item.stars, GiftStep::ConfirmResale(Arc::clone(q))),
        GiftStep::CheckingBid(bid) => (bid.charge, GiftStep::ConfirmBid(Arc::clone(bid))),
        _ => return,
    };
    let Some(form_id) = checkout::gift_form(bytes, total, c.session.env) else {
        return change(c, id, |s| {
            s.step = GiftStep::Error("The price or terms changed. Open the catalog again.".into());
        });
    };
    let confirmation = next(c);
    c.gift_state.form = Some((confirmation, form_id));
    change(c, id, |s| {
        s.session = confirmation;
        s.step = confirmed;
    });
}

pub(super) fn confirm(c: &mut TelegramClient, id: u64) {
    if !shop(c).is_some_and(|s| {
        s.session == id
            && matches!(
                s.step,
                GiftStep::Confirm(_) | GiftStep::ConfirmBid(_) | GiftStep::ConfirmResale(_)
            )
    }) {
        return;
    }
    let Some((chat, invoice)) = invoice(c, id) else {
        return fail(c, Request::Form(id), "INVALID");
    };
    if c.gift_state.payments.contains_key(&chat) {
        return;
    }
    let Some((_, form_id)) = c.gift_state.form.take().filter(|(tag, _)| *tag == id) else {
        return;
    };
    let payment = if c.link.is_ready()
        && tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &payments::SendStarsForm { form_id, invoice },
            PendingRpc::GiftShop(Request::Pay(chat, id)),
        )
        .is_ok()
    {
        c.gift_state
            .payments
            .insert(chat, (id, StarPayment::Sending));
        StarPayment::Sending
    } else {
        StarPayment::Offline
    };
    change(c, id, |s| s.step = GiftStep::Payment(payment));
}

fn complete(c: &mut TelegramClient, chat: ChatId, id: u64, outcome: StarPayment) -> bool {
    let Some((_, state)) = c
        .gift_state
        .payments
        .get_mut(&chat)
        .filter(|(tag, status)| *tag == id && *status == StarPayment::Sending)
    else {
        return false;
    };
    *state = outcome;
    change(c, id, |s| s.step = GiftStep::Payment(outcome));
    true
}

pub(super) fn result(c: &mut TelegramClient, chat: ChatId, id: u64, bytes: &[u8], now_ms: u64) {
    if let Ok(payment) = types::payments::PaymentResult::from_bytes(bytes) {
        if complete(c, chat, id, StarPayment::Paid) {
            sync::process_updates(c, payment.updates, now_ms);
        }
    } else {
        complete(c, chat, id, StarPayment::Unconfirmed);
    }
}

pub(super) fn failed(c: &mut TelegramClient, chat: ChatId, id: u64, error: &str) {
    let outcome = match error {
        "STARGIFT_USAGE_LIMITED"
        | "STARGIFT_SOLD_OUT"
        | "STARGIFT_INVALID"
        | "STARGIFT_NOT_FOUND" => StarPayment::RefreshRequired,
        _ => checkout::stars::rejection(error),
    };
    complete(c, chat, id, outcome);
}
