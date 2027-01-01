//! User-initiated invoice review. Delivery fields belong to one dialog session.
mod provider;
use crangram_client::{
    ChatId, Checkout, CheckoutStatus, ContactField, InvoiceReview, OrderQuote, PriceLine,
};
use cranpose::{
    prelude::{
        KeyboardOptions, KeyboardType, Modifier, Text, TextFieldState, composable, key, remember,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    payment_receipt::InvoiceDialog,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, InputFieldSpec, PillButton, StyledTextField},
};

#[composable]
pub(crate) fn ReviewDialog(chat: ChatId, vm: Handle<ChatViewModel>, palette: CrangramPalette) {
    let bots = vm.get().bot_chat().collectAsStateWithLifecycle();
    let Some(view) = bots.read(|state| state.checkout.as_ref().filter(|v| v.chat == chat).cloned())
    else {
        return;
    };
    let session = view.session;
    key((session, view.chat, view.source), move || {
        if let CheckoutStatus::Saved(saved) = &view.status
            && let Some(page) = &saved.page
        {
            provider::Entry(std::sync::Arc::clone(page), session, vm, palette);
            return;
        }
        let order = view.clone();
        InvoiceDialog(
            "invoice-review",
            palette,
            Callback::new(move || vm.get().on_close_checkout(session)),
            move || ReviewContent(&order, vm, palette),
        );
    });
}

#[composable]
fn ReviewContent(view: &Checkout, vm: Handle<ChatViewModel>, palette: CrangramPalette) {
    let session = view.session;
    let source = view.source;
    let test = matches!(
        &view.status,
        CheckoutStatus::InterruptedGiveaway { test: true, .. }
    ) || matches!(&view.status,CheckoutStatus::Review(order) | CheckoutStatus::SavedReview(order) | CheckoutStatus::StarsReview(order) | CheckoutStatus::ConfirmStars(order) if order.offer.test)
        || matches!(&view.status,CheckoutStatus::Saved(saved) if saved.order.offer.test);
    Text(
        if test { "Test order" } else { "Review order" },
        Modifier::empty(),
        text_style(18.0, FontWeight::BOLD, palette.text_primary),
    );
    match &view.status {
        CheckoutStatus::Loading => Detail("Loading invoice…".into(), palette),
        CheckoutStatus::Unavailable => {
            Detail(
                "The invoice is unavailable or its price has changed.".into(),
                palette,
            );
            PillButton(
                "Retry".into(),
                palette.surface,
                palette.accent_text,
                button("order-retry"),
                move || vm.get().on_review_invoice(source),
            );
        }
        CheckoutStatus::StarsReview(order) | CheckoutStatus::ConfirmStars(order) => {
            let confirm = matches!(view.status, CheckoutStatus::ConfirmStars(_));
            Detail(order.title.clone(), palette);
            Detail(format!("Seller · {}", order.seller), palette);
            PriceLines(&order.lines, palette);
            Detail(format!("Total · {}", order.subtotal), palette);
            if confirm {
                let prefix = if test { "Confirm test payment" } else { "Pay" };
                Detail(
                    format!("{} will receive {}.", order.seller, order.subtotal),
                    palette,
                );
                PillButton(
                    "Cancel".into(),
                    palette.surface_elevated,
                    palette.accent_text,
                    button("stars-cancel"),
                    move || vm.get().on_close_checkout(session),
                );
                PillButton(
                    format!("{prefix} · {}", order.subtotal),
                    palette.accent,
                    palette.text_on_accent,
                    button("stars-confirm"),
                    move || vm.get().on_confirm_star_payment(session),
                );
                return;
            }
            PillButton(
                "Review payment".into(),
                palette.accent,
                palette.text_on_accent,
                button("stars-review"),
                move || vm.get().on_review_star_payment(session),
            );
        }
        CheckoutStatus::Saved(saved) => provider::PaymentMethod(saved, session, vm, palette),
        CheckoutStatus::Provider(result) => provider::PaymentResult(result, palette),
        CheckoutStatus::Giveaway(order, result) => {
            Detail("Giveaway payment".into(), palette);
            crate::channel_boost_dialog::PurchaseDetails(order, palette);
            provider::PaymentResult(result, palette);
            if matches!(
                result,
                crangram_client::ProviderPayment::Unconfirmed
                    | crangram_client::ProviderPayment::Verification(_)
            ) {
                PaymentReminder(session, source, vm, palette);
            }
        }
        CheckoutStatus::InterruptedGiveaway {
            prize,
            winners,
            until,
            total,
            ..
        } => {
            Detail("Previous giveaway payment".into(), palette);
            Detail(
                crate::channel_boost_dialog::giveaway_label(*prize, *winners),
                palette,
            );
            Detail(format!("Total · {total}"), palette);
            Detail(
                format!(
                    "Scheduled end · {}",
                    crate::schedule_picker::delivery_label(*until)
                ),
                palette,
            );
            Detail("CranGram has no confirmed result for this order. Check your receipt or contact the provider before placing a new order.".into(), palette);
            PaymentReminder(session, source, vm, palette);
        }
        CheckoutStatus::Payment(state) => {
            let message = payment_message(*state);
            Detail(message.into(), palette);
        }
        CheckoutStatus::Review(order) | CheckoutStatus::SavedReview(order) => {
            let saved = matches!(&view.status, CheckoutStatus::SavedReview(_));
            Detail(format!("{} · {}", order.title, order.seller), palette);
            if let Some(provider) = &order.provider {
                Detail(format!("Payment provider · {provider}"), palette);
            }
            if order.recurring {
                Detail("Recurring payment".into(), palette);
            }
            PriceLines(&order.lines, palette);
            let label = if order.flexible { "Subtotal" } else { "Total" };
            Detail(format!("{label} · {}", order.subtotal), palette);
            if !order.fields.is_empty() {
                Delivery(order, session, vm, palette);
            }
            if saved && order.confirmed_total().is_some() {
                PillButton(
                    "Choose payment method".into(),
                    palette.accent,
                    palette.text_on_accent,
                    button("order-choose-method"),
                    move || vm.get().on_review_saved_payment(session),
                );
            } else if !saved {
                Detail("Review only. Payment is unavailable.".into(), palette);
            }
        }
    }
    PillButton(
        "Close".into(),
        palette.surface,
        palette.accent_text,
        button("order-close"),
        move || vm.get().on_close_checkout(session),
    );
}

#[composable]
fn PaymentReminder(session: u64, order: i64, vm: Handle<ChatViewModel>, palette: CrangramPalette) {
    let checked = rememberMutableStateOf(|| false);
    if checked.get() {
        Detail("Clearing this reminder lets you place a new order. It does not cancel or repeat the payment.".into(), palette);
        PillButton(
            "Keep reminder".into(),
            palette.surface_elevated,
            palette.accent_text,
            button("giveaway-reminder-keep"),
            move || checked.set(false),
        );
        PillButton(
            "Clear local reminder".into(),
            palette.surface,
            palette.accent_text,
            button("giveaway-reminder-clear"),
            move || vm.get().on_acknowledge_giveaway_payment(session, order),
        );
    } else {
        PillButton(
            "I checked the payment status".into(),
            palette.surface_elevated,
            palette.accent_text,
            button("giveaway-reminder-review"),
            move || checked.set(true),
        );
    }
}

fn button(tag: &'static str) -> Modifier {
    Modifier::empty().fill_max_width().test_tag(tag)
}

#[composable]
pub(crate) fn Detail(label: String, palette: CrangramPalette) {
    Text(
        label,
        Modifier::empty(),
        text_style(15.0, FontWeight::NORMAL, palette.text_primary),
    );
}

#[composable]
fn PriceLines(lines: &[PriceLine], palette: CrangramPalette) {
    for line in lines {
        Detail(format!("{} · {}", line.label, line.price), palette);
    }
}

fn field_spec(field: ContactField) -> (&'static str, KeyboardType) {
    match field {
        ContactField::Name => ("Full name", KeyboardType::Text),
        ContactField::Email => ("Email", KeyboardType::Email),
        ContactField::Phone => ("Phone", KeyboardType::Phone),
        ContactField::Street => ("Street address", KeyboardType::Text),
        ContactField::Unit => ("Apartment or unit (optional)", KeyboardType::Text),
        ContactField::City => ("City", KeyboardType::Text),
        ContactField::Region => ("State or region", KeyboardType::Text),
        ContactField::Country => ("Country code (two letters)", KeyboardType::Text),
        ContactField::PostalCode => ("Postal code", KeyboardType::Text),
    }
}

#[composable]
fn Delivery(
    order: &InvoiceReview,
    session: u64,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
) {
    let inputs = remember(|| {
        order
            .fields
            .iter()
            .map(|field| (*field, TextFieldState::new("")))
            .collect::<Vec<_>>()
    });
    let confirming = rememberMutableStateOf(|| false);
    match &order.quote {
        OrderQuote::Editing | OrderQuote::Failed(_) => {
            if let OrderQuote::Failed(message) = order.quote {
                Text(
                    message,
                    button("order-error"),
                    text_style(14.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }
            let review = confirming.get();
            let fields = inputs.with(Clone::clone);
            for (field, state) in fields {
                let (label, keyboard_type) = field_spec(field);
                if review {
                    let value = state.text();
                    if !value.trim().is_empty() {
                        Detail(format!("{label} · {value}"), palette);
                    }
                } else {
                    StyledTextField(
                        state,
                        InputFieldSpec::single_line(label).with_keyboard(KeyboardOptions {
                            keyboard_type,
                            auto_correct: false,
                            ..KeyboardOptions::default()
                        }),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag(format!("order-field-{field:?}")),
                        palette,
                    );
                }
            }
            if review {
                Detail(
                    format!(
                        "Telegram will validate these details for {}. The seller can receive delivery information. CranGram will not save it.",
                        order.seller
                    ),
                    palette,
                );
                for field in &order.provider_fields {
                    Detail(
                        format!(
                            "{} may receive your {}.",
                            order.provider.as_deref().unwrap_or("The payment provider"),
                            field_spec(*field).0.to_lowercase()
                        ),
                        palette,
                    );
                }
                PillButton(
                    "Send details for validation".into(),
                    palette.accent,
                    palette.text_primary,
                    button("order-validate"),
                    move || {
                        let details = inputs.with(|fields| {
                            fields
                                .iter()
                                .map(|(key, state)| (*key, state.text()))
                                .collect()
                        });
                        confirming.set(false);
                        vm.get().on_check_order(session, details);
                    },
                );
                PillButton(
                    "Edit details".into(),
                    palette.surface,
                    palette.accent_text,
                    button("order-edit"),
                    move || confirming.set(false),
                );
            } else {
                PillButton(
                    "Review details".into(),
                    palette.surface,
                    palette.accent_text,
                    button("order-review-details"),
                    move || confirming.set(true),
                );
            }
            return;
        }
        OrderQuote::Checking => Detail("Checking order details…".into(), palette),
        OrderQuote::Validated => Detail("Order details accepted".into(), palette),
        OrderQuote::Options { choices, selected } => {
            Detail("Choose delivery".into(), palette);
            for choice in choices {
                let id = choice.id.clone();
                let chosen = selected.as_ref() == Some(&id);
                let label = format!("{} · {}", choice.title, choice.price);
                PillButton(
                    label,
                    if chosen {
                        palette.accent
                    } else {
                        palette.surface
                    },
                    palette.text_primary,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("shipping-{id}")),
                    move || vm.get().on_choose_shipping(session, id.clone()),
                );
                if chosen {
                    PriceLines(&choice.lines, palette);
                    Detail(format!("Total · {}", choice.total), palette);
                }
            }
        }
    }
    PillButton(
        "Edit details".into(),
        palette.surface,
        palette.accent_text,
        button("order-edit"),
        move || vm.get().on_edit_order(session),
    );
}

pub(crate) fn payment_message(state: crangram_client::StarPayment) -> &'static str {
    use crangram_client::StarPayment;
    match state {
        StarPayment::Sending => "Payment submitted. Closing this window will not cancel it.",
        StarPayment::Paid => "Telegram confirmed your payment.",
        StarPayment::RefreshRequired => {
            "This invoice changed or expired. Reopen it to review the current price."
        }
        StarPayment::LowBalance => "You do not have enough Stars. Check your balance in Settings.",
        StarPayment::Offline => "The payment did not start. Reconnect and reopen this invoice.",
        StarPayment::Unconfirmed => {
            "Payment status unknown. Check your Stars history before trying again."
        }
    }
}
