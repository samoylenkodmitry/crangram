//! One-time checkout with saved credentials or a provider-hosted method.
//! Only the last Pay action may request a temporary payment authorization.
pub(in crate::client) mod gateway;
use std::{fmt, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{
        enums,
        functions::{account, payments},
        types,
    },
};
use zeroize::Zeroize;

use crate::{
    AuthStage, ChatId, CheckoutStatus, DirtySlices, InvoiceReview, OrderQuote,
    ProviderPayment as Outcome, SavedCheckout, SavedStep, SensitiveText, VerificationLink,
    client::{PendingRpc, TelegramClient, sync, tracked_rpc},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    Message(ChatId, i64),
    Giveaway(ChatId),
}

#[derive(Clone, Debug)]
pub(crate) struct Charge {
    session: u64,
    pub(super) state: Outcome,
    pub(super) giveaway: Option<Arc<super::GiveawayOrder>>,
}

fn source(c: &TelegramClient, view: &crate::Checkout) -> Source {
    if c.bot_store.giveaway_order.is_some()
        || matches!(view.status, CheckoutStatus::InterruptedGiveaway { .. })
    {
        Source::Giveaway(view.chat)
    } else {
        Source::Message(view.chat, view.source)
    }
}

#[derive(Clone)]
pub(crate) struct Form {
    account: i64,
    id: i64,
    cards: Vec<types::PaymentSavedCredentialsCard>,
    gateways: Vec<gateway::Method>,
    token: Option<SensitiveText>,
    pub(super) info_id: Option<SensitiveText>,
    challenge: Option<Arc<types::account::Password>>,
}
impl fmt::Debug for Form {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Provider form [redacted]")
    }
}
impl Form {
    pub(super) fn new(form: &mut types::payments::PaymentForm, account: i64) -> Option<Self> {
        let gateways = gateway::options(form);
        let mut cards = form.saved_credentials.take().unwrap_or_default();
        if form.password_missing
            || cards.iter().enumerate().any(|(i, card)| {
                card.id.trim().is_empty()
                    || card.title.trim().is_empty()
                    || card.title.chars().any(char::is_control)
                    || cards[..i].iter().any(|prior| prior.id == card.id)
            })
        {
            cards.clear();
        }
        if form.form_id == 0 || (cards.is_empty() && gateways.is_empty()) {
            return None;
        }
        Some(Self {
            account,
            gateways,
            token: None,
            id: form.form_id,
            cards,
            info_id: None,
            challenge: None,
        })
    }
}
#[derive(Clone, Copy)]
pub(crate) enum Request {
    Challenge(u64),
    Authorization(u64),
    Submit(Source, u64),
}

fn active(c: &TelegramClient, session: u64) -> Option<(&Form, &Arc<InvoiceReview>)> {
    let form = c.bot_store.saved_form.as_ref()?;
    let view = c.bot_store.checkout.as_ref()?;
    let order = match &view.status {
        CheckoutStatus::SavedReview(order) => order,
        CheckoutStatus::Saved(saved) => &saved.order,
        _ => return None,
    };
    (view.session == session
        && !c.bot_store.provider_payments.contains_key(&source(c, view))
        && matches!(c.auth_stage, AuthStage::Authorized)
        && c.session.user_id == Some(form.account)
        && c.app_lock.visible()
        && super::unchanged(c, view, order)
        && order.confirmed_total().is_some()
        && (order.fields.is_empty() || form.info_id.is_some()))
    .then_some((form, order))
}

fn stage(c: &TelegramClient, session: u64) -> Option<SavedStep> {
    let view = c
        .bot_store
        .checkout
        .as_ref()
        .filter(|v| v.session == session)?;
    if let CheckoutStatus::Saved(saved) = &view.status {
        Some(saved.step)
    } else {
        None
    }
}

fn change(c: &mut TelegramClient, step: SavedStep) -> u64 {
    let session = super::next(c);
    if let Some(view) = c.bot_store.checkout.as_mut()
        && let CheckoutStatus::Saved(saved) = &mut view.status
    {
        Arc::make_mut(saved).step = step;
        view.session = session;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
    session
}

pub(in crate::client) fn review(c: &mut TelegramClient, session: u64) {
    let Some((form, order)) = active(c, session) else {
        return;
    };
    if matches!(stage(c, session), Some(SavedStep::Authorizing(_))) {
        return;
    }
    let saved = SavedCheckout {
        order: Arc::clone(order),
        methods: form
            .cards
            .iter()
            .map(|card| SensitiveText::from(card.title.as_str()))
            .collect(),
        gateways: form.gateways.iter().map(|g| g.label.clone()).collect(),
        page: None,
        new_method: None,
        step: SavedStep::Choose,
    };
    if let Some(form) = &mut c.bot_store.saved_form {
        form.challenge = None;
        form.token = None;
    }
    let next = super::next(c);
    if let Some(view) = &mut c.bot_store.checkout {
        view.session = next;
        view.status = CheckoutStatus::Saved(Arc::new(saved));
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(in crate::client) fn select(c: &mut TelegramClient, session: u64, method: usize) {
    if !matches!(
        stage(c, session),
        Some(SavedStep::Choose | SavedStep::Failed(_))
    ) || !active(c, session).is_some_and(|(form, _)| method < form.cards.len())
    {
        return;
    }
    let seq = change(c, SavedStep::Preparing(method));
    let request = Request::Challenge(seq);
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &account::GetPassword,
        PendingRpc::SavedPayment(request),
    )
    .is_err()
    {
        failed(c, request, "OFFLINE");
    }
}

pub(in crate::client) fn confirm(c: &mut TelegramClient, session: u64, password: SensitiveText) {
    let Some(SavedStep::Confirm(index)) = stage(c, session) else {
        return;
    };
    if password.is_empty() || active(c, session).is_none() {
        return;
    }
    let Some(pwd) = c
        .bot_store
        .saved_form
        .as_mut()
        .and_then(|f| f.challenge.take())
    else {
        return;
    };
    let Ok(proof) =
        crate::client::two_step::build_current_password_check(&pwd, Some(password.as_str()))
    else {
        change(
            c,
            SavedStep::Failed("Unable to verify this password. Choose the method again."),
        );
        return;
    };
    drop(password);
    let seq = change(c, SavedStep::Authorizing(index));
    let request = Request::Authorization(seq);
    // Telegram requires at least 60 seconds. Never cache or reuse the returned authorization.
    let mut rpc = account::GetTmpPassword {
        password: proof,
        period: 60,
    };
    let result = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &rpc,
        PendingRpc::SavedPayment(request),
    );
    if let enums::InputCheckPasswordSrp::InputCheckPasswordSrp(check) = &mut rpc.password {
        check.a.zeroize();
        check.m1.zeroize();
    }
    if result.is_err() {
        failed(c, request, "OFFLINE");
    }
}

fn authorize(c: &mut TelegramClient, session: u64, body: &[u8]) {
    let Some(SavedStep::Authorizing(index)) = stage(c, session) else {
        return;
    };
    let Some((form, _)) = active(c, session) else {
        return super::dismiss(c);
    };
    let Some(card) = form.cards.get(index) else {
        return super::dismiss(c);
    };
    let Ok(mut auth) = types::account::TmpPassword::from_bytes(body) else {
        return failed(c, Request::Authorization(session), "INVALID");
    };
    if auth.tmp_password.is_empty()
        || !c
            .link
            .server_time_ms()
            .is_some_and(|now| now < i64::from(auth.valid_until) * 1000)
    {
        auth.tmp_password.zeroize();
        return failed(c, Request::Authorization(session), "EXPIRED");
    }
    let credentials = enums::InputPaymentCredentials::Saved(types::InputPaymentCredentialsSaved {
        id: card.id.clone(),
        tmp_password: auth.tmp_password,
    });
    submit(c, session, credentials);
}

fn submit(c: &mut TelegramClient, session: u64, credentials: enums::InputPaymentCredentials) {
    let Some((form, order)) = active(c, session) else {
        return super::dismiss(c);
    };
    let Some(view) = &c.bot_store.checkout else {
        return;
    };
    let key = source(c, view);
    let Some(invoice) = super::input(c, view.chat, view.source) else {
        return super::dismiss(c);
    };
    let mut rpc = payments::SendPaymentForm {
        form_id: form.id,
        invoice,
        requested_info_id: form.info_id.as_ref().map(|id| id.as_str().to_owned()),
        shipping_option_id: match &order.quote {
            OrderQuote::Options { selected, .. } => selected.clone(),
            _ => None,
        },
        credentials,
        tip_amount: None,
    };
    let result = send(c, Request::Submit(key, session), &rpc);
    if let enums::InputPaymentCredentials::Saved(card) = &mut rpc.credentials {
        card.tmp_password.zeroize();
        card.id.zeroize();
    }
    if let enums::InputPaymentCredentials::InputPaymentCredentials(method) = &mut rpc.credentials {
        method.data.data.zeroize();
    }
    rpc.requested_info_id.zeroize();
    c.bot_store.saved_form = None;
    let outcome = if let Err(reason) = result {
        Outcome::Rejected(reason)
    } else {
        c.bot_store.provider_payments.insert(
            key,
            Charge {
                session,
                state: Outcome::Sending,
                giveaway: c.bot_store.giveaway_order.clone(),
            },
        );
        Outcome::Sending
    };
    display(c, key, outcome);
}

// Flush the reminder before dispatch. All exits return to credential cleanup.
fn send(
    c: &mut TelegramClient,
    request: Request,
    rpc: &payments::SendPaymentForm,
) -> Result<(), &'static str> {
    if !c.link.is_ready() {
        return Err("Reconnect and reopen this invoice. No payment was sent.");
    }
    if let Some(order) = &c.bot_store.giveaway_order {
        order.reserve().map_err(|_| "No payment was sent. Reopen Giveaways to check the previous payment or check device storage.")?;
    }
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        rpc,
        PendingRpc::SavedPayment(request),
    )
    .is_err()
    {
        if c.bot_store
            .giveaway_order
            .as_ref()
            .is_some_and(|order| order.settled().is_err())
        {
            super::giveaway::cleanup_failed(c);
        }
        return Err("The payment could not start. Reconnect and reopen this invoice.");
    }
    Ok(())
}

fn display(c: &mut TelegramClient, key: Source, state: Outcome) {
    if c.bot_store
        .checkout
        .as_ref()
        .is_some_and(|view| source(c, view) == key)
        && let Some(v) = c.bot_store.checkout.as_mut()
    {
        v.status = match &c.bot_store.giveaway_order {
            Some(order) => order.result(state),
            None => CheckoutStatus::Provider(state),
        };
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

fn complete(c: &mut TelegramClient, key: Source, session: u64, result: Outcome) -> bool {
    let Some(charge) = c.bot_store.provider_payments.get_mut(&key) else {
        return false;
    };
    if charge.session != session || charge.state != Outcome::Sending {
        return false;
    }
    if matches!(result, Outcome::Rejected(_))
        || (charge.giveaway.is_some() && result == Outcome::Paid)
    {
        if charge
            .giveaway
            .as_ref()
            .is_some_and(|order| order.settled().is_err())
        {
            super::giveaway::cleanup_failed(c);
        }
        c.bot_store.provider_payments.remove(&key);
    } else {
        charge.state = result.clone();
    }
    display(c, key, result);
    true
}

fn verification(raw: &str) -> Option<VerificationLink> {
    let url = url::Url::parse(raw).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    Some(VerificationLink {
        host: url.domain()?.to_owned(),
        url: SensitiveText::from(url.as_str()),
    })
}

pub(in crate::client) fn receive(
    c: &mut TelegramClient,
    request: Request,
    body: &[u8],
    now_ms: u64,
) {
    use enums::payments::PaymentResult;
    match request {
        Request::Challenge(session) => {
            let Some(SavedStep::Preparing(index)) = stage(c, session) else {
                return;
            };
            if active(c, session).is_none() {
                return super::dismiss(c);
            }
            let Some(pwd) = types::account::Password::from_bytes(body)
                .ok()
                .filter(|p| p.has_password)
            else {
                return failed(c, request, "PASSWORD_MISSING");
            };
            if let Some(form) = &mut c.bot_store.saved_form {
                form.challenge = Some(Arc::new(pwd));
            }
            change(c, SavedStep::Confirm(index));
        }
        Request::Authorization(session) => authorize(c, session, body),
        Request::Submit(key, session) => {
            let state = match PaymentResult::from_bytes(body) {
                Ok(PaymentResult::PaymentResult(paid)) => {
                    if complete(c, key, session, Outcome::Paid) {
                        sync::process_updates(c, paid.updates, now_ms);
                    }
                    return;
                }
                Ok(PaymentResult::PaymentVerificationNeeded(check)) => {
                    verification(&check.url).map_or(Outcome::Unconfirmed, Outcome::Verification)
                }
                Err(_) => Outcome::Unconfirmed,
            };
            complete(c, key, session, state);
        }
    }
}

pub(in crate::client) fn failed(c: &mut TelegramClient, request: Request, error: &str) {
    match request {
        Request::Submit(key, session) => {
            let result = match error {
                "FORM_EXPIRED"
                | "FORM_ID_EMPTY"
                | "BOT_INVOICE_INVALID"
                | "SHIPPING_OPTION_INVALID"
                | "REQUESTED_INFO_ID_INVALID" => Outcome::Rejected(
                    "Reopen the invoice to review the latest total and delivery options.",
                ),
                "PAYMENT_CREDENTIALS_INVALID" | "TMP_PASSWORD_INVALID" => Outcome::Rejected(
                    "Telegram rejected this method. Reopen the invoice to choose again.",
                ),
                _ => Outcome::Unconfirmed,
            };
            complete(c, key, session, result);
        }
        Request::Challenge(session) | Request::Authorization(session) => {
            if !matches!(
                stage(c, session),
                Some(SavedStep::Preparing(_) | SavedStep::Authorizing(_))
            ) {
                return;
            }
            let message = match error {
                "PASSWORD_HASH_INVALID" => {
                    "Incorrect two-step password. Select the method to try again."
                }
                "PASSWORD_MISSING" | "TMP_PASSWORD_DISABLED" => {
                    "Enable Telegram two-step verification to use a saved method."
                }
                "OFFLINE" => "Reconnect before choosing a payment method.",
                _ => "Telegram could not authorize this method. No payment was sent.",
            };
            change(c, SavedStep::Failed(message));
        }
    }
}

pub(in crate::client) fn disconnected(c: &mut TelegramClient) {
    if let Some(view) = &c.bot_store.checkout
        && matches!(view.status, CheckoutStatus::Saved(_))
    {
        super::dismiss(c);
    }
    let active = c.bot_store.checkout.as_ref().map(|v| source(c, v));
    let mut changed = false;
    for (key, charge) in &mut c.bot_store.provider_payments {
        if charge.state == Outcome::Sending {
            charge.state = Outcome::Unconfirmed;
            changed |= active.as_ref() == Some(key);
        }
    }
    if changed && let Some(key) = active {
        display(c, key, Outcome::Unconfirmed);
    }
}
