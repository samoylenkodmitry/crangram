//! Offline integration tests for bot start parameters, command discovery, menu buttons,
//! reply keyboards, inline callback buttons, inline queries, and home DC migration (`B01`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    BotMenuAction, ChatId, ClientCommand, InlineButtonAction, ReplyKeyboardButtonKind,
    parse_inline_bot_trigger, validate_start_param,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            contacts::ResolveUsername,
            messages::{
                GetBotCallbackAnswer, GetDialogs, GetHistory, GetInlineBotResults,
                SendInlineBotResult, StartBot,
            },
            users::GetFullUser,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

pub(super) fn sample_bot_user(
    id: i64,
    access_hash: i64,
    name: &str,
    username: &str,
) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: false,
        mutual_contact: false,
        deleted: false,
        bot: true,
        bot_chat_history: false,
        bot_nochats: false,
        verified: true,
        restricted: false,
        min: false,
        bot_inline_geo: false,
        support: false,
        scam: false,
        apply_min_photo: false,
        fake: false,
        bot_attach_menu: false,
        premium: false,
        attach_menu_enabled: false,
        bot_can_edit: false,
        close_friend: false,
        stories_hidden: false,
        stories_unavailable: false,
        contact_require_premium: false,
        bot_business: false,
        bot_has_main_app: false,
        bot_forum_view: false,
        bot_forum_can_manage_topics: false,
        bot_can_manage_bots: false,
        bot_guestchat: false,
        bot_guard: false,
        bot_forum_sidebar: false,
        id,
        access_hash: Some(access_hash),
        first_name: Some(name.into()),
        last_name: None,
        username: Some(username.into()),
        phone: None,
        photo: None,
        status: None,
        bot_info_version: Some(1),
        restriction_reason: None,
        bot_inline_placeholder: Some("Search...".into()),
        lang_code: None,
        emoji_status: None,
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        bot_active_users: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_community_id: None,
    }))
}

fn sample_dialog(peer: enums::Peer, top_message: i32) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer,
        top_message,
        read_inbox_max_id: top_message,
        read_outbox_max_id: top_message,
        unread_count: 0,
        unread_mentions_count: 0,
        unread_reactions_count: 0,
        unread_poll_votes_count: 0,
        notify_settings: types::PeerNotifySettings {
            show_previews: None,
            silent: None,
            mute_until: None,
            ios_sound: None,
            android_sound: None,
            other_sound: None,
            stories_muted: None,
            stories_hide_sender: None,
            stories_ios_sound: None,
            stories_android_sound: None,
            stories_other_sound: None,
        },
        pts: None,
        draft: None,
        folder_id: None,
        ttl_period: None,
    }))
}

fn bot_message(
    id: i32,
    peer: enums::Peer,
    text: &str,
    markup: enums::ReplyMarkup,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: false,
        mentioned: false,
        media_unread: false,
        silent: false,
        post: false,
        from_scheduled: false,
        legacy: false,
        edit_hide: false,
        pinned: false,
        noforwards: false,
        invert_media: false,
        offline: false,
        video_processing_pending: false,
        paid_suggested_post_stars: false,
        paid_suggested_post_ton: false,
        id,
        from_id: Some(peer.clone()),
        guestchat_via_from: None,
        from_boosts_applied: None,
        from_rank: None,
        peer_id: peer,
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_000 + id,
        message: text.to_owned(),
        media: None,
        reply_markup: Some(markup),
        entities: None,
        views: None,
        forwards: None,
        replies: None,
        edit_date: None,
        post_author: None,
        grouped_id: None,
        reactions: None,
        restriction_reason: None,
        ttl_period: None,
        quick_reply_shortcut_id: None,
        effect: None,
        factcheck: None,
        report_delivery_until_date: None,
        paid_message_stars: None,
        suggested_post: None,
        schedule_repeat_period: None,
        summary_from_language: None,
        rich_message: None,
    }))
}

fn paid_invoice(peer: enums::Peer, markup: enums::ReplyMarkup) -> enums::Message {
    let mut msg = bot_message(10, peer, "", markup);
    if let enums::Message::Message(item) = &mut msg {
        item.media = Some(enums::MessageMedia::Invoice(Box::new(
            types::MessageMediaInvoice {
                title: "Notebook".into(),
                description: "Hardcover".into(),
                currency: "USD".into(),
                total_amount: 145,
                receipt_msg_id: Some(13),
                shipping_address_requested: false,
                test: true,
                photo: None,
                start_param: String::new(),
                extended_media: None,
            },
        )));
    }
    msg
}

pub(super) fn sample_invoice(currency: &str) -> types::Invoice {
    types::Invoice {
        test: true,
        name_requested: false,
        phone_requested: false,
        email_requested: false,
        shipping_address_requested: false,
        flexible: false,
        phone_to_provider: false,
        email_to_provider: false,
        recurring: false,
        currency: currency.into(),
        prices: vec![],
        max_tip_amount: None,
        suggested_tip_amounts: None,
        terms_url: None,
        subscription_period: None,
    }
}

fn receipt_examples() -> [Reply; 4] {
    [
        Reply::Error(400, "RECEIPT_UNAVAILABLE".into()),
        // The amount in the stale reply belongs to a different currency.
        Reply::Result(
            types::payments::PaymentReceiptStars {
                date: 1_700_000_000,
                bot_id: 901,
                title: "Wrong currency".into(),
                description: String::new(),
                photo: None,
                invoice: sample_invoice("USD"),
                currency: "XTR".into(),
                total_amount: 145,
                transaction_id: "wrong".into(),
                users: vec![],
            }
            .to_bytes(),
        ),
        Reply::Result(
            types::payments::PaymentReceipt {
                date: 1_700_000_000,
                bot_id: 901,
                provider_id: 321,
                title: "Notebook".into(),
                description: String::new(),
                photo: None,
                invoice: sample_invoice("USD"),
                info: None,
                shipping: Some(types::ShippingOption {
                    id: "locker".into(),
                    title: "Parcel locker".into(),
                    prices: vec![],
                }),
                tip_amount: Some(15),
                currency: "USD".into(),
                total_amount: 145,
                credentials_title: "Private card label".into(),
                users: vec![sample_bot_user(
                    321,
                    9002,
                    "Payment provider",
                    "provider_bot",
                )],
            }
            .to_bytes(),
        ),
        Reply::Result(
            types::payments::PaymentReceiptStars {
                date: 1_700_000_001,
                bot_id: 901,
                title: "Journal".into(),
                description: String::new(),
                photo: None,
                invoice: sample_invoice("XTR"),
                currency: "XTR".into(),
                total_amount: 10,
                transaction_id: "stars-transaction".into(),
                users: vec![
                    sample_bot_user(321, 9002, "Payment provider", "provider_bot"),
                    sample_bot_user(901, 9001, "Helper Bot", "helper_bot"),
                ],
            }
            .to_bytes(),
        ),
    ]
}

fn check_receipts(app: &mut SignedIn, chat: ChatId) {
    use crangram_client::ReceiptStatus;
    let open = |app: &mut SignedIn| {
        app.client
            .dispatch(ClientCommand::OpenPaymentReceipt { chat, source: 10 });
    };
    app.client
        .dispatch(ClientCommand::OpenPaymentReceipt { chat, source: 11 });
    app.client.tick();
    assert!(app.client.snapshot_ref().bot_chat.receipt.is_none());
    let banner = app.client.snapshot_ref().status_banner.clone();
    for _ in 0..2 {
        open(app);
        open(app);
        // Publish the new request before checking for an error identical to the last one.
        app.client.tick();
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .bot_chat
                .receipt
                .as_ref()
                .is_some_and(|r| r.status == ReceiptStatus::Unavailable)
        }));
        assert_eq!(app.client.snapshot_ref().status_banner, banner);
    }
    for stars in [false, true] {
        open(app);
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .bot_chat
                .receipt
                .as_ref()
                .is_some_and(|r| matches!(r.status, ReceiptStatus::Ready(_)))
        }));
        let receipt = app
            .client
            .snapshot_ref()
            .bot_chat
            .receipt
            .as_ref()
            .expect("receipt");
        assert_eq!(
            (receipt.chat, receipt.source, receipt.message_id),
            (chat, 10, 13)
        );
        let ReceiptStatus::Ready(data) = &receipt.status else {
            panic!("details")
        };
        assert!(data.test);
        if stars {
            let seller = data.seller.as_ref().expect("seller");
            assert_eq!(seller.bot_id, 901);
            assert_eq!(seller.name, "Helper Bot");
            assert_eq!(data.total, "10 Stars");
            assert_eq!(data.transaction_id.as_deref(), Some("stars-transaction"));
        } else {
            assert!(
                data.seller.is_none(),
                "a provider cannot substitute for a missing merchant"
            );
            assert_eq!(data.total, "1.45 USD");
            assert_eq!(data.tip.as_deref(), Some("0.15 USD"));
            assert_eq!(data.shipping.as_deref(), Some("Parcel locker"));
            assert!(!format!("{data:?}").contains("Private card label"));
        }
        app.client.dispatch(ClientCommand::ClosePaymentReceipt);
        app.client.tick();
        assert!(app.client.snapshot_ref().bot_chat.receipt.is_none());
    }
    open(app);
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .bot_chat
            .receipt
            .as_ref()
            .is_some_and(|r| r.status == ReceiptStatus::Loading)
    );
    app.client.dispatch(ClientCommand::ClosePaymentReceipt);
    app.client.tick();
    assert!(app.client.snapshot_ref().bot_chat.receipt.is_none());
}

#[test]
fn bot_discovery_start_reply_keyboard_and_inline_callbacks() {
    let bot_peer = enums::Peer::User(types::PeerUser { user_id: 901 });
    let started_params = Arc::new(Mutex::new(Vec::<String>::new()));
    let started_srv = Arc::clone(&started_params);
    let callback_payloads = Arc::new(Mutex::new(Vec::<(i32, Option<Vec<u8>>, bool)>::new()));
    let callback_srv = Arc::clone(&callback_payloads);
    let mut responses = receipt_examples().into_iter().chain([Reply::Silence]);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(bot_peer.clone(), 12)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_bot_user(901, 9001, "Helper Bot", "helper_bot")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetFullUser::from_bytes(query).is_ok() {
            let full = types::users::UserFull {
                full_user: types::UserFull {
                    blocked: false,
                    phone_calls_available: false,
                    phone_calls_private: false,
                    can_pin_message: true,
                    has_scheduled: false,
                    video_calls_available: false,
                    voice_messages_forbidden: false,
                    translations_disabled: false,
                    stories_pinned_available: false,
                    blocked_my_stories_from: false,
                    wallpaper_overridden: false,
                    contact_require_premium: false,
                    read_dates_private: false,
                    sponsored_enabled: false,
                    can_view_revenue: false,
                    bot_can_manage_emoji_status: false,
                    display_gifts_button: false,
                    noforwards_my_enabled: false,
                    noforwards_peer_enabled: false,
                    unofficial_security_risk: false,
                    id: 901,
                    about: Some("Automated helper".into()),
                    settings: types::PeerSettings {
                        report_spam: false,
                        add_contact: false,
                        block_contact: false,
                        share_contact: false,
                        need_contacts_exception: false,
                        report_geo: false,
                        autoarchived: false,
                        invite_members: false,
                        request_chat_broadcast: false,
                        business_bot_paused: false,
                        business_bot_can_reply: false,
                        spam: false,
                        geo_distance: None,
                        request_chat_title: None,
                        request_chat_date: None,
                        business_bot_id: None,
                        business_bot_manage_url: None,
                        charge_paid_message_stars: None,
                        registration_month: None,
                        phone_country: None,
                        name_change_date: None,
                        photo_change_date: None,
                        bot_owner_id: None,
                        bot_inviter_id: None,
                    },
                    personal_photo: None,
                    profile_photo: None,
                    fallback_photo: None,
                    notify_settings: types::PeerNotifySettings {
                        show_previews: None,
                        silent: None,
                        mute_until: None,
                        ios_sound: None,
                        android_sound: None,
                        other_sound: None,
                        stories_muted: None,
                        stories_hide_sender: None,
                        stories_ios_sound: None,
                        stories_android_sound: None,
                        stories_other_sound: None,
                    },
                    bot_info: Some(types::BotInfo {
                        has_preview_medias: false,
                        user_id: Some(901),
                        description: Some("Tap Start to begin!".into()),
                        description_photo: None,
                        description_document: None,
                        commands: Some(vec![
                            types::BotCommand {
                                ephemeral: false,
                                command: "start".into(),
                                description: "Start the bot".into(),
                            },
                            types::BotCommand {
                                ephemeral: false,
                                command: "status".into(),
                                description: "Show live status".into(),
                            },
                        ]),
                        menu_button: Some(enums::BotMenuButton::BotMenuButton(
                            types::BotMenuButton {
                                text: "Open Portal".into(),
                                url: "https://example.org/app".into(),
                            },
                        )),
                        privacy_policy_url: None,
                        app_settings: None,
                        verifier_settings: None,
                    }),
                    pinned_msg_id: None,
                    common_chats_count: 0,
                    folder_id: None,
                    ttl_period: None,
                    theme: None,
                    private_forward_name: None,
                    bot_group_admin_rights: None,
                    bot_broadcast_admin_rights: None,
                    wallpaper: None,
                    stories: None,
                    business_work_hours: None,
                    business_location: None,
                    business_greeting_message: None,
                    business_away_message: None,
                    business_intro: None,
                    birthday: None,
                    personal_channel_id: None,
                    personal_channel_message: None,
                    stargifts_count: None,
                    starref_program: None,
                    bot_verification: None,
                    send_paid_messages_stars: None,
                    disallowed_gifts: None,
                    stars_rating: None,
                    stars_my_pending_rating: None,
                    stars_my_pending_rating_date: None,
                    main_tab: None,
                    saved_music: None,
                    note: None,
                    bot_manager_id: None,
                    wallet_card: None,
                    share_theme: None,
                    bot_profile_widget: None,
                },
                chats: vec![],
                users: vec![sample_bot_user(901, 9001, "Helper Bot", "helper_bot")],
            };
            return Reply::Result(full.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let inline_markup = enums::ReplyMarkup::ReplyInlineMarkup(types::ReplyInlineMarkup {
                force_reply: false,
                rows: vec![types::KeyboardInlineButtonRow {
                    buttons: vec![
                        types::KeyboardInlineButton {
                            style: None,
                            text: "Refresh".into(),
                            r#type: enums::InlineButtonType::Callback(
                                types::InlineButtonTypeCallback {
                                    requires_password: false,
                                    data: b"refresh:1".to_vec(),
                                },
                            ),
                        },
                        types::KeyboardInlineButton {
                            style: None,
                            text: "Copy Code".into(),
                            r#type: enums::InlineButtonType::Copy(types::InlineButtonTypeCopy {
                                copy_text: "ABC-123".into(),
                            }),
                        },
                        types::KeyboardInlineButton {
                            style: None,
                            text: "Checkout".into(),
                            r#type: enums::InlineButtonType::Buy(types::InlineButtonTypeBuy),
                        },
                    ],
                }],
            });
            let reply_kb = enums::ReplyMarkup::ReplyKeyboardMarkup(types::ReplyKeyboardMarkup {
                resize: true,
                single_use: true,
                selective: false,
                persistent: false,
                force_reply: false,
                rows: vec![types::KeyboardButtonRow {
                    buttons: vec![
                        types::KeyboardButton {
                            style: None,
                            text: "Yes".into(),
                            r#type: enums::ButtonType::Default(types::ButtonTypeDefault),
                        },
                        types::KeyboardButton {
                            style: None,
                            text: "Share Phone".into(),
                            r#type: enums::ButtonType::RequestPhone(types::ButtonTypeRequestPhone),
                        },
                    ],
                }],
                placeholder: Some("Pick an option".into()),
            });
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![
                    paid_invoice(bot_peer.clone(), inline_markup.clone()),
                    bot_message(11, bot_peer.clone(), "Choose action:", inline_markup),
                    bot_message(12, bot_peer.clone(), "Confirm?", reply_kb),
                ],
                topics: vec![],
                chats: vec![],
                users: vec![sample_bot_user(901, 9001, "Helper Bot", "helper_bot")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if let Ok(req) = StartBot::from_bytes(query) {
            lock(&started_srv).push(req.start_param);
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![],
                users: vec![],
                chats: vec![],
                date: 1_700_000_050,
                seq: 1,
            }));
            return Reply::Result(updates.to_bytes());
        }

        if let Ok(req) = crangram_tl::api::functions::payments::GetPaymentReceipt::from_bytes(query)
        {
            assert_eq!(req.msg_id, 13);
            assert!(matches!(req.peer,enums::InputPeer::User(user) if user.user_id==901));
            return responses.next().expect("unexpected receipt request");
        }
        if let Ok(req) = GetBotCallbackAnswer::from_bytes(query) {
            lock(&callback_srv).push((req.msg_id, req.data, req.game));
            let answer = types::messages::BotCallbackAnswer {
                alert: true,
                has_url: true,
                native_ui: false,
                message: Some("Updated successfully!".into()),
                url: Some("https://t.me/helper_bot".into()),
                cache_time: 0,
            };
            return Reply::Result(answer.to_bytes());
        }

        Reply::Silence
    });

    assert_eq!(
        parse_inline_bot_trigger("@wiki rust lang"),
        Some(("wiki".into(), "rust lang".into()))
    );
    assert!(parse_inline_bot_trigger("hello @wiki").is_none());
    assert!(validate_start_param(&"x".repeat(600)).is_err());

    let bot_chat = ChatId::User(901);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == bot_chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(bot_chat)));

    // 1. Opening a bot chat fetches BotInfo (commands, description, menu button) and decodes markups.
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.bot_chat.is_bot_chat
            && snap.bot_chat.commands.len() == 2
            && snap.bot_chat.reply_keyboard.is_some()
            && snap.bot_inline_keyboards.iter().any(|(id, _)| *id == 11)
    }));
    let snap = app.client.snapshot_ref();
    assert_eq!(
        snap.bot_chat.description.as_deref(),
        Some("Tap Start to begin!")
    );
    assert_eq!(
        snap.bot_chat.menu_button,
        BotMenuAction::WebApp {
            text: "Open Portal".into(),
            url: "https://example.org/app".into(),
        }
    );
    let rk = snap.bot_chat.reply_keyboard.as_ref().expect("reply kb");
    assert!(rk.single_use);
    assert_eq!(rk.placeholder.as_deref(), Some("Pick an option"));
    assert_eq!(rk.rows[0][1].kind, ReplyKeyboardButtonKind::RequestPhone);

    let kb11 = &snap
        .bot_inline_keyboards
        .iter()
        .find(|(id, _)| *id == 11)
        .expect("kb 11")
        .1;
    assert_eq!(kb11.rows[0].len(), 3);
    assert_eq!(kb11.rows[0][2].action, InlineButtonAction::Buy);
    let receipt = &snap
        .bot_inline_keyboards
        .iter()
        .find(|(id, _)| *id == 10)
        .expect("invoice keyboard")
        .1
        .rows[0][2];
    assert_eq!(receipt.text, "Receipt");
    assert_eq!(receipt.action, InlineButtonAction::Receipt(13));
    check_receipts(&mut app, bot_chat);

    // 2. StartBot sends start_param.
    app.client.dispatch(ClientCommand::StartBot {
        bot_user_id: 901,
        bot_access_hash: 0,
        chat: bot_chat,
        start_param: "ref_42".into(),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().bot_chat.status_message.is_some()));
    assert_eq!(lock(&started_params).as_slice(), ["ref_42"]);

    // 3. Inline callback sends messages.getBotCallbackAnswer and surfaces modal alert + URL.
    app.client.dispatch(ClientCommand::InvokeInlineCallback {
        chat: bot_chat,
        message_id: 11,
        data: b"refresh:1".to_vec(),
        is_game: false,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().bot_chat.callback_feedback.is_some()));
    let fb = app
        .client
        .snapshot_ref()
        .bot_chat
        .callback_feedback
        .clone()
        .expect("feedback");
    assert!(fb.alert);
    assert_eq!(fb.message.as_deref(), Some("Updated successfully!"));
    assert_eq!(fb.url.as_deref(), Some("https://t.me/helper_bot"));
    assert_eq!(lock(&callback_payloads).len(), 1);

    // 4. Dismissing callback feedback and reply keyboard updates snapshot cleanly.
    app.client
        .dispatch(ClientCommand::DismissBotCallbackFeedback);
    app.client
        .dispatch(ClientCommand::DismissReplyKeyboard { chat: bot_chat });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .bot_chat
            .callback_feedback
            .is_none()
    );
    assert!(app.client.snapshot_ref().bot_chat.reply_keyboard.is_none());
}

#[test]
fn inline_bot_query_paginates_supports_switch_pm_and_sends_chosen_result() {
    let bot_peer = enums::Peer::User(types::PeerUser { user_id: 902 });
    let inline_queries = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let inline_srv = Arc::clone(&inline_queries);
    let sent_results = Arc::new(Mutex::new(Vec::<(i64, String)>::new()));
    let sent_srv = Arc::clone(&sent_results);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(bot_peer.clone(), 1)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_bot_user(902, 9002, "Alice", "alice_chat")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let empty = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![],
                topics: vec![],
                chats: vec![],
                users: vec![],
            }));
            return Reply::Result(empty.to_bytes());
        }

        if let Ok(req) = ResolveUsername::from_bytes(query) {
            assert_eq!(req.username, "wiki");
            let resp = types::contacts::ResolvedPeer {
                peer: enums::Peer::User(types::PeerUser { user_id: 950 }),
                chats: vec![],
                users: vec![sample_bot_user(950, 9500, "Wikipedia Bot", "wiki")],
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = GetInlineBotResults::from_bytes(query) {
            lock(&inline_srv).push((req.query.clone(), req.offset.clone()));
            let (results, next_offset) = if req.offset.is_empty() {
                (
                    vec![enums::BotInlineResult::BotInlineResult(Box::new(
                        types::BotInlineResult {
                            id: "res_1".into(),
                            r#type: "article".into(),
                            title: Some("Rust (programming language)".into()),
                            description: Some("Systems language".into()),
                            url: None,
                            thumb: None,
                            content: None,
                            send_message: enums::BotInlineMessage::Text(
                                types::BotInlineMessageText {
                                    no_webpage: false,
                                    invert_media: false,
                                    message: "Rust article".into(),
                                    entities: None,
                                    reply_markup: None,
                                },
                            ),
                        },
                    ))],
                    Some("page_2".into()),
                )
            } else {
                (
                    vec![enums::BotInlineResult::BotInlineResult(Box::new(
                        types::BotInlineResult {
                            id: "res_2".into(),
                            r#type: "article".into(),
                            title: Some("Cargo (package manager)".into()),
                            description: Some("Build tool".into()),
                            url: None,
                            thumb: None,
                            content: None,
                            send_message: enums::BotInlineMessage::Text(
                                types::BotInlineMessageText {
                                    no_webpage: false,
                                    invert_media: false,
                                    message: "Cargo article".into(),
                                    entities: None,
                                    reply_markup: None,
                                },
                            ),
                        },
                    ))],
                    None,
                )
            };
            let resp = types::messages::BotResults {
                gallery: false,
                query_id: 77_001,
                next_offset,
                switch_pm: Some(types::InlineBotSwitchPm {
                    text: "Configure Wiki".into(),
                    start_param: "setup_wiki".into(),
                }),
                switch_webview: None,
                results,
                cache_time: 60,
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = SendInlineBotResult::from_bytes(query) {
            lock(&sent_srv).push((req.query_id, req.id));
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![],
                users: vec![],
                chats: vec![],
                date: 1_700_000_060,
                seq: 2,
            }));
            return Reply::Result(updates.to_bytes());
        }

        Reply::Silence
    });

    let chat = ChatId::User(902);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    app.client.tick();

    // 1. First inline query resolves @wiki and fetches page 1 + switch_pm.
    app.client.dispatch(ClientCommand::QueryInlineBot {
        chat,
        bot_username: "@wiki".into(),
        query: "rust".into(),
        offset: String::new(),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().bot_chat.inline_query.results.len() == 1));
    assert_eq!(
        app.client
            .snapshot_ref()
            .bot_chat
            .inline_query
            .switch_pm
            .as_ref()
            .map(|p| p.start_param.as_str()),
        Some("setup_wiki")
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .bot_chat
            .inline_query
            .next_offset
            .as_deref(),
        Some("page_2")
    );

    // 2. Paginating with offset="page_2" appends result #2 using cached bot without re-resolving.
    app.client.dispatch(ClientCommand::QueryInlineBot {
        chat,
        bot_username: "wiki".into(),
        query: "rust".into(),
        offset: "page_2".into(),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().bot_chat.inline_query.results.len() == 2));
    assert_eq!(lock(&inline_queries).len(), 2);

    // 3. Sending chosen result dispatches messages.sendInlineBotResult and clears the inline panel.
    app.client.dispatch(ClientCommand::SendInlineBotResult {
        chat,
        query_id: 77_001,
        result_id: "res_2".into(),
        reply_to_id: None,
    });
    assert!(app.tick_until(|_| lock(&sent_results).len() == 1));
    assert_eq!(lock(&sent_results)[0], (77_001, "res_2".to_owned()));
    assert!(
        app.client
            .snapshot_ref()
            .bot_chat
            .inline_query
            .results
            .is_empty()
    );
}
