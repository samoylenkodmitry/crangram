//! Headless UI tests for bot inline keyboards, callback alert dismissal, Start Bot bar,
//! `/` command picker, custom reply keyboard, and `@bot` inline query results (`B01`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    BotCallbackFeedback, BotCommandItem, BotMenuAction, ClientCommand, InlineBotResultItem,
    InlineButtonAction, InlineKeyboardButton, InlineSwitchPmPrompt, MessageInlineKeyboard,
    ReplyKeyboardButton, ReplyKeyboardButtonKind, ReplyKeyboardState,
};
use support::{CHAT, conversation, render};

#[test]
fn inline_keyboard_callbacks_buy_guard_and_alert_dialog_work() {
    let mut snap = conversation();
    snap.bot_inline_keyboards.push((
        1,
        MessageInlineKeyboard {
            rows: vec![vec![
                InlineKeyboardButton {
                    text: "Refresh".into(),
                    action: InlineButtonAction::Callback {
                        data: b"refresh:1".to_vec(),
                        requires_password: false,
                    },
                },
                InlineKeyboardButton {
                    text: "Checkout".into(),
                    action: InlineButtonAction::Buy,
                },
            ]],
        },
    ));

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap.clone(), move |cmd| record.borrow_mut().push(cmd));

    // Inline callback button dispatches InvokeInlineCallback.
    robot.find_by_tag("inline-btn-1-0-0").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::InvokeInlineCallback {
            chat,
            message_id: 1,
            data,
            is_game: false,
        } if *chat == CHAT && data == b"refresh:1"
    )));

    // Buy button shows honest notice and never authorizes payment.
    let before = sent.borrow().len();
    robot.find_by_tag("inline-btn-1-0-1").click();
    assert_eq!(sent.borrow().len(), before);
    robot.find_by_tag("inline-kb-notice-1").assert_exists();
}

#[test]
fn bot_callback_alert_modal_displays_and_dispatches_dismiss() {
    let mut snap = conversation();
    snap.bot_chat.callback_feedback = Some(BotCallbackFeedback {
        chat: CHAT,
        message_id: 1,
        message: Some("Done from bot".into()),
        alert: true,
        url: None,
    });
    let sent_alert = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record_alert = Rc::clone(&sent_alert);
    let mut alert_robot = render(snap, move |cmd| record_alert.borrow_mut().push(cmd));
    alert_robot
        .find_by_tag("bot-callback-alert")
        .assert_exists();
    alert_robot.find_by_tag("bot-callback-dismiss").click();
    assert!(
        sent_alert
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::DismissBotCallbackFeedback))
    );
}

#[test]
fn bot_start_commands_reply_keyboard_and_inline_results_dispatch_commands() {
    let mut snap = conversation();
    snap.active_messages.clear();
    snap.bot_chat.is_bot_chat = true;
    snap.bot_chat.description = Some("Welcome to Helper Bot".into());
    snap.bot_chat.commands = vec![BotCommandItem {
        command: "help".into(),
        description: "Show usage".into(),
    }];
    snap.bot_chat.menu_button = BotMenuAction::WebApp {
        text: "Portal".into(),
        url: "https://example.org".into(),
    };
    snap.bot_chat.reply_keyboard = Some(ReplyKeyboardState {
        chat: CHAT,
        message_id: 10,
        rows: vec![vec![
            ReplyKeyboardButton {
                text: "Yes".into(),
                kind: ReplyKeyboardButtonKind::Text,
            },
            ReplyKeyboardButton {
                text: "Share Phone".into(),
                kind: ReplyKeyboardButtonKind::RequestPhone,
            },
        ]],
        single_use: true,
        persistent: false,
        placeholder: Some("Choose".into()),
    });
    snap.bot_chat.inline_query.bot_username = "wiki".into();
    snap.bot_chat.inline_query.bot_user_id = Some(950);
    snap.bot_chat.inline_query.query = "rust".into();
    snap.bot_chat.inline_query.query_id = Some(555);
    snap.bot_chat.inline_query.next_offset = Some("p2".into());
    snap.bot_chat.inline_query.switch_pm = Some(InlineSwitchPmPrompt {
        text: "Setup Wiki".into(),
        start_param: "setup".into(),
    });
    snap.bot_chat.inline_query.results = vec![InlineBotResultItem {
        id: "r1".into(),
        result_type: "article".into(),
        title: "Rust".into(),
        description: Some("Systems language".into()),
    }];

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));

    // 1. Start Bot button dispatches StartBot.
    robot.find_by_tag("bot-start-btn").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::StartBot { chat, .. } if *chat == CHAT
    )));

    // 2. Commands drawer sends /help.
    robot.find_by_tag("bot-commands-toggle").click();
    robot.find_by_tag("bot-cmd-help").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SendText { chat, text, .. } if *chat == CHAT && text == "/help"
    )));

    // 3. Inline results switch_pm & send result dispatch StartBot and SendInlineBotResult.
    robot.find_by_tag("inline-bot-switch-pm").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::StartBot { bot_user_id: 950, start_param, .. } if start_param == "setup"
    )));
    robot.find_by_tag("inline-result-r1").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SendInlineBotResult {
            chat,
            query_id: 555,
            result_id,
            ..
        } if *chat == CHAT && result_id == "r1"
    )));

    // 4. Reply keyboard text button sends message and dismisses single_use keyboard; phone button guards consent.
    robot.find_by_tag("bot-reply-btn-0-1").click();
    robot.find_by_tag("bot-reply-kb-notice").assert_exists();
    robot.find_by_tag("bot-reply-btn-0-0").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SendText { chat, text, .. } if *chat == CHAT && text == "Yes"
    )));
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::DismissReplyKeyboard { chat } if *chat == CHAT
    )));
}

#[test]
fn a_product_photo_and_a_locked_preview_never_open_checkout() {
    use crangram_client::{InvoicePhoto, MessageAttachment, PaidPreviewItem};
    use crangram_tl::api::{enums, types};
    let mut snap = conversation();
    let doc = enums::WebDocument::WebDocument(Box::new(types::WebDocument {
        url: "https://seller.invalid/picture".into(),
        access_hash: 3,
        size: 90,
        mime_type: "image/jpeg".into(),
        attributes: vec![],
    }));
    snap.active_messages[0].attachment = Some(MessageAttachment::IllustratedInvoice {
        badge: "INVOICE".into(),
        title: "Photo guide".into(),
        subtitle: "3.45 USD".into(),
        photo: InvoicePhoto::from_document(&doc),
        delivery: Some(crangram_client::InvoiceDelivery::Locked(PaidPreviewItem {
            description: "Video · 1:05".into(),
            thumbnail: None,
        })),
    });
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_text("3.45 USD").assert_exists();
    robot.find_by_text("LOCKED").assert_exists();
    robot.find_by_text("Video · 1:05").assert_exists();
    robot.find_by_text("View product photo").assert_exists();
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("invoice-photo-load-1").click());
    assert!(matches!(
        sent.borrow().as_slice(),
        [ClientCommand::LoadInvoicePhoto {
            chat: CHAT,
            source: 1
        }]
    ));
}

#[test]
fn a_paid_invoice_requests_only_its_existing_receipt_without_dispatching_a_purchase() {
    let mut snap = conversation();
    snap.active_messages[0].attachment = Some(crangram_client::MessageAttachment::InfoCard {
        badge: "TEST RECEIPT".into(),
        title: "Notebook".into(),
        subtitle: "1.45 USD".into(),
    });
    snap.bot_inline_keyboards.push((
        1,
        MessageInlineKeyboard {
            rows: vec![vec![InlineKeyboardButton {
                text: "Receipt".into(),
                action: InlineButtonAction::Receipt(13),
            }]],
        },
    ));
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_text("TEST RECEIPT").assert_exists();
    robot.find_by_text("1.45 USD").assert_exists();
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("inline-btn-1-0-0").click());
    assert!(matches!(
        sent.borrow().as_slice(),
        [ClientCommand::OpenPaymentReceipt {
            chat: CHAT,
            source: 1
        }]
    ));
}

#[test]
fn the_receipt_dialog_identifies_a_test_payment_and_can_show_the_original_message() {
    use crangram_client::{PaymentReceipt, ReceiptDetails, ReceiptStatus};
    let mut snap = conversation();
    snap.bot_chat.receipt = Some(PaymentReceipt {
        chat: CHAT,
        source: 1,
        message_id: 13,
        status: ReceiptStatus::Ready(ReceiptDetails {
            seller: None,
            title: "Notebook".into(),
            date: 1_700_000_000,
            test: true,
            total: "1.45 USD".into(),
            shipping: Some("Parcel locker".into()),
            tip: Some("0.15 USD".into()),
            transaction_id: None,
        }),
    });
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_text("Test receipt").assert_exists();
    assert!(!robot.find_by_tag("receipt-seller").exists());
    robot.find_by_text("Tip · 0.15 USD").assert_exists();
    robot
        .find_by_text("Shipping · Parcel locker")
        .assert_exists();
    robot.find_by_text("Total · 1.45 USD").assert_exists();
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("receipt-message").click());
    assert!(matches!(
        sent.borrow().as_slice(),
        [
            ClientCommand::ClosePaymentReceipt,
            ClientCommand::JumpToMessage {
                chat: CHAT,
                message_id: 13
            }
        ]
    ));
}

#[test]
fn a_failed_receipt_can_retry_only_its_original_invoice() {
    let mut snap = conversation();
    snap.bot_chat.receipt = Some(crangram_client::PaymentReceipt {
        chat: CHAT,
        source: 1,
        message_id: 13,
        status: crangram_client::ReceiptStatus::Unavailable,
    });
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot
        .find_by_text("Receipt details unavailable")
        .assert_exists();
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("receipt-retry").click());
    assert!(matches!(
        sent.borrow().as_slice(),
        [ClientCommand::OpenPaymentReceipt {
            chat: CHAT,
            source: 1
        }]
    ));
}

#[test]
fn payment_help_opens_the_merchant_chat_without_sending_a_command_or_replacing_a_draft() {
    use crangram_client::{ChatId, PaymentReceipt, ReceiptDetails, ReceiptSeller, ReceiptStatus};
    for (transaction, command, total) in [
        (Some("existing"), "/paysupport", "10 Stars"),
        (None, "/support", "1.45 USD"),
    ] {
        let mut snap = conversation();
        snap.bot_chat.receipt = Some(PaymentReceipt {
            chat: CHAT,
            source: 1,
            message_id: 13,
            status: ReceiptStatus::Ready(ReceiptDetails {
                seller: Some(ReceiptSeller {
                    bot_id: 901,
                    name: "Journal Bot".into(),
                }),
                title: "Journal".into(),
                date: 1_700_000_000,
                test: false,
                total: total.into(),
                shipping: None,
                tip: None,
                transaction_id: transaction.map(str::to_owned),
            }),
        });
        let sent = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&sent);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
        robot
            .find_by_text(&format!("send {command} to Journal Bot"))
            .assert_exists();
        sent.borrow_mut().clear();
        assert!(robot.find_by_tag("receipt-seller").click());
        assert!(matches!(
            sent.borrow().as_slice(),
            [
                ClientCommand::ClosePaymentReceipt,
                ClientCommand::OpenChat(Some(ChatId::User(901)))
            ]
        ));
    }
}

fn review_order(quote: crangram_client::OrderQuote) -> crangram_client::Checkout {
    use crangram_client::{
        Checkout, CheckoutStatus, ContactField, InvoiceOffer, InvoiceReview, PriceLine,
    };
    Checkout {
        session: 54,
        chat: CHAT,
        source: 1,
        status: CheckoutStatus::Review(std::sync::Arc::new(InvoiceReview {
            offer: InvoiceOffer {
                test: true,
                currency: "USD".into(),
                amount: 125,
                shipping: true,
            },
            title: "Book".into(),
            seller: "@books_bot".into(),
            provider: Some("@payments_bot".into()),
            lines: vec![
                PriceLine {
                    label: "Guide".into(),
                    price: "1.50 USD".into(),
                },
                PriceLine {
                    label: "Discount".into(),
                    price: "-0.25 USD".into(),
                },
            ],
            subtotal: "1.25 USD".into(),
            recurring: false,
            fields: vec![ContactField::Email],
            provider_fields: vec![ContactField::Email],
            flexible: true,
            quote,
        })),
    }
}

#[test]
fn an_unpaid_invoice_opens_review_and_retry_cannot_invoke_a_callback() {
    use crangram_client::{CheckoutStatus, InvoiceOffer, OrderQuote};
    let mut snap = conversation();
    snap.bot_inline_keyboards.push((
        1,
        MessageInlineKeyboard {
            rows: vec![vec![InlineKeyboardButton {
                text: "Review order".into(),
                action: InlineButtonAction::ReviewInvoice(InvoiceOffer {
                    test: true,
                    currency: "USD".into(),
                    amount: 125,
                    shipping: true,
                }),
            }]],
        },
    ));
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let actions = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("inline-btn-1-0-0").click());
    assert!(matches!(
        sent.borrow().as_slice(),
        [ClientCommand::ReviewInvoice {
            chat: CHAT,
            source: 1
        }]
    ));
    let mut view = review_order(OrderQuote::Editing);
    view.status = CheckoutStatus::Unavailable;
    snap.bot_chat.checkout = Some(view);
    updates.set(snap);
    robot.wait_for_motion();
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("order-retry").click());
    assert!(matches!(
        sent.borrow().as_slice(),
        [ClientCommand::ReviewInvoice {
            chat: CHAT,
            source: 1
        }]
    ));
}

#[test]
fn an_unidentified_provider_keeps_the_email_warning_without_naming_the_seller_as_provider() {
    use crangram_client::{CheckoutStatus, OrderQuote};
    let mut view = review_order(OrderQuote::Editing);
    let CheckoutStatus::Review(order) = &mut view.status else {
        panic!("order")
    };
    std::sync::Arc::make_mut(order).provider = None;
    let mut snap = conversation();
    snap.bot_chat.checkout = Some(view);
    let mut robot = render(snap, |_| {});
    assert!(!robot.find_by_text("Payment provider · @books_bot").exists());
    assert!(robot.find_by_tag("order-field-Email").click());
    assert!(robot.shell_mut().on_paste("delivery@example.invalid"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("order-review-details").click());
    robot.wait_for_motion();
    robot
        .find_by_text("The payment provider may receive your email")
        .assert_exists();
    assert!(
        !robot
            .find_by_text("@books_bot may receive your email")
            .exists()
    );
}

#[test]
fn delivery_details_stay_local_until_the_buyer_confirms_the_recipient() {
    use crangram_client::OrderQuote;
    let mut snap = conversation();
    snap.bot_chat.checkout = Some(review_order(OrderQuote::Editing));
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_text("Test order").assert_exists();
    robot.find_by_text("Discount · -0.25 USD").assert_exists();
    robot.find_by_text("Subtotal · 1.25 USD").assert_exists();
    robot
        .find_by_text("Payment provider · @payments_bot")
        .assert_exists();
    assert!(!robot.find_by_tag("order-field-Name").exists());
    assert!(!robot.find_by_tag("order-validate").exists());
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("order-field-Email").click());
    assert!(robot.shell_mut().on_paste("delivery@example.invalid"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("order-review-details").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Email · delivery@example.invalid")
        .assert_exists();
    robot.find_by_text("for @books_bot").assert_exists();
    robot
        .find_by_text("@payments_bot may receive your email")
        .assert_exists();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::CheckOrder { .. }))
    );
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("order-validate").click());
    assert!(matches!(
        sent.borrow().as_slice(),
        [ClientCommand::CheckOrder { session: 54, .. }]
    ));
}

#[test]
fn the_shipping_total_follows_the_selected_quote_and_edit_invalidates_it() {
    use crangram_client::{OrderQuote, ShippingChoice};
    let choices = |selected| {
        review_order(OrderQuote::Options {
            choices: vec![ShippingChoice {
                id: "ex".into(),
                title: "Express".into(),
                lines: vec![],
                price: "1.05 USD".into(),
                total: "2.30 USD".into(),
            }],
            selected,
        })
    };
    let mut snap = conversation();
    snap.bot_chat.checkout = Some(choices(None));
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let actions = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    assert!(!robot.find_by_text("2.30 USD").exists());
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("shipping-ex").click());
    assert!(
        matches!(sent.borrow().as_slice(),[ClientCommand::ChooseShipping{session:54,id}] if id=="ex")
    );
    snap.bot_chat.checkout = Some(choices(Some("ex".into())));
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_text("Total · 2.30 USD").assert_exists();
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("order-edit").click());
    assert!(matches!(
        sent.borrow().as_slice(),
        [ClientCommand::EditOrder(54)]
    ));
    snap.bot_chat.checkout = Some(review_order(OrderQuote::Editing));
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_text("2.30 USD").exists());
    assert!(robot.find_by_tag("order-close").click());
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::CloseCheckout(54)))
    );
}

#[test]
fn a_retry_keeps_the_entered_email_but_a_new_invoice_never_inherits_it() {
    use crangram_client::OrderQuote;
    let mut snap = conversation();
    snap.bot_chat.checkout = Some(review_order(OrderQuote::Editing));
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let actions = crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    assert!(robot.find_by_tag("order-field-Email").click());
    assert!(robot.shell_mut().on_paste("private@example.invalid"));
    robot.wait_for_motion();
    for quote in [
        OrderQuote::Checking,
        OrderQuote::Failed("Check your email address."),
    ] {
        snap.bot_chat.checkout = Some(review_order(quote));
        updates.set(snap.clone());
        robot.wait_for_motion();
    }
    robot.find_by_tag("order-error").assert_exists();
    assert!(robot.find_by_tag("order-review-details").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Email · private@example.invalid")
        .assert_exists();
    let mut fresh = review_order(OrderQuote::Editing);
    fresh.session += 1;
    fresh.source += 1;
    snap.bot_chat.checkout = Some(fresh);
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("order-validate").exists());
    assert!(robot.find_by_tag("order-review-details").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_text("private@example.invalid").exists());
}

#[test]
fn the_complete_shipping_form_scrolls_to_the_review_action() {
    use crangram_client::{CheckoutStatus, ContactField, OrderQuote};
    let mut view = review_order(OrderQuote::Editing);
    let CheckoutStatus::Review(offer) = &mut view.status else {
        panic!("order")
    };
    let offer = std::sync::Arc::make_mut(offer);
    offer.fields = vec![
        ContactField::Name,
        ContactField::Phone,
        ContactField::Email,
        ContactField::Street,
        ContactField::Unit,
        ContactField::City,
        ContactField::Region,
        ContactField::Country,
        ContactField::PostalCode,
    ];
    let mut snap = conversation();
    snap.bot_chat.checkout = Some(view);
    let mut robot = render(snap, |cmd| {
        assert!(!matches!(cmd, ClientCommand::CheckOrder { .. }));
    });
    let dialog = robot.find_by_tag("invoice-review").bounds().expect("sheet");
    let target = robot
        .find_by_tag("order-review-details")
        .center()
        .expect("review");
    let center = dialog.y + dialog.height / 2.0;
    if target.y > dialog.y + dialog.height {
        robot.mouse_move(target.x, center);
        robot.shell_mut().pointer_scrolled(0.0, center - target.y);
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag("order-review-details").click());
    robot.wait_for_motion();
    robot.find_by_tag("order-validate").assert_exists();
}

#[test]
fn private_contact_restrictions_retry_and_restore_the_same_draft() {
    use crangram_client::ContactPolicy;
    let mut snap = conversation();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let actions = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("preserve this text"));
    robot.wait_for_motion();
    for (policy, notice) in [
        (ContactPolicy::Checking, "Checking message permissions…"),
        (
            ContactPolicy::Unavailable,
            "Could not check message permissions.",
        ),
        (ContactPolicy::Stars(17), "17 Stars per message."),
        (ContactPolicy::Stars(1), "1 Star per message."),
        (
            ContactPolicy::Premium,
            "Telegram Premium is required to message this person.",
        ),
    ] {
        snap.active_contact_policy = policy;
        updates.set(snap.clone());
        robot.wait_for_motion();
        robot.find_by_text(notice).assert_exists();
        assert!(!robot.find_by_tag("composer").exists());
        if policy == ContactPolicy::Checking {
            assert!(!robot.find_by_tag("contact-policy-retry").exists());
        } else {
            sent.borrow_mut().clear();
            assert!(robot.find_by_tag("contact-policy-retry").click());
            assert!(matches!(
                sent.borrow().as_slice(),
                [ClientCommand::RefreshContactPolicy(CHAT)]
            ));
        }
    }
    snap.active_contact_policy = ContactPolicy::Exempt;
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("contact-policy").exists());
    robot.find_by_tag("composer").assert_exists();
    robot.find_by_text("preserve this text").assert_exists();
}

#[test]
fn a_star_gift_renders_as_a_receipt_instead_of_a_payment_prompt() {
    use std::collections::HashMap;

    use crangram_client::updates::{extract_chat_message, message_preview};
    use crangram_tl::api::{enums, types};
    let mut snapshot = conversation();
    let date = snapshot.active_messages.last().expect("conversation").date;
    let wire = enums::Message::Service(Box::new(types::MessageService {
        out: false,
        mentioned: false,
        media_unread: false,
        reactions_are_possible: false,
        silent: false,
        post: false,
        legacy: false,
        id: 801,
        from_id: None,
        peer_id: enums::Peer::User(types::PeerUser { user_id: 1 }),
        saved_peer_id: None,
        reply_to: None,
        date,
        action: enums::MessageAction::GiftStars(Box::new(types::MessageActionGiftStars {
            currency: "USD".into(),
            amount: 199,
            stars: 25,
            crypto_currency: None,
            crypto_amount: None,
            transaction_id: Some("private-reference".into()),
        })),
        reactions: None,
        ttl_period: None,
    }));
    let received =
        extract_chat_message(&wire, &HashMap::new(), &HashMap::new(), date).expect("gift");
    assert_eq!(received.chat, CHAT);
    assert!(received.message.is_service && received.message.protected);
    assert_eq!(message_preview(&received.message), "Gift · 25 Stars");
    snapshot.active_messages = vec![received.message];
    let mut robot = render(snapshot, |_| {});
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_text("Gift · 25 Stars").assert_exists();
    assert!(!robot.find_by_text("Service message").exists());
    assert!(!robot.find_by_text("private-reference").exists());
}

#[test]
fn stars_payment_requires_a_second_step_with_the_recipient_and_amount() {
    use std::sync::Arc;

    use crangram_client::{CheckoutStatus, OrderQuote, PriceLine, StarPayment};
    let mut snap = conversation();
    let mut view = review_order(OrderQuote::Editing);
    let CheckoutStatus::Review(mut details) = view.status else {
        panic!("review")
    };
    let item = Arc::make_mut(&mut details);
    item.offer.currency = "XTR".into();
    item.offer.shipping = false;
    item.flexible = false;
    item.fields.clear();
    item.provider_fields.clear();
    item.provider = None;
    item.subtotal = "125 Stars".into();
    item.lines = vec![PriceLine {
        label: "Guide".into(),
        price: item.subtotal.clone(),
    }];
    view.status = CheckoutStatus::StarsReview(Arc::clone(&details));
    snap.bot_chat.checkout = Some(view.clone());
    let events = Rc::new(RefCell::new(Vec::new()));
    let out = Rc::clone(&events);
    let changes = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |cmd| out.borrow_mut().push(cmd))
        .with_snapshots(changes.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    events.borrow_mut().clear();
    robot.find_by_text("Seller · @books_bot").assert_exists();
    robot.find_by_text("Total · 125 Stars").assert_exists();
    assert!(!robot.find_by_tag("stars-confirm").exists());
    assert!(robot.find_by_tag("stars-review").click());
    assert!(matches!(
        &events.borrow()[..],
        [ClientCommand::ReviewStarPayment(54)]
    ));
    view.status = CheckoutStatus::ConfirmStars(details);
    for (token, button) in [(55, "stars-cancel"), (57, "stars-confirm")] {
        view.session = token;
        snap.bot_chat.checkout = Some(view.clone());
        changes.set(snap.clone());
        robot.wait_for_motion();
        robot
            .find_by_text("Confirm test payment · 125 Stars")
            .assert_exists();
        robot.find_by_text("Seller · @books_bot").assert_exists();
        events.borrow_mut().clear();
        let action = robot.find_by_tag(button).bounds().expect("payment control");
        assert!(
            action.x >= 0.0
                && action.x + action.width <= 320.0
                && action.y >= 0.0
                && action.y + action.height <= 568.0,
            "{action:?}"
        );
        assert!(robot.find_by_tag(button).click());
        if token == 55 {
            assert!(matches!(
                &events.borrow()[..],
                [ClientCommand::CloseCheckout(55)]
            ));
        } else {
            assert!(matches!(
                &events.borrow()[..],
                [ClientCommand::ConfirmStarPayment(57)]
            ));
        }
    }
    for (state, label) in [
        (
            StarPayment::Sending,
            "Payment submitted. Closing this window will not cancel it.",
        ),
        (
            StarPayment::Unconfirmed,
            "Payment status unknown. Check your Stars history before trying again.",
        ),
        (StarPayment::Paid, "Telegram confirmed your payment."),
    ] {
        view.status = CheckoutStatus::Payment(state);
        snap.bot_chat.checkout = Some(view.clone());
        changes.set(snap.clone());
        robot.wait_for_motion();
        robot.find_by_text(label).assert_exists();
        assert!(!robot.find_by_tag("stars-confirm").exists());
        assert!(!robot.find_by_tag("stars-review").exists());
    }
}

#[test]
fn private_text_requires_one_review_and_retains_a_newer_draft() {
    use crangram_client::{ContactPolicy, PrivateTextQuote};
    let mut snap = conversation();
    let quote = PrivateTextQuote {
        sender: crangram_client::ChatId::User(5),
        recipient: CHAT,
        stars: std::num::NonZeroU64::new(11).expect("price"),
        revision: 17,
    };
    snap.active_contact_policy = ContactPolicy::Stars(11);
    snap.private_text.quote = Some(quote);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let actions = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    assert!(robot.find_by_tag("private-text-input").click());
    assert!(robot.shell_mut().on_paste(" · My question"));
    let expected = format!("{} · My question", support::DRAFT);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("private-text-review").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Send to Chat for 11 Stars?")
        .assert_exists();
    assert!(robot.find_by_tag("paid-text-cancel").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("private-text-review").click());
    robot.wait_for_motion();
    robot.find_by_tag("paid-text-confirm").assert_exists();
    let changed = PrivateTextQuote {
        stars: std::num::NonZeroU64::new(12).expect("revised price"),
        revision: 18,
        ..quote
    };
    snap.private_text.quote = Some(changed);
    snap.active_contact_policy = ContactPolicy::Stars(12);
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("paid-text-confirm").exists());
    assert!(!sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ConfirmPrivateText { .. } | ClientCommand::SendText { .. }
    )));
    assert!(robot.find_by_tag("private-text-review").click());
    robot.wait_for_motion();
    robot.find_by_text("Pay 12 Stars and send").assert_exists();
    robot.find_by_text(&expected).assert_exists();
    assert!(robot.find_by_tag("paid-text-confirm").click());
    robot.wait_for_motion();
    assert_eq!(
        sent.borrow()
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::ConfirmPrivateText { quote, text } => Some((*quote, text.as_str())),
                _ => None,
            })
            .collect::<Vec<_>>(),
        vec![(changed, expected.as_str())]
    );
    snap.private_text.sending = true;
    snap.private_text.quote = None;
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("private-text-review").exists());
    assert!(robot.find_by_tag("private-text-input").click());
    assert!(robot.shell_mut().on_paste(" draft"));
    robot.wait_for_motion();
    snap.private_text.delivered = Some(changed.revision);
    snap.private_text.sending = false;
    snap.private_text.quote = Some(PrivateTextQuote {
        revision: 19,
        ..changed
    });
    updates.set(snap);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("private-text-review").click());
    robot.wait_for_motion();
    robot.find_by_tag("paid-text-body").assert_exists();
}

#[test]
fn a_narrow_private_message_review_respects_the_bottom_safe_area() {
    let mut snap = conversation();
    snap.active_contact_policy = crangram_client::ContactPolicy::Stars(3);
    snap.private_text.quote = Some(crangram_client::PrivateTextQuote {
        sender: crangram_client::ChatId::User(5),
        recipient: CHAT,
        stars: std::num::NonZeroU64::new(3).expect("price"),
        revision: 18,
    });
    let insets = cranpose::prelude::EdgeInsets::from_components(0.0, 47.0, 0.0, 34.0);
    let mut robot =
        support::render_with_insets(snap, crangram_ui::PreviewCommands::default(), None, insets);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    let safe = robot.viewport_size().1 as f32 - insets.bottom;
    for tag in [
        "private-text-input",
        "private-text-review",
        "contact-policy-retry",
    ] {
        let rect = robot.find_by_tag(tag).bounds().expect("paid composer");
        assert!(
            rect.y + rect.height <= safe,
            "{tag} bottom {} exceeds {safe}",
            rect.y + rect.height
        );
    }
    assert!(robot.find_by_tag("private-text-review").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Send to Chat for 3 Stars?")
        .assert_exists();
}
