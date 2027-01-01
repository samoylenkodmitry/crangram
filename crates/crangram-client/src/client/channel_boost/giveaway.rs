//! Prepaid launches and purchases share scheduling, audience and eligibility rules.
pub(in crate::client) mod shop;
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{
        enums,
        functions::{help, payments, premium},
        types,
    },
};

use super::{PendingRpc, TelegramClient, active, show, tracked_rpc};
use crate::{
    BoostStep, ChatId, GiveawayAccess, GiveawayAction, GiveawayChannel, GiveawayOptions,
    GiveawayPrize, GiveawayReview, GiveawayStep, GiveawayTerms, PrepaidGiveaway, schedule_now,
};

pub(crate) struct Request {
    revision: i64,
    kind: Kind,
}

enum Kind {
    List,
    Limit(PrepaidGiveaway),
    Verify(GiveawayReview),
    Publish(GiveawayReview),
    Config(shop::Selection),
    Prices(shop::Selection, GiveawayOptions),
}

pub(in crate::client) fn allowed(c: &TelegramClient, channel: ChatId) -> bool {
    let ChatId::Channel(id) = channel else {
        return false;
    };
    c.chats
        .get(&id)
        .is_some_and(|chat| chat.can_manage_giveaways)
}

fn request(c: &mut TelegramClient, channel: ChatId, rpc: &impl TlFunction, kind: Kind) {
    let Some(panel) = &c.channel_boost else {
        return;
    };
    let pending = PendingRpc::PrepaidGiveaway(Request {
        revision: panel.revision,
        kind,
    });
    if let Err(reason) = tracked_rpc(&mut c.link, &mut c.pending_rpcs, rpc, pending) {
        show(c, channel, BoostStep::Failed(reason));
    }
}

fn status(c: &mut TelegramClient, channel: ChatId, check: Option<GiveawayReview>) {
    let Some(peer) = c.input_peer_for(channel) else {
        show(
            c,
            channel,
            BoostStep::Failed("Reopen this chat to refresh its details.".into()),
        );
        return;
    };
    let (step, kind) = check.map_or((GiveawayStep::Loading, Kind::List), |review| {
        (GiveawayStep::Starting, Kind::Verify(review))
    });
    show(c, channel, BoostStep::Giveaway(step));
    request(c, channel, &premium::GetBoostsStatus { peer }, kind);
}

pub(super) fn dispatch(c: &mut TelegramClient, revision: i64, action: GiveawayAction) {
    let Some(panel) = active(c, revision) else {
        return;
    };
    let channel = panel.channel;
    if !allowed(c, channel) {
        if panel.manages_giveaways {
            show(
                c,
                channel,
                BoostStep::Failed("Check your channel permissions.".into()),
            );
        }
        return;
    }
    match (&panel.step, action) {
        (BoostStep::Choose(_), GiveawayAction::Open) => status(c, channel, None),
        (BoostStep::Giveaway(GiveawayStep::Choose(_)), GiveawayAction::Prices(category)) => {
            shop::begin(c, channel, shop::Selection::List(category));
        }
        (
            BoostStep::Giveaway(GiveawayStep::Offers(offers, limits)),
            GiveawayAction::PickOffer(index),
        ) => {
            if let Some(offer) = offers.get(index) {
                let step = GiveawayStep::PurchaseSetup(offer.clone(), limits.clone());
                show(c, channel, BoostStep::Giveaway(step));
            }
        }
        (BoostStep::Giveaway(GiveawayStep::PurchaseReview(review)), GiveawayAction::Checkout) => {
            let selection = shop::Selection::Checkout(review.clone());
            shop::begin(c, channel, selection);
        }
        (BoostStep::Giveaway(GiveawayStep::Choose(list)), GiveawayAction::Select(id)) => {
            let Some(prize) = list.iter().copied().find(|p| p.id == id) else {
                return;
            };
            show(c, channel, BoostStep::Giveaway(GiveawayStep::Loading));
            request(
                c,
                channel,
                &help::GetAppConfig { hash: 0 },
                Kind::Limit(prize),
            );
        }
        (
            BoostStep::Giveaway(
                step @ (GiveawayStep::Setup(_, options) | GiveawayStep::PurchaseSetup(_, options)),
            ),
            GiveawayAction::Review(terms),
        ) => {
            let delay = i64::from(terms.until) - schedule_now();
            if !(1..=i64::from(options.period)).contains(&delay) {
                show(
                    c,
                    channel,
                    BoostStep::Failed("Choose a future date within the giveaway period.".into()),
                );
                return;
            }
            if !valid_terms(c, channel, options, &terms) {
                show(
                    c,
                    channel,
                    BoostStep::Failed(
                        "Check the required channels, countries and extra prize.".into(),
                    ),
                );
                return;
            }
            let next = match step {
                GiveawayStep::Setup(prize, _) => GiveawayStep::Review(GiveawayReview {
                    prepaid: *prize,
                    terms,
                }),
                GiveawayStep::PurchaseSetup(offer, _) => {
                    GiveawayStep::PurchaseReview(crate::GiveawayPurchase {
                        offer: offer.clone(),
                        terms,
                    })
                }
                _ => return,
            };
            show(c, channel, BoostStep::Giveaway(next));
        }
        (BoostStep::Giveaway(GiveawayStep::Review(review)), GiveawayAction::Launch) => {
            status(c, channel, Some(review.clone()));
        }
        _ => {}
    }
}

fn list(body: &[u8]) -> Option<Vec<PrepaidGiveaway>> {
    let entries = types::premium::BoostsStatus::from_bytes(body)
        .ok()?
        .prepaid_giveaways
        .unwrap_or_default();
    let mut prizes = Vec::with_capacity(entries.len());
    for entry in entries {
        let (id, quantity, prize) = match entry {
            enums::PrepaidGiveaway::PrepaidGiveaway(p) if p.months > 0 => {
                (p.id, p.quantity, GiveawayPrize::Premium(p.months))
            }
            enums::PrepaidGiveaway::PrepaidStarsGiveaway(p) if p.stars > 0 => {
                (p.id, p.quantity, GiveawayPrize::Stars(p.stars))
            }
            _ => return None,
        };
        if quantity <= 0 || prizes.iter().any(|p: &PrepaidGiveaway| p.id == id) {
            return None;
        }
        prizes.push(PrepaidGiveaway {
            id,
            quantity,
            prize,
        });
    }
    Some(prizes)
}

fn required_channel(c: &TelegramClient, host: ChatId, id: i64) -> Option<GiveawayChannel> {
    let chat = c.chats.get(&id)?;
    if host == ChatId::Channel(id)
        || !chat.is_channel
        || chat.is_monoforum
        || chat.left
        || chat.history_forbidden
        || (!chat.is_broadcast && !chat.is_megagroup)
        || chat.access_hash == 0
        || chat.title.trim().is_empty()
    {
        return None;
    }
    let access = match chat
        .username
        .as_ref()
        .filter(|name| !name.trim().is_empty())
    {
        Some(name) => GiveawayAccess::Public(name.clone()),
        None if chat.is_broadcast => GiveawayAccess::PrivateChannel,
        None => GiveawayAccess::PrivateGroup,
    };
    Some(GiveawayChannel {
        id,
        title: chat.title.clone(),
        access,
    })
}

fn valid_terms(
    c: &TelegramClient,
    host: ChatId,
    options: &GiveawayOptions,
    terms: &GiveawayTerms,
) -> bool {
    let countries = &terms.countries;
    let channels = &terms.channels;
    countries.len() <= options.countries as usize
        && countries.iter().enumerate().all(|(i, code)| {
            !countries[..i].contains(code)
                && crate::COUNTRIES.iter().any(|country| country.iso == code)
        })
        && channels.len() <= options.channel_limit as usize
        && channels.iter().enumerate().all(|(i, ch)| {
            !channels[..i].iter().any(|other| other.id == ch.id)
                && options.channels.contains(ch)
                && required_channel(c, host, ch.id).as_ref() == Some(ch)
        })
        && terms.prize_description.as_deref().is_none_or(|text| {
            !text.is_empty() && text.trim() == text && !text.contains(char::is_control)
        })
}

fn config(body: &[u8]) -> Option<types::JsonObject> {
    let types::help::AppConfig {
        config: enums::JsonValue::JsonObject(object),
        ..
    } = types::help::AppConfig::from_bytes(body).ok()?
    else {
        return None;
    };
    Some(object)
}

fn options(
    c: &TelegramClient,
    host: ChatId,
    object: &types::JsonObject,
) -> Option<GiveawayOptions> {
    let period =
        crate::account_limits::quota(&object.value, "giveaway_period_max").filter(|n| *n > 0)?;
    let countries =
        crate::account_limits::quota(&object.value, "giveaway_countries_max").unwrap_or_default();
    let channel_limit =
        crate::account_limits::quota(&object.value, "giveaway_add_peers_max").unwrap_or_default();
    let mut channels: Vec<_> = c
        .chats
        .keys()
        .filter_map(|&id| required_channel(c, host, id))
        .collect();
    channels.sort_unstable_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));
    Some(GiveawayOptions {
        period,
        countries,
        channel_limit,
        channels,
    })
}

pub(crate) fn failed(c: &mut TelegramClient, req: Request, reason: String) {
    if let Some(panel) = active(c, req.revision) {
        show(c, panel.channel, BoostStep::Failed(reason));
    }
}

pub(crate) fn received(c: &mut TelegramClient, req: Request, body: &[u8], now_ms: u64) {
    // The update belongs to the account even if the owner closed the profile after launch.
    let published = if let Kind::Publish(review) = &req.kind
        && let Ok(updates) = enums::Updates::from_bytes(body)
    {
        let matched = active(c, req.revision)
            .is_some_and(|panel| matches_post(panel.channel, review, &updates));
        super::super::sync::process_updates(c, updates, now_ms);
        matched
    } else {
        false
    };
    let Some(panel) = active(c, req.revision) else {
        return;
    };
    let channel = panel.channel;
    if !allowed(c, channel) {
        show(
            c,
            channel,
            BoostStep::Failed("Check your channel permissions.".into()),
        );
        return;
    }
    let step = match req.kind {
        Kind::Config(selection) => return shop::configured(c, channel, selection, body),
        Kind::Prices(selection, limits) => {
            return shop::priced(c, channel, selection, limits, body);
        }
        Kind::List => list(body).map(GiveawayStep::Choose),
        Kind::Limit(prize) => config(body)
            .and_then(|object| options(c, channel, &object))
            .map(|limits| GiveawayStep::Setup(prize, limits)),
        Kind::Verify(review) => {
            if i64::from(review.terms.until) > schedule_now()
                && list(body).is_some_and(|entries| entries.contains(&review.prepaid))
                && let Some(rpc) = launch(c, channel, &review)
            {
                request(c, channel, &rpc, Kind::Publish(review));
                return;
            }
            show(
                c,
                channel,
                BoostStep::Failed(
                    "The prize, audience or end time changed. Check available giveaways.".into(),
                ),
            );
            return;
        }
        Kind::Publish(_) => {
            if !published {
                show(
                    c,
                    channel,
                    BoostStep::Failed(
                        "Telegram did not confirm the giveaway. Check the chat before retrying."
                            .into(),
                    ),
                );
                return;
            }
            Some(GiveawayStep::Published)
        }
    };
    show(
        c,
        channel,
        step.map_or_else(
            || BoostStep::Failed("Telegram did not return valid giveaway details.".into()),
            BoostStep::Giveaway,
        ),
    );
}

fn launch(
    c: &TelegramClient,
    host: ChatId,
    review: &GiveawayReview,
) -> Option<payments::LaunchPrepaidGiveaway> {
    let purpose = purpose(
        c,
        host,
        review.prepaid.prize,
        review.prepaid.quantity,
        &review.terms,
        super::random_i64(),
        None,
    )?;
    Some(payments::LaunchPrepaidGiveaway {
        peer: c.input_peer_for(host)?,
        giveaway_id: review.prepaid.id,
        purpose,
    })
}

fn purpose(
    c: &TelegramClient,
    host: ChatId,
    prize: GiveawayPrize,
    quantity: i32,
    terms: &GiveawayTerms,
    random_id: i64,
    price: Option<&crate::GiveawayOffer>,
) -> Option<enums::InputStorePaymentPurpose> {
    use enums::InputStorePaymentPurpose as Purpose;
    let boost_peer = c.input_peer_for(host)?;
    let mut peers = Vec::with_capacity(terms.channels.len());
    for chat in &terms.channels {
        if required_channel(c, host, chat.id)?.ne(chat) {
            return None;
        }
        peers.push(c.input_peer_for(ChatId::Channel(chat.id))?);
    }
    let additional_peers = (!peers.is_empty()).then_some(peers);
    let countries_iso2 = (!terms.countries.is_empty()).then(|| terms.countries.clone());
    let prize_description = terms.prize_description.clone();
    // Telegram requires an empty currency and zero amount only for a prepaid launch.
    let (currency, amount) = price
        .map(|p| (p.currency.clone(), p.amount))
        .unwrap_or_default();
    Some(match prize {
        GiveawayPrize::Premium(_) => Purpose::InputStorePaymentPremiumGiveaway(Box::new(
            types::InputStorePaymentPremiumGiveaway {
                only_new_subscribers: terms.new_members_only,
                winners_are_visible: terms.show_winners,
                boost_peer,
                additional_peers,
                countries_iso2,
                prize_description,
                random_id,
                until_date: terms.until,
                currency,
                amount,
            },
        )),
        GiveawayPrize::Stars(stars) => Purpose::InputStorePaymentStarsGiveaway(Box::new(
            types::InputStorePaymentStarsGiveaway {
                only_new_subscribers: terms.new_members_only,
                winners_are_visible: terms.show_winners,
                stars,
                boost_peer,
                additional_peers,
                countries_iso2,
                prize_description,
                random_id,
                until_date: terms.until,
                currency,
                amount,
                users: quantity,
            },
        )),
    })
}

fn matches_post(channel: ChatId, review: &GiveawayReview, updates: &enums::Updates) -> bool {
    let ChatId::Channel(id) = channel else {
        return false;
    };
    let (months, stars) = match review.prepaid.prize {
        GiveawayPrize::Premium(n) => (Some(n), None),
        GiveawayPrize::Stars(n) => (None, Some(n)),
    };
    crate::scheduled::deliveries(channel, updates).any(|(message, receipt)| {
        let enums::Message::Message(msg) = message else {
            return false;
        };
        let Some(enums::MessageMedia::Giveaway(prize)) = &msg.media else {
            return false;
        };
        receipt == crate::scheduled::ScheduleReceipt::Sent
            && prize.channels.first() == Some(&id)
            && prize.channels.len() == 1 + review.terms.channels.len()
            && review
                .terms
                .channels
                .iter()
                .all(|ch| prize.channels[1..].contains(&ch.id))
            && prize.quantity == review.prepaid.quantity
            && prize.months == months
            && prize.stars == stars
            && prize.until_date == review.terms.until
            && prize.only_new_subscribers == review.terms.new_members_only
            && prize.winners_are_visible == review.terms.show_winners
            && prize.prize_description == review.terms.prize_description
            && prize.countries_iso2.as_deref().unwrap_or_default().len()
                == review.terms.countries.len()
            && review.terms.countries.iter().all(|code| {
                prize
                    .countries_iso2
                    .as_ref()
                    .is_some_and(|codes| codes.contains(code))
            })
    })
}
