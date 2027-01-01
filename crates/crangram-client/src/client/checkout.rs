//! Invoice review, voluntary order validation and explicit one-time Stars checkout.
mod giveaway;
pub(crate) use giveaway::GiveawayOrder;
pub(super) use giveaway::{
    acknowledge as acknowledge_giveaway, begin as start_giveaway, resume as resume_giveaway,
};
pub(super) mod provider;
mod review;
pub(super) use review::gift_form;
pub(super) mod stars;

use std::sync::Arc;

use crangram_tl::api::{enums, functions::payments, types};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{
    ChatId, Checkout, CheckoutStatus, DirtySlices, InlineButtonAction, InvoiceOffer, InvoiceReview,
    OrderDetails, OrderQuote,
};

enum Source<'a> {
    Bot(&'a InvoiceOffer),
    Giveaway(&'a GiveawayOrder),
    Post(InvoiceOffer, Publisher<'a>),
}

#[derive(Clone, Copy)]
enum Publisher<'a> {
    Bot(i64),
    Channel(&'a str),
}

impl Source<'_> {
    fn terms(&self) -> &InvoiceOffer {
        match self {
            Self::Bot(offer) => offer,
            Self::Giveaway(order) => &order.quote,
            Self::Post(offer, _) => offer,
        }
    }
}

fn unchanged(c: &TelegramClient, view: &Checkout, order: &InvoiceReview) -> bool {
    let Some(source) = offer(c, view.chat, view.source) else {
        return false;
    };
    if let Source::Post(_, Publisher::Channel(name)) = &source
        && order.seller != *name
    {
        return false;
    }
    source.terms() == &order.offer
}

fn offer(c: &TelegramClient, chat: ChatId, source: i64) -> Option<Source<'_>> {
    if let Some(order) = &c.bot_store.giveaway_order
        && order.matches(chat, source)
    {
        return order.current(c).then_some(Source::Giveaway(order));
    }
    if c.active_chat != Some(chat) || chat.is_secret() || source <= 0 {
        return None;
    }
    let key = chat.stable_key();
    let message = c.messages.get(&key)?.iter().find(|m| m.id == source)?;
    if let Some(crate::MessageAttachment::PaidPreview { stars, items, .. }) = &message.attachment {
        if *stars <= 0
            || items.is_empty()
            || !message.protected
            || message.outgoing
            || (message.forwarded_from.is_some() && message.forwarded_from_chat.is_none())
            || c.message_media_ids.get(&(key, source)) != Some(&super::MediaObjectId::PaidPreview)
        {
            return None;
        }
        let publisher = match message.forwarded_from_chat.unwrap_or(chat) {
            ChatId::User(id) => Publisher::Bot(id),
            ChatId::Channel(id) => {
                let channel = c.chats.get(&id).filter(|r| {
                    r.is_broadcast
                        && !r.is_megagroup
                        && !r.history_forbidden
                        && !r.title.trim().is_empty()
                })?;
                Publisher::Channel(&channel.title)
            }
            _ => return None,
        };
        return Some(Source::Post(
            InvoiceOffer {
                currency: "XTR".into(),
                amount: *stars,
                test: c.session.env == crangram_mtproto::Environment::Test,
                shipping: false,
            },
            publisher,
        ));
    }
    c.bot_store
        .inline_keyboards
        .get(&(key, source))?
        .rows
        .iter()
        .flatten()
        .find_map(|b| match &b.action {
            InlineButtonAction::ReviewInvoice(value) => Some(Source::Bot(value)),
            _ => None,
        })
}

fn input(c: &TelegramClient, chat: ChatId, source: i64) -> Option<enums::InputInvoice> {
    if let Some(order) = &c.bot_store.giveaway_order {
        return order.invoice(c, chat, source);
    }
    Some(enums::InputInvoice::Message(types::InputInvoiceMessage {
        peer: c.input_peer_for(chat)?,
        msg_id: i32::try_from(source).ok()?,
    }))
}

fn next(c: &mut TelegramClient) -> u64 {
    c.bot_store.checkout_seq = c.bot_store.checkout_seq.wrapping_add(1);
    c.bot_store.checkout_seq
}

fn request(c: &mut TelegramClient, seq: u64, rpc: &impl crangram_tl::TlFunction) {
    c.mark_dirty_slices(DirtySlices::MESSAGES);
    if !c.link.is_ready()
        || tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            rpc,
            PendingRpc::Checkout(seq),
        )
        .is_err()
    {
        failed(c, seq, "OFFLINE");
    }
}

pub(super) fn open(c: &mut TelegramClient, chat: ChatId, source: i64) {
    if offer(c, chat, source).is_none()
        || c.bot_store.checkout.as_ref().is_some_and(|v| {
            v.chat == chat && v.source == source && v.status != CheckoutStatus::Unavailable
        })
    {
        return;
    }
    super::payment_receipt::close(c);
    c.bot_store.giveaway_order = None;
    c.bot_store.stars_form = None;
    c.bot_store.saved_form = None;
    let session = next(c);
    if let Some(payment) = c
        .bot_store
        .provider_payments
        .get(&provider::Source::Message(chat, source))
    {
        c.bot_store.checkout = Some(Checkout {
            chat,
            source,
            session,
            status: CheckoutStatus::Provider(payment.state.clone()),
        });
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if let Some(&(_, result)) = c.bot_store.star_payments.get(&(chat, source)) {
        c.bot_store.checkout = Some(Checkout {
            chat,
            source,
            session,
            status: CheckoutStatus::Payment(result),
        });
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    c.bot_store.checkout = Some(Checkout {
        chat,
        source,
        session,
        status: CheckoutStatus::Loading,
    });
    let Some(invoice) = input(c, chat, source) else {
        return failed(c, session, "OFFLINE");
    };
    request(
        c,
        session,
        &payments::GetPaymentForm {
            invoice,
            theme_params: None,
        },
    );
}

pub(super) fn dismiss(c: &mut TelegramClient) {
    c.bot_store.giveaway_order = None;
    c.bot_store.saved_form = None;
    c.bot_store.stars_form = None;
    if c.bot_store.checkout.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn close(c: &mut TelegramClient, session: u64) {
    if c.bot_store
        .checkout
        .as_ref()
        .is_some_and(|v| v.session == session)
    {
        dismiss(c);
    }
}

// Another device may already have bought the item during review.
pub(super) fn revealed(c: &mut TelegramClient, chat: ChatId, source: i64) {
    if c.bot_store.giveaway_order.is_none()
        && c.bot_store
            .checkout
            .as_ref()
            .is_some_and(|view| view.chat == chat && view.source == source)
    {
        dismiss(c);
    }
}

pub(super) fn deleted(c: &mut TelegramClient, channel: Option<i64>, removed: impl Fn(i64) -> bool) {
    let Some(v) = c.bot_store.checkout.as_ref() else {
        return;
    };
    let chat = match v.chat {
        ChatId::Channel(id) => Some(id),
        _ => None,
    };
    if c.bot_store.giveaway_order.is_none() && channel == chat && removed(v.source) {
        dismiss(c);
    }
}

fn review_mut(c: &mut TelegramClient, session: u64) -> Option<&mut InvoiceReview> {
    let view = c.bot_store.checkout.as_mut()?;
    if view.session != session || Some(view.chat) != c.active_chat {
        return None;
    }
    match &mut view.status {
        CheckoutStatus::Review(order) | CheckoutStatus::SavedReview(order) => {
            Some(Arc::make_mut(order))
        }
        _ => None,
    }
}

pub(super) fn validate(c: &mut TelegramClient, session: u64, details: OrderDetails) {
    let Some(view) = c
        .bot_store
        .checkout
        .as_ref()
        .filter(|v| v.session == session)
    else {
        return;
    };
    let (CheckoutStatus::Review(order) | CheckoutStatus::SavedReview(order)) = &view.status else {
        return;
    };
    if order.fields.is_empty()
        || !matches!(order.quote, OrderQuote::Editing | OrderQuote::Failed(_))
    {
        return;
    }
    if offer(c, view.chat, view.source).as_ref().map(Source::terms) != Some(&order.offer) {
        return dismiss(c);
    }
    let Some(invoice) = input(c, view.chat, view.source) else {
        return dismiss(c);
    };
    let result = review::order(order, details);
    let Some(review) = review_mut(c, session) else {
        return;
    };
    match result {
        Ok(info) => {
            review.quote = OrderQuote::Checking;
            let seq = next(c);
            request(
                c,
                seq,
                &payments::ValidateRequestedInfo {
                    save: false,
                    invoice,
                    info,
                },
            );
        }
        Err(reason) => {
            review.quote = OrderQuote::Failed(reason);
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
    }
}

pub(super) fn select(c: &mut TelegramClient, session: u64, id: String) {
    if let Some(review) = review_mut(c, session)
        && let OrderQuote::Options { choices, selected } = &mut review.quote
        && choices.iter().any(|choice| choice.id == id)
    {
        *selected = Some(id);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn edit(c: &mut TelegramClient, session: u64) {
    if let Some(review) = review_mut(c, session) {
        review.quote = OrderQuote::Editing;
        if let Some(form) = &mut c.bot_store.saved_form {
            form.info_id = None;
        }
        next(c);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn receive(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if c.bot_store.checkout_seq != seq {
        return;
    }
    let Some(view) = c.bot_store.checkout.as_ref() else {
        return;
    };
    let Some(offer) = offer(c, view.chat, view.source) else {
        return dismiss(c);
    };
    match &view.status {
        CheckoutStatus::Loading => {
            let post = match &offer {
                Source::Bot(_) | Source::Giveaway(_) => None,
                Source::Post(_, publisher) => Some(*publisher),
            };
            let form = review::form(body, offer.terms(), post, c.session.user_id);
            let (status, form_id, saved) = if let Source::Giveaway(order) = &offer {
                order.review(form)
            } else {
                match form {
                    Some((review, Some(id), _)) => (
                        CheckoutStatus::StarsReview(Arc::new(review)),
                        Some(id),
                        None,
                    ),
                    Some((review, None, Some(form))) => (
                        CheckoutStatus::SavedReview(Arc::new(review)),
                        None,
                        Some(form),
                    ),
                    Some((review, None, None)) => {
                        (CheckoutStatus::Review(Arc::new(review)), None, None)
                    }
                    None => (CheckoutStatus::Unavailable, None, None),
                }
            };
            c.bot_store.saved_form = saved;
            c.bot_store.stars_form = form_id;
            if let Some(view) = c.bot_store.checkout.as_mut() {
                view.status = status;
            }
        }
        CheckoutStatus::Review(order) | CheckoutStatus::SavedReview(order)
            if order.quote == OrderQuote::Checking && &order.offer == offer.terms() =>
        {
            let session = view.session;
            let (result, id) = review::delivery(body, order)
                .filter(|(_, id)| c.bot_store.saved_form.is_none() || id.is_some())
                .unwrap_or((
                    OrderQuote::Failed(
                        "Delivery options unavailable. Check your address or retry.",
                    ),
                    None,
                ));
            if let Some(form) = &mut c.bot_store.saved_form {
                form.info_id = id.map(crate::SensitiveText::from);
            }
            if let Some(review) = review_mut(c, session) {
                review.quote = result;
            }
        }
        _ => return,
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn failed(c: &mut TelegramClient, seq: u64, error: &str) {
    if c.bot_store.checkout_seq != seq {
        return;
    }
    let Some(view) = c.bot_store.checkout.as_mut() else {
        return;
    };
    match &mut view.status {
        CheckoutStatus::Loading if c.bot_store.giveaway_order.is_some() => {
            view.status = giveaway::unavailable();
        }
        CheckoutStatus::Loading => view.status = CheckoutStatus::Unavailable,
        CheckoutStatus::Review(order) | CheckoutStatus::SavedReview(order)
            if order.quote == OrderQuote::Checking =>
        {
            let message = match error {
                "SHIPPING_NOT_AVAILABLE" => "The seller cannot deliver to this address.",
                "ADDRESS_POSTCODE_INVALID" => "Check your postal code.",
                "ADDRESS_COUNTRY_INVALID" => "Check your country code.",
                "REQ_INFO_EMAIL_INVALID" => "Check your email address.",
                "REQ_INFO_PHONE_INVALID" => "Check your phone number.",
                "OFFLINE" => "Reconnect to check your details.",
                _ => "Check your order details and retry.",
            };
            Arc::make_mut(order).quote = OrderQuote::Failed(message);
        }
        _ => return,
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}
