//! Translate only the public parts of a form. Saved details never enter a snapshot.
use crangram_tl::{
    TlDeserialize,
    api::{enums, types},
};

use crate::{
    ContactField, InvoiceOffer, InvoiceReview, OrderDetails, OrderQuote, PriceLine, ShippingChoice,
    invoice::price,
};

fn prices(currency: &str, rows: Vec<types::LabeledPrice>) -> Option<(Vec<PriceLine>, i64)> {
    let mut total = 0_i64;
    let mut lines = Vec::with_capacity(rows.len());
    for row in rows {
        total = total.checked_add(row.amount)?;
        let amount = price(currency, row.amount.checked_abs()?)?;
        let price = if row.amount < 0 {
            format!("-{amount}")
        } else {
            amount
        };
        lines.push(PriceLine {
            label: row.label,
            price,
        });
    }
    Some((lines, total))
}

fn contacts(invoice: &types::Invoice) -> (Vec<ContactField>, Vec<ContactField>) {
    use ContactField::{City, Country, Email, Name, Phone, PostalCode, Region, Street, Unit};
    let mut fields = Vec::new();
    let mut provider = Vec::new();
    for (required, shared, field) in [
        (invoice.name_requested, false, Name),
        (invoice.phone_requested, invoice.phone_to_provider, Phone),
        (invoice.email_requested, invoice.email_to_provider, Email),
    ] {
        if required {
            fields.push(field);
            if shared {
                provider.push(field);
            }
        }
    }
    if invoice.shipping_address_requested {
        fields.extend([Street, Unit, City, Region, Country, PostalCode]);
    }
    (fields, provider)
}

fn single_charge(invoice: &types::Invoice) -> bool {
    !invoice.recurring
        && invoice.subscription_period.is_none()
        && invoice.terms_url.is_none()
        && invoice.max_tip_amount.is_none()
        && invoice.suggested_tip_amounts.is_none()
        && !invoice.email_to_provider
        && !invoice.phone_to_provider
}

pub(in crate::client) fn gift_form(
    body: &[u8],
    expected: i64,
    env: crangram_mtproto::Environment,
) -> Option<i64> {
    let form = types::payments::PaymentFormStarGift::from_bytes(body).ok()?;
    let invoice = form.invoice;
    if form.form_id == 0
        || invoice.currency != "XTR"
        || invoice.test != (env == crangram_mtproto::Environment::Test)
        || invoice.flexible
        || !single_charge(&invoice)
        || !contacts(&invoice).0.is_empty()
        || invoice.prices.iter().any(|line| line.amount < 0)
    {
        return None;
    }
    let (_, total) = prices(&invoice.currency, invoice.prices)?;
    (total == expected && total > 0).then_some(form.form_id)
}

fn bot_name(users: &[enums::User], id: i64) -> Option<String> {
    if id <= 0 {
        return None;
    }
    users.iter().find_map(|user| {
        let enums::User::User(u) = user else {
            return None;
        };
        if u.id != id || !u.bot || u.deleted || u.fake || u.scam {
            return None;
        }
        u.username
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| format!("@{s}"))
            .or_else(|| {
                u.first_name
                    .as_ref()
                    .filter(|s| !s.trim().is_empty())
                    .cloned()
            })
    })
}

pub(super) fn form(
    bytes: &[u8],
    offer: &InvoiceOffer,
    post: Option<super::Publisher<'_>>,
    account: Option<i64>,
) -> Option<(InvoiceReview, Option<i64>, Option<super::provider::Form>)> {
    use enums::payments::PaymentForm;
    let mut saved = None;
    let (invoice, title, bot, users, provider_id, mut form_id) =
        match PaymentForm::from_bytes(bytes).ok()? {
            PaymentForm::PaymentForm(mut f) if f.invoice.currency != "XTR" => {
                saved = account.and_then(|account| super::provider::Form::new(&mut f, account));
                (
                    f.invoice,
                    f.title,
                    f.bot_id,
                    f.users,
                    Some(f.provider_id),
                    None,
                )
            }
            PaymentForm::Stars(f) if f.invoice.currency == "XTR" => {
                (f.invoice, f.title, f.bot_id, f.users, None, Some(f.form_id))
            }
            _ => return None,
        };
    let channel = match post {
        Some(super::Publisher::Channel(name)) => Some(name),
        Some(super::Publisher::Bot(id)) if id != bot => return None,
        _ => None,
    };
    if (bot <= 0 && channel.is_none())
        || invoice.currency != offer.currency
        || invoice.test != offer.test
        || invoice.shipping_address_requested != offer.shipping
        || (invoice.flexible && !offer.shipping)
    {
        return None;
    }
    let one_time = single_charge(&invoice);
    let (fields, provider_fields) = contacts(&invoice);
    let (lines, total) = prices(&invoice.currency, invoice.prices)?;
    if total != offer.amount || total <= 0 {
        return None;
    }
    let seller = bot_name(&users, bot);
    let provider = provider_id.and_then(|id| bot_name(&users, id));
    let seller = channel.map(str::to_owned).or(seller);
    let title = if post.is_some() && title.trim().is_empty() {
        "Paid media".into()
    } else {
        title
    };
    // A user must know the recipient before sharing delivery information.
    if seller.is_none() && !fields.is_empty() {
        return None;
    }
    let recurring = invoice.recurring || invoice.subscription_period.is_some();
    if seller.is_none()
        || provider.is_none()
        || title.trim().is_empty()
        || recurring
        || invoice.terms_url.is_some()
        || (invoice.email_to_provider && !invoice.email_requested)
        || (invoice.phone_to_provider && !invoice.phone_requested)
    {
        saved = None;
    }
    // Other checkout types require additional consent or provider support.
    if form_id == Some(0)
        || seller.is_none()
        || title.trim().is_empty()
        || !fields.is_empty()
        || !one_time
    {
        form_id = None;
    }
    // A protected post has no order fields. Never collect details for an unrelated form.
    if post.is_some() && form_id.is_none() {
        return None;
    }
    Some((
        InvoiceReview {
            offer: offer.clone(),
            title,
            seller: seller.unwrap_or_else(|| format!("Bot {bot}")),
            provider,
            lines,
            subtotal: price(&offer.currency, total)?,
            fields,
            provider_fields,
            recurring,
            flexible: invoice.flexible,
            has_saved_methods: saved.is_some(),
            quote: OrderQuote::Editing,
        },
        form_id,
        saved,
    ))
}

pub(super) fn delivery(
    bytes: &[u8],
    review: &InvoiceReview,
) -> Option<(OrderQuote, Option<String>)> {
    let reply = types::payments::ValidatedRequestedInfo::from_bytes(bytes).ok()?;
    let id = reply.id.filter(|s| !s.trim().is_empty());
    if !review.flexible {
        return Some((OrderQuote::Validated, id));
    }
    let methods = reply.shipping_options.filter(|s| !s.is_empty())?;
    let mut choices = Vec::with_capacity(methods.len());
    let currency = &review.offer.currency;
    for method in methods {
        if method.id.trim().is_empty()
            || method.title.trim().is_empty()
            || choices
                .iter()
                .any(|item: &ShippingChoice| item.id == method.id)
        {
            return None;
        }
        let (lines, amount) = prices(currency, method.prices)?;
        let total = review.offer.amount.checked_add(amount)?;
        if total <= 0 {
            return None;
        }
        choices.push(ShippingChoice {
            id: method.id,
            title: method.title,
            lines,
            price: price(currency, amount)?,
            total: price(currency, total)?,
        });
    }
    Some((
        OrderQuote::Options {
            choices,
            selected: None,
        },
        id,
    ))
}

pub(super) fn order(
    review: &InvoiceReview,
    details: OrderDetails,
) -> Result<types::PaymentRequestedInfo, &'static str> {
    use ContactField::{City, Country, Email, Name, Phone, PostalCode, Region, Street, Unit};
    let mut submitted = details.0;
    for field in &review.fields {
        if !matches!(field, Unit | Region | PostalCode)
            && !submitted
                .iter()
                .any(|(k, v)| k == field && !v.trim().is_empty())
        {
            return Err("Complete the required fields.");
        }
    }
    let mut value = |field| {
        let index = submitted.iter().position(|(k, _)| *k == field)?;
        let (_, v) = submitted.swap_remove(index);
        Some(v.trim().to_owned())
    };
    let shipping_address = if review.offer.shipping {
        let country = value(Country).unwrap_or_default().to_ascii_uppercase();
        if country.len() != 2 || !country.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err("Use a two-letter country code.");
        }
        Some(types::PostAddress {
            street_line1: value(Street).unwrap_or_default(),
            street_line2: value(Unit).unwrap_or_default(),
            city: value(City).unwrap_or_default(),
            state: value(Region).unwrap_or_default(),
            country_iso2: country,
            post_code: value(PostalCode).unwrap_or_default(),
        })
    } else {
        None
    };
    let mut requested = |field| {
        review
            .fields
            .contains(&field)
            .then(|| value(field))
            .flatten()
    };
    Ok(types::PaymentRequestedInfo {
        name: requested(Name),
        email: requested(Email),
        phone: requested(Phone),
        shipping_address,
    })
}
