//! Telegram sends prices as integer minor units. See scripts/telegram_currencies.py.

use crangram_tl::api::types::MessageMediaInvoice;

use crate::MessageAttachment;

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

pub(crate) fn preview(invoice: &MessageMediaInvoice) -> MessageAttachment {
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
    MessageAttachment::InfoCard {
        badge: badge.to_owned(),
        title: invoice.title.clone(),
        subtitle,
    }
}
