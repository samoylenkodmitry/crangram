//! Read-only conversation summaries. Never print a slug, wallet or transaction ID.
use crangram_tl::api::{
    enums::{MessageAction as Action, MessageEntity, StarGift},
    types,
};

use crate::invoice::payment;

fn premium(label: &str, days: i32) -> String {
    match days {
        1 => format!("{label} · 1 day"),
        n if n > 1 => format!("{label} · {n} days"),
        _ => label.to_owned(),
    }
}

fn with_note(mut label: String, note: Option<&types::TextWithEntities>) -> String {
    // Service dividers render plain text. Never flatten a concealed message into it.
    if let Some(message) = note
        && !message
            .entities
            .iter()
            .any(|span| matches!(span, MessageEntity::Spoiler(_)))
        && !message.text.trim().is_empty()
    {
        label.push('\n');
        label.push_str(message.text.trim());
    }
    label
}

fn named(label: &str, gift: &StarGift) -> String {
    let (title, number) = match gift {
        StarGift::StarGift(gift) => (gift.title.as_deref().unwrap_or_default().trim(), None),
        StarGift::Unique(gift) => (gift.title.trim(), (gift.num > 0).then_some(gift.num)),
    };
    if title.is_empty() {
        return label.to_owned();
    }
    match number {
        Some(n) => format!("{label} · {title} #{n}"),
        None => format!("{label} · {title}"),
    }
}

fn giveaway(result: &types::MessageActionGiveawayResults) -> String {
    let kind = if result.stars {
        "Stars giveaway"
    } else {
        "Premium giveaway"
    };
    let count = result.winners_count.max(0);
    let unit = if count == 1 { "winner" } else { "winners" };
    if result.unclaimed_count > 0 {
        format!(
            "{kind} · {count} {unit} · {} unclaimed",
            result.unclaimed_count
        )
    } else {
        format!("{kind} · {count} {unit}")
    }
}

pub(super) fn describe(action: &Action) -> Option<String> {
    Some(match action {
        Action::GiftPremium(gift) => {
            with_note(premium("Premium gift", gift.days), gift.message.as_ref())
        }
        Action::GiftCode(gift) => {
            let label = if gift.unclaimed {
                "Unclaimed Premium gift"
            } else if gift.via_giveaway {
                "Premium giveaway"
            } else {
                "Premium gift"
            };
            with_note(premium(label, gift.days), gift.message.as_ref())
        }
        Action::GiftStars(gift) => payment("Gift", "XTR", gift.stars),
        Action::PrizeStars(gift) => {
            let label = if gift.unclaimed {
                "Unclaimed prize"
            } else {
                "Giveaway prize"
            };
            payment(label, "XTR", gift.stars)
        }
        Action::GiveawayLaunch(start) => match start.stars {
            Some(stars) => payment("Giveaway started", "XTR", stars),
            None => "Premium giveaway started".into(),
        },
        Action::GiveawayResults(result) => giveaway(result),
        Action::StarGift(event) => {
            let label = if event.refunded {
                "Gift refunded"
            } else if event.converted {
                "Gift converted to Stars"
            } else if event.upgraded {
                "Gift upgraded"
            } else if event.auction_acquired {
                "Auction gift"
            } else {
                "Star gift"
            };
            with_note(named(label, &event.gift), event.message.as_ref())
        }
        Action::StarGiftUnique(event) => {
            let label = if event.refunded {
                "Collectible refunded"
            } else if event.transferred {
                "Collectible transferred"
            } else if event.craft {
                "Collectible crafted"
            } else if event.upgrade {
                "Gift upgraded"
            } else {
                "Collectible gift"
            };
            with_note(named(label, &event.gift), event.message.as_ref())
        }
        Action::StarGiftPurchaseOffer(offer) => {
            let label = if offer.accepted {
                "Gift offer accepted"
            } else if offer.declined {
                "Gift offer declined"
            } else {
                "Gift purchase offer"
            };
            named(label, &offer.gift)
        }
        Action::StarGiftPurchaseOfferDeclined(offer) => {
            let label = if offer.expired {
                "Gift offer expired"
            } else {
                "Gift offer declined"
            };
            named(label, &offer.gift)
        }
        _ => return None,
    })
}
