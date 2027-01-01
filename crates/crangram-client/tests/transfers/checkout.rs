//! Interaction tests using the public client and an in-memory Telegram data center.
use crangram_client::{
    CheckoutStatus, ClientCommand, ContactField, InvoiceReview, OrderDetails, OrderQuote,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{messages, payments},
        types,
    },
};

use super::{
    bot_interactions::{sample_bot_user, sample_invoice},
    support::{CHAT, Reply, SignedIn, history},
};

pub(super) fn offer(currency: &str) -> Vec<u8> {
    let invoice = enums::MessageMedia::Invoice(Box::new(types::MessageMediaInvoice {
        title: "Guide".into(),
        description: String::new(),
        currency: currency.into(),
        total_amount: 125,
        receipt_msg_id: None,
        shipping_address_requested: currency != "XTR",
        test: true,
        photo: None,
        start_param: String::new(),
        extended_media: None,
    }));
    let mut history =
        types::messages::Messages::from_bytes(&history(&[(7, invoice)])).expect("history");
    let enums::Message::Message(item) = &mut history.messages[0] else {
        panic!("message")
    };
    item.reply_markup = Some(enums::ReplyMarkup::ReplyInlineMarkup(
        types::ReplyInlineMarkup {
            force_reply: false,
            rows: vec![types::KeyboardInlineButtonRow {
                buttons: vec![types::KeyboardInlineButton {
                    style: None,
                    text: "Buy".into(),
                    r#type: enums::InlineButtonType::Buy(types::InlineButtonTypeBuy),
                }],
            }],
        },
    ));
    history.to_bytes()
}

fn line(label: &str, amount: i64) -> types::LabeledPrice {
    types::LabeledPrice {
        label: label.into(),
        amount,
    }
}

fn form(amount: i64) -> Reply {
    form_with_provider(
        amount,
        sample_bot_user(909, 9009, "Payments", "payments_bot"),
    )
}

fn form_with_provider(amount: i64, provider: enums::User) -> Reply {
    let mut invoice = sample_invoice("USD");
    invoice.prices = vec![line("Book", amount), line("Discount", -25)];
    invoice.email_requested = true;
    invoice.email_to_provider = true;
    invoice.shipping_address_requested = true;
    invoice.flexible = true;
    Reply::Result(
        types::payments::PaymentForm {
            can_save_credentials: true,
            password_missing: false,
            form_id: 87,
            bot_id: 901,
            title: "Guide".into(),
            description: String::new(),
            photo: None,
            invoice,
            provider_id: 909,
            url: "https://example.invalid/private-provider".into(),
            native_provider: None,
            native_params: None,
            additional_methods: None,
            saved_info: Some(types::PaymentRequestedInfo {
                name: Some("Saved recipient".into()),
                email: None,
                phone: None,
                shipping_address: None,
            }),
            saved_credentials: Some(vec![types::PaymentSavedCredentialsCard {
                id: "secret-card".into(),
                title: "Saved card".into(),
            }]),
            users: vec![
                provider,
                sample_bot_user(901, 9001, "Book store", "books_bot"),
            ],
        }
        .to_bytes(),
    )
}

fn shipping(id: &str, cost: i64) -> types::ShippingOption {
    types::ShippingOption {
        id: id.into(),
        title: id.into(),
        prices: vec![line("Shipping", cost)],
    }
}

fn open(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::ReviewInvoice {
        chat: CHAT,
        source: 7,
    });
    app.client.tick();
}

fn ready(app: &SignedIn) -> &InvoiceReview {
    let checkout = app
        .client
        .snapshot_ref()
        .bot_chat
        .checkout
        .as_ref()
        .expect("checkout");
    let CheckoutStatus::Review(order) = &checkout.status else {
        panic!("expected review: {:?}", checkout.status)
    };
    order
}

fn details(country: &str) -> OrderDetails {
    use ContactField::{City, Country, Email, Name, PostalCode, Street};
    [
        (Email, "delivery@example.invalid"),
        (Street, "Test street"),
        (City, "Example"),
        (PostalCode, "12345"),
        (Country, country),
        (Name, "Never requested"),
    ]
    .into_iter()
    .map(|(field, value)| (field, value.to_owned()))
    .collect()
}

fn validate(app: &mut SignedIn, session: u64, country: &str) {
    let command = ClientCommand::CheckOrder {
        session,
        details: details(country),
    };
    assert!(!format!("{command:?}").contains("delivery@example"));
    app.client.dispatch(command);
    app.client.tick();
}

#[test]
fn a_different_or_flagged_account_cannot_name_the_payment_provider() {
    let mut flagged = sample_bot_user(909, 9009, "Payments", "flagged_bot");
    if let enums::User::User(user) = &mut flagged {
        user.scam = true;
    }
    for provider in [
        flagged,
        sample_bot_user(908, 9008, "Other", "unrelated_bot"),
    ] {
        let mut form = Some(form_with_provider(150, provider));
        let mut app = SignedIn::new(move |query| {
            if messages::GetHistory::from_bytes(query).is_ok() {
                return Reply::Result(offer("USD"));
            }
            if payments::GetPaymentForm::from_bytes(query).is_ok() {
                return form.take().expect("one form");
            }
            assert!(payments::ValidateRequestedInfo::from_bytes(query).is_err());
            assert!(payments::SendPaymentForm::from_bytes(query).is_err());
            Reply::Silence
        });
        assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
        open(&mut app);
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .bot_chat
                .checkout
                .as_ref()
                .is_some_and(|v| matches!(v.status, CheckoutStatus::Review(_)))
        }));
        let review = ready(&app);
        assert_eq!(review.seller, "@books_bot");
        assert_eq!(review.provider, None);
        assert_eq!(review.provider_fields, [ContactField::Email]);
    }
}

#[test]
fn a_shipping_quote_is_scoped_to_the_current_invoice_and_consent() {
    let mut forms = [form(151), form(150)].into_iter();
    let mut quotes = [
        Reply::Error(400, "ADDRESS_POSTCODE_INVALID".into()),
        Reply::Result(
            types::payments::ValidatedRequestedInfo {
                id: Some("private".into()),
                shipping_options: Some(vec![shipping("Standard", 0), shipping("Express", 105)]),
            }
            .to_bytes(),
        ),
    ]
    .into_iter();
    let mut app = SignedIn::new(move |query| {
        if messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(offer("USD"));
        }
        if let Ok(req) = payments::GetPaymentForm::from_bytes(query) {
            assert!(matches!(req.invoice,enums::InputInvoice::Message(m) if m.msg_id==7));
            return forms.next().expect("unexpected form request");
        }
        if let Ok(req) = payments::ValidateRequestedInfo::from_bytes(query) {
            assert!(matches!(req.invoice,enums::InputInvoice::Message(m) if m.msg_id==7));
            assert!(!req.save);
            assert_eq!(req.info.email.as_deref(), Some("delivery@example.invalid"));
            assert!(req.info.name.is_none() && req.info.phone.is_none());
            let address = req.info.shipping_address.expect("address");
            assert_eq!(address.country_iso2, "RS");
            assert_eq!(address.street_line1, "Test street");
            return quotes.next().expect("unexpected validation");
        }
        assert!(payments::SendPaymentForm::from_bytes(query).is_err());
        assert!(payments::SendStarsForm::from_bytes(query).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
    app.client.dispatch(ClientCommand::ReviewInvoice {
        chat: CHAT,
        source: 8,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().bot_chat.checkout.is_none());
    open(&mut app);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .bot_chat
            .checkout
            .as_ref()
            .is_some_and(|v| v.status == CheckoutStatus::Unavailable)
    }));
    let first = app
        .client
        .snapshot_ref()
        .bot_chat
        .checkout
        .as_ref()
        .expect("failed session")
        .session;
    open(&mut app);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .bot_chat
            .checkout
            .as_ref()
            .is_some_and(|v| matches!(v.status, CheckoutStatus::Review(_)))
    }));
    let session = app
        .client
        .snapshot_ref()
        .bot_chat
        .checkout
        .as_ref()
        .expect("review")
        .session;
    let review = ready(&app);
    assert_eq!(review.seller, "@books_bot");
    assert_eq!(review.provider.as_deref(), Some("@payments_bot"));
    assert_eq!(review.subtotal, "1.25 USD");
    assert_eq!(review.lines[1].price, "-0.25 USD");
    assert_eq!(review.provider_fields, [ContactField::Email]);
    let public = format!("{review:?}");
    for private in [
        "Saved recipient",
        "private-provider",
        "secret-card",
        "Saved card",
    ] {
        assert!(!public.contains(private));
    }
    validate(&mut app, first, "rs");
    assert_eq!(ready(&app).quote, OrderQuote::Editing);
    validate(&mut app, session, "xyz");
    assert!(matches!(ready(&app).quote, OrderQuote::Failed(_)));
    validate(&mut app, session, "rs");
    assert!(app.tick_until(|c| {
        let view = c.snapshot_ref().bot_chat.checkout.as_ref();
        view.is_some_and(|v|matches!(&v.status,
            CheckoutStatus::Review(r) if r.quote == OrderQuote::Failed("Check your postal code.")
        ))
    }));
    assert!(app.client.snapshot_ref().status_banner.is_none());
    validate(&mut app, session, "rs");
    assert!(app.tick_until(|c| {
        let view = c.snapshot_ref().bot_chat.checkout.as_ref();
        view.is_some_and(|v| {
            matches!(&v.status,
                CheckoutStatus::Review(r) if matches!(r.quote,OrderQuote::Options {..})
            )
        })
    }));
    for id in ["absent", "Express"] {
        app.client.dispatch(ClientCommand::ChooseShipping {
            session,
            id: id.into(),
        });
        app.client.tick();
        let OrderQuote::Options { choices, selected } = &ready(&app).quote else {
            panic!("quotes")
        };
        assert_eq!(choices[0].total, "1.25 USD");
        assert_eq!(choices[1].total, "2.30 USD");
        assert_eq!(selected.as_deref(), (id == "Express").then_some(id));
    }
    app.client.dispatch(ClientCommand::EditOrder(session));
    app.client.tick();
    assert_eq!(ready(&app).quote, OrderQuote::Editing);
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();
    assert!(app.client.snapshot_ref().bot_chat.checkout.is_none());
}

#[test]
fn stars_review_does_not_offer_a_shipping_request_or_submit_a_payment() {
    let mut app = SignedIn::new(|query| {
        if messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(offer("XTR"));
        }
        if payments::GetPaymentForm::from_bytes(query).is_ok() {
            let mut invoice = sample_invoice("XTR");
            invoice.prices = vec![line("Magazine", 125)];
            invoice.recurring = true;
            return Reply::Result(
                types::payments::PaymentFormStars {
                    form_id: 9,
                    bot_id: 901,
                    title: "Issue".into(),
                    description: String::new(),
                    photo: None,
                    invoice,
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        assert!(payments::ValidateRequestedInfo::from_bytes(query).is_err());
        assert!(payments::SendStarsForm::from_bytes(query).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
    open(&mut app);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .bot_chat
            .checkout
            .as_ref()
            .is_some_and(|v| matches!(v.status, CheckoutStatus::Review(_)))
    }));
    assert_eq!(ready(&app).subtotal, "125 Stars");
    assert!(ready(&app).recurring && ready(&app).fields.is_empty());
    let session = app
        .client
        .snapshot_ref()
        .bot_chat
        .checkout
        .as_ref()
        .expect("review")
        .session;
    validate(&mut app, session, "RS");
    app.client
        .dispatch(ClientCommand::ReviewStarPayment(session));
    app.client
        .dispatch(ClientCommand::ConfirmStarPayment(session));
    app.client.tick();
    assert_eq!(ready(&app).quote, OrderQuote::Editing);
    app.client.dispatch(ClientCommand::CloseCheckout(session));
    app.client.tick();
    assert!(app.client.snapshot_ref().bot_chat.checkout.is_none());
}

#[test]
fn deleting_the_invoice_discards_a_late_form_and_blocks_reopening() {
    let mut app = SignedIn::new(|query| {
        if messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(offer("USD"));
        }
        if payments::GetPaymentForm::from_bytes(query).is_ok() {
            let deleted = types::UpdateShort {
                update: enums::Update::DeleteMessages(types::UpdateDeleteMessages {
                    messages: vec![7],
                    pts: 1,
                    pts_count: 1,
                }),
                date: 10,
            };
            let Reply::Result(data) = form(150) else {
                panic!("form")
            };
            return Reply::UpdateAndResult(deleted.to_bytes(), data);
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
    open(&mut app);
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().all(|m| m.id != 7)));
    assert!(app.client.snapshot_ref().bot_chat.checkout.is_none());
    open(&mut app);
    assert!(app.client.snapshot_ref().bot_chat.checkout.is_none());
}

#[test]
fn overflowing_shipping_prices_and_ambiguous_option_ids_can_never_be_selected() {
    let mut invalid = [
        vec![shipping("too large", i64::MAX)],
        vec![shipping("duplicate", 240), shipping("duplicate", 360)],
        vec![],
    ]
    .into_iter();
    let mut app = SignedIn::new(move |query| {
        if messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(offer("USD"));
        }
        if payments::GetPaymentForm::from_bytes(query).is_ok() {
            return form(150);
        }
        if payments::ValidateRequestedInfo::from_bytes(query).is_ok() {
            return Reply::Result(
                types::payments::ValidatedRequestedInfo {
                    id: None,
                    shipping_options: Some(invalid.next().expect("unexpected repeat")),
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().bot_inline_keyboards.is_empty()));
    open(&mut app);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .bot_chat
            .checkout
            .as_ref()
            .is_some_and(|v| matches!(v.status, CheckoutStatus::Review(_)))
    }));
    let session = app
        .client
        .snapshot_ref()
        .bot_chat
        .checkout
        .as_ref()
        .expect("review")
        .session;
    for id in ["too large", "duplicate", "absent"] {
        validate(&mut app, session, "rs");
        assert!(app.tick_until(|c| {
            c.snapshot_ref().bot_chat.checkout.as_ref().is_some_and(|v|
            matches!(&v.status,CheckoutStatus::Review(r) if matches!(r.quote,OrderQuote::Failed(_)))
        )
        }));
        app.client.dispatch(ClientCommand::ChooseShipping {
            session,
            id: id.into(),
        });
        app.client.tick();
        assert!(matches!(ready(&app).quote, OrderQuote::Failed(_)));
    }
}

pub(super) mod stars;
