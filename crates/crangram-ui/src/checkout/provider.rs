//! Provider checkout keeps card IDs and authorization data inside the client.
use std::sync::Arc;

use crangram_client::{
    GatewayAction, GatewayPage, OrderQuote, ProviderPayment, SavedCheckout, SavedStep,
    SensitiveText,
};
use cranpose::{
    WebViewEvent, WebViewWithController,
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, TextFieldState, TextObfuscationMode,
        composable, local_uri_handler, remember, rememberMutableStateOf, rememberWebViewController,
    },
};
use cranpose_coroflow::Handle;

use super::{Detail, PriceLines, button};
use crate::{
    list_actions::ActionDialog,
    presentation::ChatViewModel,
    theme::CrangramPalette,
    widgets::{
        Callback, PillButton, PillButtonEnabled, SecureFieldSpec, StyledSecureField,
        glass_modal_modifier,
    },
};

#[composable]
pub(super) fn Entry(
    page: Arc<GatewayPage>,
    session: u64,
    vm: Handle<ChatViewModel>,
    palette: CrangramPalette,
) {
    let cancel = Callback::new(move || vm.get().on_review_saved_payment(session));
    ActionDialog(cancel, move |place| {
        let page = Arc::clone(&page);
        Column(
            glass_modal_modifier(place.fill_max_size().padding(12.0), 20.0, palette).padding(12.0),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
            move || {
                PillButton(
                    "Cancel".into(),
                    palette.surface,
                    palette.accent_text,
                    button("order-gateway-cancel"),
                    move || vm.get().on_review_saved_payment(session),
                );
                Detail(format!("Payment form · {}", page.origin()), palette);
                let controller = rememberWebViewController();
                let source = Arc::clone(&page);
                let script = page.init_script();
                WebViewWithController(
                    page.url(),
                    &controller,
                    script.as_str(),
                    Modifier::empty()
                        .fill_max_width()
                        .weight(1.0)
                        .test_tag("order-gateway"),
                    move |event| {
                        let action = match event {
                            WebViewEvent::Loaded(url) if source.accepts_url(&url) => return,
                            WebViewEvent::Loaded(_) | WebViewEvent::Failed(_) => {
                                GatewayAction::Failed
                            }
                            WebViewEvent::Message(data) => {
                                GatewayAction::Event(SensitiveText::new(data))
                            }
                        };
                        vm.get().on_payment_gateway(session, action);
                    },
                );
            },
        );
    });
}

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
            Detail("Choose a payment method".into(), palette);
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
            for (index, label) in saved.gateways.iter().enumerate() {
                PillButton(
                    label.clone(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag(format!("order-gateway-{index}")),
                    move || {
                        vm.get()
                            .on_payment_gateway(session, GatewayAction::Choose(index))
                    },
                );
            }
            return;
        }
        SavedStep::Entering(_) => return,
        SavedStep::ConfirmNew(index) => {
            let (Some(method), Some(provider)) = (&saved.new_method, saved.gateways.get(index))
            else {
                return;
            };
            Detail(provider.clone(), palette);
            Detail(format!("Payment method · {}", method.as_str()), palette);
            Detail(
                format!(
                    "You authorize one payment of {total} to {}. Telegram will not save this method.",
                    order.seller
                ),
                palette,
            );
            PillButton(
                "Change method".into(),
                palette.surface,
                palette.accent_text,
                button("order-change-method"),
                move || vm.get().on_review_saved_payment(session),
            );
            let action = if order.offer.test {
                "Confirm test payment"
            } else {
                "Pay"
            };
            PillButton(
                format!("{action} · {total}"),
                palette.accent,
                palette.text_on_accent,
                button("order-method-pay"),
                move || vm.get().on_payment_gateway(session, GatewayAction::Pay),
            );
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
