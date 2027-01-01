//! Quotes come from Telegram. Only the review can request an invoice.
//! https://core.telegram.org/api/giveaways
use crangram_tl::{
    TlReader,
    api::{
        enums,
        functions::{help, payments},
        types,
    },
};

use super::{Kind, options, request, show, valid_terms};
use crate::{
    BoostStep, ChatId, GiveawayCategory, GiveawayOffer, GiveawayOptions, GiveawayPrize,
    GiveawayPurchase, GiveawayStep, TelegramClient, client::checkout, invoice::price, schedule_now,
};

pub(super) enum Selection {
    List(GiveawayCategory),
    Checkout(GiveawayPurchase),
}

impl Selection {
    fn category(&self) -> GiveawayCategory {
        match self {
            Self::List(category) => *category,
            Self::Checkout(order) => match order.offer.prize {
                GiveawayPrize::Premium(_) => GiveawayCategory::Premium,
                GiveawayPrize::Stars(_) => GiveawayCategory::Stars,
            },
        }
    }
}

pub(super) fn begin(c: &mut TelegramClient, channel: ChatId, selection: Selection) {
    match checkout::resume_giveaway(c, channel) {
        Ok(true) => return,
        Ok(false) => {}
        Err(reason) => return show(c, channel, BoostStep::Failed(reason.into())),
    }
    show(c, channel, BoostStep::Giveaway(GiveawayStep::Pricing));
    request(
        c,
        channel,
        &help::GetAppConfig { hash: 0 },
        Kind::Config(selection),
    );
}

fn enabled(object: &types::JsonObject) -> bool {
    object.value.iter().any(|item| {
        item.key == "giveaway_gifts_purchase_available"
            && matches!(&item.value, enums::JsonValue::JsonBool(flag) if flag.value)
    })
}

pub(super) fn configured(
    c: &mut TelegramClient,
    channel: ChatId,
    selection: Selection,
    body: &[u8],
) {
    let Some(limits) = super::config(body)
        .filter(enabled)
        .and_then(|object| options(c, channel, &object))
    else {
        show(
            c,
            channel,
            BoostStep::Failed(
                "Telegram has not enabled giveaway purchases for this account.".into(),
            ),
        );
        return;
    };
    let Some(peer) = c.input_peer_for(channel) else {
        show(
            c,
            channel,
            BoostStep::Failed("Reopen the chat to refresh access.".into()),
        );
        return;
    };
    let category = selection.category();
    let kind = Kind::Prices(selection, limits);
    match category {
        GiveawayCategory::Premium => request(
            c,
            channel,
            &payments::GetPremiumGiftCodeOptions {
                boost_peer: Some(peer),
            },
            kind,
        ),
        GiveawayCategory::Stars => request(c, channel, &payments::GetStarsGiveawayOptions, kind),
    }
}

fn quote(currency: &str, amount: i64) -> Option<String> {
    if currency == "XTR" || amount <= 0 {
        return None;
    }
    price(currency, amount)
}

fn offers(category: GiveawayCategory, body: &[u8]) -> Option<Vec<GiveawayOffer>> {
    let mut reader = TlReader::new(body);
    let mut rows = Vec::new();
    match category {
        GiveawayCategory::Premium => {
            for item in reader.read_vector::<types::PremiumGiftCodeOption>().ok()? {
                if item.users <= 0 || item.months <= 0 {
                    continue;
                }
                let Some(price) = quote(&item.currency, item.amount) else {
                    continue;
                };
                rows.push(GiveawayOffer {
                    prize: GiveawayPrize::Premium(item.months),
                    quantity: item.users,
                    price,
                    currency: item.currency,
                    amount: item.amount,
                    store_product: item.store_product,
                    store_quantity: item.store_quantity,
                    per_user_stars: None,
                    yearly_boosts: None,
                });
            }
        }
        GiveawayCategory::Stars => {
            for item in reader.read_vector::<types::StarsGiveawayOption>().ok()? {
                if item.stars <= 0 || item.yearly_boosts < 0 {
                    continue;
                }
                let Some(price) = quote(&item.currency, item.amount) else {
                    continue;
                };
                for winner in item.winners {
                    if winner.users <= 0
                        || winner.per_user_stars <= 0
                        || winner
                            .per_user_stars
                            .checked_mul(i64::from(winner.users))
                            .is_none_or(|sum| sum > item.stars)
                    {
                        continue;
                    }
                    rows.push(GiveawayOffer {
                        prize: GiveawayPrize::Stars(item.stars),
                        quantity: winner.users,
                        price: price.clone(),
                        currency: item.currency.clone(),
                        amount: item.amount,
                        store_product: item.store_product.clone(),
                        store_quantity: None,
                        per_user_stars: Some(winner.per_user_stars),
                        yearly_boosts: Some(item.yearly_boosts),
                    });
                }
            }
        }
    }
    (reader.remaining() == 0 && !rows.is_empty()).then_some(rows)
}

pub(super) fn priced(
    c: &mut TelegramClient,
    channel: ChatId,
    selection: Selection,
    limits: GiveawayOptions,
    body: &[u8],
) {
    let Some(rows) = offers(selection.category(), body) else {
        show(
            c,
            channel,
            BoostStep::Failed("No supported giveaway prices are available.".into()),
        );
        return;
    };
    let failure = match selection {
        Selection::List(_) => {
            show(
                c,
                channel,
                BoostStep::Giveaway(GiveawayStep::Offers(rows, limits)),
            );
            return;
        }
        Selection::Checkout(order) => {
            let delay = i64::from(order.terms.until) - schedule_now();
            if !rows.contains(&order.offer)
                || !(1..=i64::from(limits.period)).contains(&delay)
                || !valid_terms(c, channel, &limits, &order.terms)
            {
                "The price, audience or end time changed. Review the latest offer."
            } else if let Err(reason) = checkout::start_giveaway(c, channel, order) {
                reason
            } else {
                return;
            }
        }
    };
    show(c, channel, BoostStep::Failed(failure.into()));
}

pub(in crate::client) fn invoice(
    c: &TelegramClient,
    channel: ChatId,
    order: &GiveawayPurchase,
    random_id: i64,
) -> Option<enums::InputInvoice> {
    if !super::allowed(c, channel) || i64::from(order.terms.until) <= schedule_now() {
        return None;
    }
    let item = &order.offer;
    let purpose = super::purpose(
        c,
        channel,
        item.prize,
        item.quantity,
        &order.terms,
        random_id,
        Some(item),
    )?;
    Some(match item.prize {
        GiveawayPrize::Premium(months) => {
            enums::InputInvoice::PremiumGiftCode(types::InputInvoicePremiumGiftCode {
                purpose,
                option: types::PremiumGiftCodeOption {
                    users: item.quantity,
                    months,
                    store_product: item.store_product.clone(),
                    store_quantity: item.store_quantity,
                    currency: item.currency.clone(),
                    amount: item.amount,
                },
            })
        }
        GiveawayPrize::Stars(_) => enums::InputInvoice::Stars(types::InputInvoiceStars { purpose }),
    })
}
