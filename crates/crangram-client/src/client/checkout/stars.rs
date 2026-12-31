//! One-time purchases require a fresh confirmation for a validated message invoice.
use std::sync::Arc;

use crangram_tl::{
    TlDeserialize,
    api::{functions::payments, types},
};

use crate::{
    AuthStage, ChatId, CheckoutStatus, DirtySlices, StarPayment,
    client::{PendingRpc, TelegramClient, sync, tracked_rpc},
};

type Source = (ChatId, i64);

pub(in crate::client) fn review(c: &mut TelegramClient, session: u64) {
    let Some(view) = c
        .bot_store
        .checkout
        .as_ref()
        .filter(|v| v.session == session)
    else {
        return;
    };
    let CheckoutStatus::StarsReview(order) = &view.status else {
        return;
    };
    if c.bot_store.stars_form.is_none() || !super::unchanged(c, view, order) {
        return super::dismiss(c);
    }
    let order = Arc::clone(order);
    // The first tap cannot authorize the second step, even if delivered twice.
    let confirmation = super::next(c);
    if let Some(view) = c.bot_store.checkout.as_mut() {
        view.session = confirmation;
        view.status = CheckoutStatus::ConfirmStars(order);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(in crate::client) fn confirm(c: &mut TelegramClient, session: u64) {
    let Some(view) = c
        .bot_store
        .checkout
        .as_ref()
        .filter(|v| v.session == session)
    else {
        return;
    };
    let CheckoutStatus::ConfirmStars(order) = &view.status else {
        return;
    };
    let key = (view.chat, view.source);
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || c.bot_store.star_payments.contains_key(&key)
        || !super::unchanged(c, view, order)
    {
        return super::dismiss(c);
    }
    let Some(invoice) = super::input(c, key.0, key.1) else {
        return super::dismiss(c);
    };
    let Some(form_id) = c.bot_store.stars_form.take() else {
        return super::dismiss(c);
    };
    let result = if c.link.is_ready()
        && tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &payments::SendStarsForm { form_id, invoice },
            PendingRpc::StarPayment {
                chat: key.0,
                source: key.1,
                session,
            },
        )
        .is_ok()
    {
        c.bot_store
            .star_payments
            .insert(key, (session, StarPayment::Sending));
        StarPayment::Sending
    } else {
        StarPayment::Offline
    };
    display(c, key, result);
}

fn display(c: &mut TelegramClient, key: Source, result: StarPayment) {
    if let Some(view) = c
        .bot_store
        .checkout
        .as_mut()
        .filter(|v| (v.chat, v.source) == key)
    {
        view.status = CheckoutStatus::Payment(result);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

fn complete(c: &mut TelegramClient, key: Source, session: u64, result: StarPayment) -> bool {
    let Some((token, previous)) = c.bot_store.star_payments.get_mut(&key) else {
        return false;
    };
    if *token != session || *previous != StarPayment::Sending {
        return false;
    }
    // A timeout can occur after payment. Only a definite rejection unlocks another attempt.
    if matches!(
        result,
        StarPayment::RefreshRequired | StarPayment::LowBalance
    ) {
        c.bot_store.star_payments.remove(&key);
    } else {
        *previous = result;
    }
    display(c, key, result);
    true
}

pub(in crate::client) fn receive(
    c: &mut TelegramClient,
    key: Source,
    session: u64,
    body: &[u8],
    now_ms: u64,
) {
    let Ok(result) = types::payments::PaymentResult::from_bytes(body) else {
        complete(c, key, session, StarPayment::Unconfirmed);
        return;
    };
    if complete(c, key, session, StarPayment::Paid) {
        sync::process_updates(c, result.updates, now_ms);
    }
}

pub(in crate::client) fn failed(c: &mut TelegramClient, key: Source, session: u64, error: &str) {
    complete(c, key, session, rejection(error));
}

pub(in crate::client) fn rejection(error: &str) -> StarPayment {
    match error {
        "STARS_FORM_AMOUNT_MISMATCH" | "FORM_EXPIRED" | "FORM_ID_EMPTY" | "BOT_INVOICE_INVALID" => {
            StarPayment::RefreshRequired
        }
        "BALANCE_TOO_LOW" => StarPayment::LowBalance,
        _ => StarPayment::Unconfirmed,
    }
}

pub(in crate::client) fn disconnected(c: &mut TelegramClient) {
    let active = c.bot_store.checkout.as_ref().map(|v| (v.chat, v.source));
    let mut changed = false;
    for (&key, (_, state)) in &mut c.bot_store.star_payments {
        if *state == StarPayment::Sending {
            *state = StarPayment::Unconfirmed;
            changed |= active == Some(key);
        }
    }
    if changed && let Some(key) = active {
        display(c, key, StarPayment::Unconfirmed);
    }
}
