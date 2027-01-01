//! Prepaid giveaways use a single existing entitlement. No checkout is involved.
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
    BoostStep, ChatId, GiveawayAction, GiveawayPrize, GiveawayReview, GiveawayStep,
    PrepaidGiveaway, schedule_now,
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
}

pub(super) fn allowed(c: &TelegramClient, channel: ChatId) -> bool {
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
        (BoostStep::Giveaway(GiveawayStep::Setup(prize, limit)), GiveawayAction::Review(terms)) => {
            let delay = i64::from(terms.until) - schedule_now();
            if !(1..=i64::from(*limit)).contains(&delay) {
                show(
                    c,
                    channel,
                    BoostStep::Failed("Choose a future date within the giveaway period.".into()),
                );
                return;
            }
            let review = GiveawayReview {
                prepaid: *prize,
                terms,
            };
            show(
                c,
                channel,
                BoostStep::Giveaway(GiveawayStep::Review(review)),
            );
        }
        (BoostStep::Giveaway(GiveawayStep::Review(review)), GiveawayAction::Launch) => {
            status(c, channel, Some(*review));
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

fn period(body: &[u8]) -> Option<u32> {
    let types::help::AppConfig {
        config: enums::JsonValue::JsonObject(object),
        ..
    } = types::help::AppConfig::from_bytes(body).ok()?
    else {
        return None;
    };
    crate::account_limits::quota(&object.value, "giveaway_period_max").filter(|n| *n > 0)
}

pub(crate) fn failed(c: &mut TelegramClient, req: Request, reason: String) {
    if let Some(panel) = active(c, req.revision) {
        show(c, panel.channel, BoostStep::Failed(reason));
    }
}

pub(crate) fn received(c: &mut TelegramClient, req: Request, body: &[u8], now_ms: u64) {
    // The update belongs to the account even if the owner closed the profile after launch.
    let published = if let Kind::Publish(review) = req.kind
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
        Kind::List => list(body).map(GiveawayStep::Choose),
        Kind::Limit(prize) => period(body).map(|max| GiveawayStep::Setup(prize, max)),
        Kind::Verify(review) => {
            if i64::from(review.terms.until) > schedule_now()
                && list(body).is_some_and(|entries| entries.contains(&review.prepaid))
                && let Some(peer) = c.input_peer_for(channel)
            {
                let rpc = launch(review, peer);
                request(c, channel, &rpc, Kind::Publish(review));
                return;
            }
            show(
                c,
                channel,
                BoostStep::Failed(
                    "The prize or end time changed. Check available giveaways.".into(),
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

fn launch(review: GiveawayReview, peer: enums::InputPeer) -> payments::LaunchPrepaidGiveaway {
    use enums::InputStorePaymentPurpose as Purpose;
    let terms = review.terms;
    let boost_peer = peer.clone();
    let random_id = super::random_i64();
    // A prepaid launch identifies the existing prize. It carries no currency or new charge.
    let purpose = match review.prepaid.prize {
        GiveawayPrize::Premium(_) => Purpose::InputStorePaymentPremiumGiveaway(Box::new(
            types::InputStorePaymentPremiumGiveaway {
                only_new_subscribers: terms.new_members_only,
                winners_are_visible: terms.show_winners,
                boost_peer,
                additional_peers: None,
                countries_iso2: None,
                prize_description: None,
                random_id,
                until_date: terms.until,
                currency: String::new(),
                amount: 0,
            },
        )),
        GiveawayPrize::Stars(stars) => Purpose::InputStorePaymentStarsGiveaway(Box::new(
            types::InputStorePaymentStarsGiveaway {
                only_new_subscribers: terms.new_members_only,
                winners_are_visible: terms.show_winners,
                stars,
                boost_peer,
                additional_peers: None,
                countries_iso2: None,
                prize_description: None,
                random_id,
                until_date: terms.until,
                currency: String::new(),
                amount: 0,
                users: review.prepaid.quantity,
            },
        )),
    };
    payments::LaunchPrepaidGiveaway {
        peer,
        giveaway_id: review.prepaid.id,
        purpose,
    }
}

fn matches_post(channel: ChatId, review: GiveawayReview, updates: &enums::Updates) -> bool {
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
            && prize.channels == [id]
            && prize.quantity == review.prepaid.quantity
            && prize.months == months
            && prize.stars == stars
            && prize.until_date == review.terms.until
            && prize.only_new_subscribers == review.terms.new_members_only
            && prize.winners_are_visible == review.terms.show_winners
            && prize.countries_iso2.as_ref().is_none_or(Vec::is_empty)
    })
}
