//! Telegram sends prices as integer minor units. See scripts/telegram_currencies.py.

use crangram_tl::api::{enums::MessageExtendedMedia, types::MessageMediaInvoice};

use crate::{ChatId, MessageAttachment, PaidAlbum, PaidPreviewItem};

/// Legacy invoice content, separate from the public product photo.
#[derive(Clone, Debug, PartialEq)]
pub enum InvoiceDelivery {
    /// Telegram has provided a public preview only.
    Locked(PaidPreviewItem),
    /// Telegram has provided a non-expiring original for the protected viewer.
    Received(PaidAlbum),
}

impl InvoiceDelivery {
    /// Classify a single server-provided invoice item. Reject unavailable files and expiring media.
    #[must_use]
    pub fn from_extended(chat: ChatId, source: i64, item: &MessageExtendedMedia) -> Option<Self> {
        if let Some(preview) = crate::paid_media::preview_item(item) {
            return Some(Self::Locked(preview));
        }
        PaidAlbum::from_items(chat, source, std::slice::from_ref(item)).map(Self::Received)
    }
}

pub(crate) fn stars_label(amount: u64) -> String {
    let unit = if amount == 1 { "Star" } else { "Stars" };
    format!("{amount} {unit}")
}

pub(crate) fn price(currency: &str, amount: i64) -> Option<String> {
    let amount = u64::try_from(amount).ok()?;
    if currency == "XTR" {
        return Some(stars_label(amount));
    }
    let digits = include_str!("../../../schemas/currency_exponents.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .find(|(code, _)| *code == currency)?
        .1
        .parse::<u32>()
        .ok()?;
    if digits == 0 {
        return Some(format!("{amount} {currency}"));
    }
    let scale = 10_u64.checked_pow(digits)?;
    let whole = amount / scale;
    let fraction = amount % scale;
    Some(format!(
        "{whole}.{fraction:0width$} {currency}",
        width = digits as usize
    ))
}

pub(crate) fn payment(label: &str, currency: &str, amount: i64) -> String {
    match price(currency, amount) {
        Some(total) => format!("{label} · {total}"),
        None => label.to_owned(),
    }
}

pub(crate) fn receipt(invoice: &MessageMediaInvoice) -> Option<i64> {
    invoice.receipt_msg_id.filter(|id| *id > 0).map(i64::from)
}

pub(crate) fn preview(
    chat: ChatId,
    source: i64,
    invoice: &MessageMediaInvoice,
) -> MessageAttachment {
    let paid = receipt(invoice).is_some();
    let badge = match (invoice.test, paid) {
        (true, true) => "TEST RECEIPT",
        (false, true) => "RECEIPT",
        (true, false) => "TEST INVOICE",
        (false, false) => "INVOICE",
    };
    let mut subtitle = price(&invoice.currency, invoice.total_amount)
        .unwrap_or_else(|| "Price unavailable".to_owned());
    if invoice.shipping_address_requested && !paid {
        subtitle.push_str("\nShipping address requested");
    }
    if !invoice.description.is_empty() {
        subtitle.push('\n');
        subtitle.push_str(&invoice.description);
    }
    let photo = invoice
        .photo
        .as_ref()
        .and_then(crate::InvoicePhoto::from_document);
    let delivery = invoice
        .extended_media
        .as_deref()
        .and_then(|item| InvoiceDelivery::from_extended(chat, source, item));
    if photo.is_some() || delivery.is_some() {
        return MessageAttachment::IllustratedInvoice {
            badge: badge.to_owned(),
            title: invoice.title.clone(),
            subtitle,
            photo,
            delivery,
        };
    }
    MessageAttachment::InfoCard {
        badge: badge.to_owned(),
        title: invoice.title.clone(),
        subtitle,
    }
}
