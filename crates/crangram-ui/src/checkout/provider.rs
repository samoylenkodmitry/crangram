//! Provider checkout keeps card IDs and authorization data inside the client.
use crangram_client::{OrderQuote, ProviderPayment, SavedCheckout, SavedStep, SensitiveText};
use cranpose::prelude::{
    Modifier, TextFieldState, TextObfuscationMode, composable, local_uri_handler, remember,
    rememberMutableStateOf,
};
use cranpose_coroflow::Handle;

use super::{Detail, PriceLines, button};
use crate::{
    presentation::ChatViewModel,
    theme::CrangramPalette,
    widgets::{PillButton, PillButtonEnabled, SecureFieldSpec, StyledSecureField},
};

#[composable]
pub(super) fn PaymentMethod(
    saved: &SavedCheckout,
    session: u64,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
) {
    let order = &saved.order;
    let (Some(provider), Some(total)) = (&order.provider, order.confirmed_total()) else {
        return;
    };
    Detail(format!("{} · {}", order.title, order.seller), palette);
    Detail(format!("Payment provider · {provider}"), palette);
    PriceLines(&order.lines, palette);
    if let OrderQuote::Options {
        choices,
        selected: Some(id),
    } = &order.quote
        && let Some(option) = choices.iter().find(|row| &row.id == id)
    {
        Detail(format!("{} · {}", option.title, option.price), palette);
    }
    Detail(format!("Total · {total}"), palette);
    if let SavedStep::Failed(reason) = saved.step {
        Detail(reason.into(), palette);
    }
    let method = match saved.step {
        SavedStep::Choose | SavedStep::Failed(_) => {
            Detail("Choose a saved payment method".into(), palette);
            for (index, label) in saved.methods.iter().enumerate() {
                PillButton(
                    label.as_str().to_owned(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("order-method-{index}")),
                    move || vm.get().on_select_saved_payment(session, index),
                );
            }
            return;
        }
        SavedStep::Preparing(index) | SavedStep::Authorizing(index) | SavedStep::Confirm(index) => {
            index
        }
    };
    let Some(label) = saved.methods.get(method) else {
        return;
    };
    Detail(format!("Payment method · {}", label.as_str()), palette);
    match saved.step {
        SavedStep::Preparing(_) => Detail("Preparing two-step verification…".into(), palette),
        SavedStep::Authorizing(_) => Detail("Verifying your payment…".into(), palette),
        SavedStep::Confirm(_) => {
            let field = remember(|| TextFieldState::new("")).with(|s| *s);
            let action = if order.offer.test {
                "Confirm test payment"
            } else {
                "Pay"
            };
            Detail(
                format!(
                    "You authorize one payment of {total} to {}. Telegram will check your two-step password.",
                    order.seller
                ),
                palette,
            );
            StyledSecureField(
                field,
                SecureFieldSpec::new("Telegram two-step password", TextObfuscationMode::Hidden),
                button("order-method-password"),
                palette,
            );
            PillButton(
                "Change method".into(),
                palette.surface,
                palette.accent_text,
                button("order-change-method"),
                move || {
                    field.set_text("");
                    vm.get().on_review_saved_payment(session);
                },
            );
            PillButtonEnabled(
                format!("{action} · {total}"),
                palette.accent,
                palette.text_on_accent,
                !field.text().is_empty(),
                button("order-method-pay"),
                move || {
                    let password = SensitiveText::from(field.text());
                    field.set_text("");
                    vm.get().on_confirm_saved_payment(session, password);
                },
            );
        }
        _ => {}
    }
}

#[composable]
pub(super) fn PaymentResult(state: &ProviderPayment, palette: CrangramPalette) {
    let message = match state {
        ProviderPayment::Sending => "Payment submitted. Closing this window will not cancel it.",
        ProviderPayment::Paid => "Telegram confirmed your payment.",
        ProviderPayment::Unconfirmed => {
            "Payment status unknown. Check your receipt or contact the seller before paying again."
        }
        ProviderPayment::Rejected(reason) => *reason,
        ProviderPayment::Verification(check) => {
            let uri = local_uri_handler().current();
            let link = check.clone();
            let failed = rememberMutableStateOf(|| false);
            Detail(
                "Your provider requires verification. Check the receipt after returning.".into(),
                palette,
            );
            PillButton(
                format!("Verify at {}", check.host()),
                palette.accent,
                palette.text_on_accent,
                button("order-provider-verify"),
                move || failed.set(uri.open_uri(link.url()).is_err()),
            );
            if failed.get() {
                Detail("Unable to open the verification page.".into(), palette);
            }
            return;
        }
    };
    Detail(message.into(), palette);
}
