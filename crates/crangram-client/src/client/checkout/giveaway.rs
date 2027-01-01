//! A purchased giveaway is a one-time provider invoice without a message.
//! The original random ID and prize terms survive every checkout step.
use std::sync::Arc;

use crangram_tl::api::{enums, functions::payments};

use super::{
    Checkout, CheckoutStatus, InvoiceOffer, InvoiceReview, TelegramClient,
    provider::{Form, Source},
};
use crate::{
    AuthStage, ChatId, GiveawayPurchase, ProviderPayment,
    client::{
        channel_boost::giveaway::{allowed, shop},
        chat_info, payment_receipt, random_i64,
    },
    schedule_now,
    storage::giveaway as reminders,
};

#[derive(Clone, Debug)]
pub(crate) struct GiveawayOrder {
    account: crate::AccountKey,
    channel: ChatId,
    host: String,
    id: i64,
    purchase: Arc<GiveawayPurchase>,
    pub(super) quote: InvoiceOffer,
}

type Response = (CheckoutStatus, Option<i64>, Option<Form>);

pub(super) fn unavailable() -> CheckoutStatus {
    CheckoutStatus::Provider(ProviderPayment::Rejected(
        "No payment was sent. Reopen Giveaways to check the latest price and supported payment methods.",
    ))
}

impl GiveawayOrder {
    pub(super) fn reserve(&self) -> Result<(), crate::error::ClientError> {
        reminders::reserve(self.account, self.channel, self.id, &self.purchase)
    }

    pub(super) fn settled(&self) -> Result<(), crate::error::ClientError> {
        reminders::clear(self.account, self.channel, self.id)
    }

    pub(super) fn result(&self, state: ProviderPayment) -> CheckoutStatus {
        CheckoutStatus::Giveaway(Arc::clone(&self.purchase), state)
    }

    pub(super) fn matches(&self, chat: ChatId, source: i64) -> bool {
        self.channel == chat && self.id == source
    }

    pub(super) fn current(&self, c: &TelegramClient) -> bool {
        let ChatId::Channel(id) = self.channel else {
            return false;
        };
        matches!(c.auth_stage, AuthStage::Authorized)
            && c.app_lock.visible()
            && c.session.account_key() == Some(self.account)
            && c.active_chat == Some(self.channel)
            && c.chats.get(&id).is_some_and(|chat| chat.title == self.host)
            && allowed(c, self.channel)
            && i64::from(self.purchase.terms.until) > schedule_now()
    }

    pub(super) fn invoice(
        &self,
        c: &TelegramClient,
        chat: ChatId,
        id: i64,
    ) -> Option<enums::InputInvoice> {
        if !self.matches(chat, id) || !self.current(c) {
            return None;
        }
        shop::invoice(c, chat, &self.purchase, self.id)
    }

    pub(super) fn review(
        &self,
        result: Option<(InvoiceReview, Option<i64>, Option<Form>)>,
    ) -> Response {
        let Some((mut review, None, Some(form))) = result else {
            return (unavailable(), None, None);
        };
        review.title = format!("Giveaway in {} · {}", self.host, review.title);
        (
            CheckoutStatus::SavedReview(Arc::new(review)),
            None,
            Some(form),
        )
    }
}

fn present(c: &mut TelegramClient, order: Arc<GiveawayOrder>, status: CheckoutStatus) -> u64 {
    let session = open(c, order.channel, order.id, status);
    c.bot_store.giveaway_order = Some(order);
    session
}

fn open(c: &mut TelegramClient, channel: ChatId, id: i64, status: CheckoutStatus) -> u64 {
    payment_receipt::close(c);
    chat_info::handle_close_chat_info(c);
    c.bot_store.saved_form = None;
    c.bot_store.stars_form = None;
    let session = super::next(c);
    c.bot_store.checkout = Some(Checkout {
        session,
        chat: channel,
        source: id,
        status,
    });
    c.bot_store.giveaway_order = None;
    c.mark_dirty_slices(crate::DirtySlices::MESSAGES);
    session
}

fn active_account(c: &TelegramClient, channel: ChatId) -> Option<crate::AccountKey> {
    if c.active_chat != Some(channel)
        || !c.app_lock.visible()
        || !matches!(c.auth_stage, AuthStage::Authorized)
    {
        return None;
    }
    c.session.account_key()
}

// Only an in-memory order can retain a provider verification link.
pub(in crate::client) fn resume(
    c: &mut TelegramClient,
    channel: ChatId,
) -> Result<bool, &'static str> {
    let account =
        active_account(c, channel).ok_or("Open this chat to review giveaway payments.")?;
    if c.bot_store.checkout.is_some() {
        return Err("Close the current order first.");
    }
    if let Some(charge) = c
        .bot_store
        .provider_payments
        .get(&Source::Giveaway(channel))
    {
        let order = charge
            .giveaway
            .as_ref()
            .filter(|o| o.account == account)
            .ok_or("Check the earlier giveaway payment first.")?;
        let status = order.result(charge.state.clone());
        let original = Arc::clone(order);
        present(c, original, status);
        return Ok(true);
    }
    let Some(saved) = reminders::load(account, channel)
        .map_err(|_| "CranGram could not check previous giveaway payments. Check your storage before trying again.")? else {
        return Ok(false);
    };
    // Do not reconstruct an invoice, a payment form or a verification link.
    let status = CheckoutStatus::InterruptedGiveaway {
        prize: saved.prize,
        winners: saved.winners,
        until: saved.until,
        total: saved.total,
        test: account.env == crangram_mtproto::Environment::Test,
    };
    open(c, channel, saved.id, status);
    Ok(true)
}

// The payer explicitly reviewed the outcome elsewhere. No RPC is sent.
pub(in crate::client) fn acknowledge(c: &mut TelegramClient, session: u64, order: i64) {
    let Some(view) = c
        .bot_store
        .checkout
        .as_ref()
        .filter(|v| v.session == session && v.source == order)
    else {
        return;
    };
    let Some(account) = active_account(c, view.chat) else {
        return;
    };
    let source = Source::Giveaway(view.chat);
    match (&view.status, c.bot_store.provider_payments.get(&source)) {
        (CheckoutStatus::InterruptedGiveaway { .. }, None) => {}
        (CheckoutStatus::Giveaway(_, outcome), Some(charge))
            if matches!(
                outcome,
                ProviderPayment::Unconfirmed | ProviderPayment::Verification(_)
            ) && *outcome == charge.state
                && charge
                    .giveaway
                    .as_ref()
                    .is_some_and(|o| o.account == account && o.matches(view.chat, view.source)) => {
        }
        _ => return,
    }
    if reminders::clear(account, view.chat, view.source).is_err() {
        cleanup_failed(c);
        return;
    }
    c.bot_store.provider_payments.remove(&source);
    super::dismiss(c);
}

pub(super) fn cleanup_failed(c: &mut TelegramClient) {
    c.status_banner = Some("CranGram could not clear the local payment reminder. Check your storage and reopen Giveaways.".into());
    c.mark_dirty_slices(crate::DirtySlices::BANNER);
}

pub(in crate::client) fn begin(
    c: &mut TelegramClient,
    channel: ChatId,
    purchase: GiveawayPurchase,
) -> Result<(), &'static str> {
    if c.active_chat != Some(channel) {
        return Err("Open this chat before starting checkout.");
    }
    if c.bot_store.checkout.is_some() {
        return Err("Close the current order first.");
    }
    let ChatId::Channel(host_id) = channel else {
        return Err("Select a channel or supergroup.");
    };
    let host = c
        .chats
        .get(&host_id)
        .filter(|chat| !chat.title.trim().is_empty())
        .ok_or("Reopen this chat to refresh its details.")?
        .title
        .clone();
    if c.bot_store
        .provider_payments
        .contains_key(&Source::Giveaway(channel))
    {
        return Err("Check the earlier giveaway payment in this chat first.");
    }
    let id = random_i64();
    if id == 0 {
        return Err("Could not create an order identifier.");
    }
    let order = GiveawayOrder {
        account: c
            .session
            .account_key()
            .ok_or("Sign in to review a purchase.")?,
        channel,
        host,
        id,
        quote: InvoiceOffer {
            currency: purchase.offer.currency.clone(),
            amount: purchase.offer.amount,
            test: c.session.env == crangram_mtproto::Environment::Test,
            shipping: false,
        },
        purchase: Arc::new(purchase),
    };
    let invoice = order
        .invoice(c, channel, id)
        .ok_or("The giveaway terms have changed.")?;
    let session = present(c, Arc::new(order), CheckoutStatus::Loading);
    super::request(
        c,
        session,
        &payments::GetPaymentForm {
            invoice,
            theme_params: None,
        },
    );
    Ok(())
}
