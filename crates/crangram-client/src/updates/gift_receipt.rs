//! Read-only conversation summaries. Never print a slug, wallet or transaction ID.
use crangram_tl::api::{
    enums::{MessageEntity, StarGift},
    types,
};

pub(super) fn premium(label: &str, days: i32) -> String {
    match days {
        1 => format!("{label} · 1 day"),
        n if n > 1 => format!("{label} · {n} days"),
        _ => label.to_owned(),
    }
}

pub(super) fn with_note(mut label: String, note: Option<&types::TextWithEntities>) -> String {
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

pub(super) fn named(label: &str, gift: &StarGift) -> String {
    gift_name(gift).map_or_else(|| label.to_owned(), |name| format!("{label} · {name}"))
}

pub(crate) fn gift_name(gift: &StarGift) -> Option<String> {
    let (title, number) = match gift {
        StarGift::StarGift(gift) => (gift.title.as_deref().unwrap_or_default().trim(), None),
        StarGift::Unique(gift) => (gift.title.trim(), (gift.num > 0).then_some(gift.num)),
    };
    if title.is_empty() {
        return None;
    }
    Some(match number {
        Some(n) => format!("{title} #{n}"),
        None => title.to_owned(),
    })
}

pub(super) fn giveaway(result: &types::MessageActionGiveawayResults) -> String {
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
