//! Telegram's hosted payment form. A provider event only proposes a method.
use std::{fmt::Write, sync::Arc};

use crangram_tl::api::{enums, types};
use cranpose_services::fill_random;
use zeroize::Zeroizing;

use super::{
    CheckoutStatus, SavedCheckout, SavedStep, SensitiveText, TelegramClient, active, change, stage,
};
use crate::{GatewayAction, GatewayPage};

#[derive(Clone)]
pub(super) struct Method {
    pub(super) label: String,
    origin: String,
    url: SensitiveText,
}

fn label(raw: &str) -> Option<&str> {
    let text = raw.trim();
    (!text.is_empty()
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        }))
    .then_some(text)
}

pub(super) fn options(form: &types::payments::PaymentForm) -> Vec<Method> {
    let mut methods = Vec::<Method>::new();
    let primary = std::iter::once(("New payment method", form.url.as_str()));
    let alternatives = form
        .additional_methods
        .iter()
        .flatten()
        .filter_map(|method| Some((label(&method.title)?, method.url.as_str())));
    for (title, raw) in primary.chain(alternatives) {
        let Some(link) = super::verification(raw) else {
            continue;
        };
        if methods.iter().any(|m| m.url.as_str() == link.url()) {
            continue;
        }
        let Ok(url) = url::Url::parse(link.url()) else {
            continue;
        };
        let origin = url.origin().ascii_serialization();
        methods.push(Method {
            label: format!("{title} · {origin}"),
            origin,
            url: link.url,
        });
    }
    methods
}

fn entry(method: &Method) -> Option<GatewayPage> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    fill_random(&mut bytes[..]).ok()?;
    let mut prefix = String::with_capacity(bytes.len() * 2 + 1);
    for byte in bytes.iter() {
        write!(prefix, "{byte:02x}").ok()?;
    }
    prefix.push(':');
    Some(GatewayPage {
        url: method.url.clone(),
        origin: method.origin.clone(),
        prefix: SensitiveText::new(prefix),
    })
}

fn selection(c: &mut TelegramClient) -> Option<&mut SavedCheckout> {
    let view = c.bot_store.checkout.as_mut()?;
    let CheckoutStatus::Saved(saved) = &mut view.status else {
        return None;
    };
    Some(Arc::make_mut(saved))
}

fn retire(c: &mut TelegramClient) {
    if let Some(view) = selection(c) {
        view.page = None;
        view.new_method = None;
    }
    if let Some(form) = &mut c.bot_store.saved_form {
        form.token = None;
    }
    change(
        c,
        SavedStep::Failed("The provider form could not finish. Choose a method again."),
    );
}

fn response(raw: &str) -> Option<(SensitiveText, SensitiveText)> {
    let mut response = serde_json::from_str::<serde_json::Value>(raw).ok()?;
    let title = SensitiveText::from(label(response.get("title")?.as_str()?)?);
    let credentials = response.get_mut("credentials")?;
    if credentials.as_object()?.is_empty() {
        return None;
    }
    let token = SensitiveText::new(serde_json::to_string(credentials).ok()?);
    Some((title, token))
}

pub(in crate::client) fn action(c: &mut TelegramClient, session: u64, action: GatewayAction) {
    let Some((form, _)) = active(c, session) else {
        return;
    };
    match (stage(c, session), action) {
        (Some(SavedStep::Choose | SavedStep::Failed(_)), GatewayAction::Choose(index)) => {
            let Some(method) = form.gateways.get(index) else {
                return;
            };
            let Some(page) = entry(method) else {
                return retire(c);
            };
            let Some(view) = selection(c) else { return };
            view.page = Some(Arc::new(page));
            change(c, SavedStep::Entering(index));
        }
        (Some(SavedStep::Entering(index)), GatewayAction::Event(message)) => {
            let Some(view) = selection(c) else { return };
            let Some(page) = &view.page else { return };
            let Some(raw) = message.as_str().strip_prefix(page.prefix.as_str()) else {
                return;
            };
            let Some((title, token)) = response(raw) else {
                return retire(c);
            };
            view.page = None;
            view.new_method = Some(title);
            let Some(form) = &mut c.bot_store.saved_form else {
                return;
            };
            form.token = Some(token);
            change(c, SavedStep::ConfirmNew(index));
        }
        (Some(SavedStep::Entering(_)), GatewayAction::Failed) => retire(c),
        (Some(SavedStep::ConfirmNew(index)), GatewayAction::Pay) if index < form.gateways.len() => {
            let Some(token) = c.bot_store.saved_form.as_mut().and_then(|f| f.token.take()) else {
                return;
            };
            let credentials = types::InputPaymentCredentials {
                save: false,
                data: types::DataJson {
                    data: token.as_str().to_owned(),
                },
            };
            super::submit(
                c,
                session,
                enums::InputPaymentCredentials::InputPaymentCredentials(credentials),
            );
        }
        _ => {}
    }
}
