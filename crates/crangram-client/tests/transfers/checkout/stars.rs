//! A simulated Stars merchant. No external payment provider or account.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{Checkout, CheckoutStatus, ClientCommand, StarPayment, StarsBalance};

use super::{
    Reply, SignedIn, TlDeserialize, TlSerialize, enums, line, messages, offer, open, payments,
    sample_bot_user, sample_invoice, types,
};

fn merchant(response: impl Fn() -> Reply + Send + 'static) -> (SignedIn, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let submits = Arc::clone(&count);
    let mut app = SignedIn::new(move |q| {
        if messages::GetHistory::from_bytes(q).is_ok() {
            return Reply::Result(offer("XTR"));
        }
        if payments::GetPaymentForm::from_bytes(q).is_ok() {
            let mut invoice = sample_invoice("XTR");
            invoice.prices = vec![line("Guide", 125)];
            return Reply::Result(
                types::payments::PaymentFormStars {
                    form_id: 887766,
                    bot_id: 901,
                    title: "Guide".into(),
                    description: String::new(),
                    photo: None,
                    invoice,
                    users: vec![sample_bot_user(901, 9001, "Book store", "books_bot")],
                }
                .to_bytes(),
            );
        }
        assert!(payments::SendPaymentForm::from_bytes(q).is_err());
        if let Ok(request) = payments::SendStarsForm::from_bytes(q) {
            assert_eq!(request.form_id, 887766);
            let enums::InputInvoice::Message(message) = request.invoice else {
                panic!("invoice source")
            };
            assert_eq!(message.msg_id, 7);
            assert!(matches!(message.peer,enums::InputPeer::User(p) if p.user_id==77));
            submits.fetch_add(1, Ordering::SeqCst);
            return response();
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
    (app, count)
}

fn checkout(app: &SignedIn) -> &Checkout {
    app.client
        .snapshot_ref()
        .bot_chat
        .checkout
        .as_ref()
        .expect("order")
}

fn review(app: &mut SignedIn) -> u64 {
    open(app);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .bot_chat
            .checkout
            .as_ref()
            .is_some_and(|v| matches!(v.status, CheckoutStatus::StarsReview(_)))
    }));
    let view = checkout(app);
    let CheckoutStatus::StarsReview(order) = &view.status else {
        panic!("review")
    };
    assert_eq!(order.seller, "@books_bot");
    assert_eq!(order.subtotal, "125 Stars");
    assert!(!format!("{view:?}").contains("887766"));
    let first = view.session;
    app.client
        .dispatch(ClientCommand::ConfirmStarPayment(first));
    app.client.dispatch(ClientCommand::ReviewStarPayment(first));
    app.client.tick();
    let current = checkout(app);
    assert!(matches!(current.status, CheckoutStatus::ConfirmStars(_)));
    assert_ne!(current.session, first);
    current.session
}

pub(crate) fn paid() -> Reply {
    let balance = enums::StarsAmount::StarsAmount(types::StarsAmount {
        amount: 37,
        nanos: 0,
    });
    Reply::Result(
        types::payments::PaymentResult {
            updates: enums::Updates::UpdateShort(types::UpdateShort {
                update: enums::Update::StarsBalance(types::UpdateStarsBalance { balance }),
                date: cranpose_services::unix_time_secs() as i32,
            }),
        }
        .to_bytes(),
    )
}

#[test]
fn a_fresh_confirmation_pays_the_displayed_invoice_once_and_applies_the_balance_update() {
    let (mut app, count) = merchant(paid);
    app.client.dispatch(ClientCommand::LoadStarsBalance);
    let cancelled = review(&mut app);
    app.client.dispatch(ClientCommand::CloseCheckout(cancelled));
    app.client.tick();
    let token = review(&mut app);
    app.client
        .dispatch(ClientCommand::ConfirmStarPayment(cancelled));
    app.client.tick();
    assert_eq!(count.load(Ordering::SeqCst), 0);
    for _ in 0..2 {
        app.client
            .dispatch(ClientCommand::ConfirmStarPayment(token));
    }
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .bot_chat
            .checkout
            .as_ref()
            .is_some_and(|v| v.status == CheckoutStatus::Payment(StarPayment::Paid))
    }));
    let StarsBalance::Available(amount) = app
        .client
        .snapshot_ref()
        .self_extended_profile
        .stars_balance
    else {
        panic!("balance")
    };
    assert_eq!(Some(amount), crangram_client::StarAmount::from_parts(37, 0));
    app.client.dispatch(ClientCommand::CloseCheckout(token));
    open(&mut app);
    assert_eq!(
        checkout(&app).status,
        CheckoutStatus::Payment(StarPayment::Paid)
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn uncertain_payment_cannot_replay_and_rejected_forms_require_a_fresh_review() {
    for (reason, expected) in [
        ("STARS_FORM_AMOUNT_MISMATCH", StarPayment::RefreshRequired),
        ("BALANCE_TOO_LOW", StarPayment::LowBalance),
        ("FORM_SUBMIT_DUPLICATE", StarPayment::Unconfirmed),
        ("FORM_EXPIRED", StarPayment::RefreshRequired),
        ("PAYMENT_TIMEOUT", StarPayment::Unconfirmed),
    ] {
        let (mut app, count) = merchant(move || Reply::Error(400, reason.into()));
        let token = review(&mut app);
        app.client
            .dispatch(ClientCommand::ConfirmStarPayment(token));
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .bot_chat
                .checkout
                .as_ref()
                .is_some_and(|v| v.status == CheckoutStatus::Payment(expected))
        }));
        app.client.dispatch(ClientCommand::CloseCheckout(token));
        if expected == StarPayment::Unconfirmed {
            open(&mut app);
            assert_eq!(checkout(&app).status, CheckoutStatus::Payment(expected));
        } else {
            assert_ne!(review(&mut app), token);
        }
        app.client
            .dispatch(ClientCommand::ConfirmStarPayment(token));
        app.client.tick();
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn closing_an_in_flight_purchase_keeps_the_receipt_and_late_updates() {
    let (mut app, count) = merchant(paid);
    app.client.dispatch(ClientCommand::LoadStarsBalance);
    let session = review(&mut app);
    app.client
        .dispatch(ClientCommand::ConfirmStarPayment(session));
    app.client.dispatch(ClientCommand::CloseCheckout(session));
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().self_extended_profile.stars_balance,
        StarsBalance::Available(_)
    )));
    assert!(app.client.snapshot_ref().bot_chat.checkout.is_none());
    open(&mut app);
    assert_eq!(
        checkout(&app).status,
        CheckoutStatus::Payment(StarPayment::Paid)
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn disconnect_after_payment_never_authorizes_an_automatic_retry() {
    let (mut app, count) = merchant(|| Reply::Disconnect);
    let session = review(&mut app);
    app.client
        .dispatch(ClientCommand::ConfirmStarPayment(session));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .bot_chat
            .checkout
            .as_ref()
            .is_some_and(|v| v.status == CheckoutStatus::Payment(StarPayment::Unconfirmed))
    }));
    app.client.dispatch(ClientCommand::CloseCheckout(session));
    open(&mut app);
    app.client
        .dispatch(ClientCommand::ConfirmStarPayment(session));
    app.client.tick();
    assert_eq!(
        checkout(&app).status,
        CheckoutStatus::Payment(StarPayment::Unconfirmed)
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[test]
fn deleting_a_reviewed_invoice_revokes_its_confirmation() {
    let (mut app, count) = merchant(paid);
    let token = review(&mut app);
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteMessages(types::UpdateDeleteMessages {
                messages: vec![7],
                pts: 1,
                pts_count: 1,
            }),
            date: cranpose_services::unix_time_secs() as i32,
        }
        .to_bytes(),
    );
    app.client
        .dispatch(ClientCommand::ConfirmStarPayment(token));
    app.client.tick();
    assert!(app.client.snapshot_ref().bot_chat.checkout.is_none());
    assert_eq!(count.load(Ordering::SeqCst), 0);
}
