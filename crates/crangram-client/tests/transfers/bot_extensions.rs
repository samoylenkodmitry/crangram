//! Offline integration tests for bot URL login confirmation, requested peer selection,
//! and Telegram Games high scores, updates, and score sharing (`B03`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, GameScoreUpdate, InlineButtonAction, ReplyKeyboardButtonKind,
    RequestedPeerFilter, RequestedPeerRequest, UrlAuthDecision, UrlAuthTarget,
    format_game_score_share,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{
            AcceptUrlAuth, GetBotCallbackAnswer, GetDialogs, GetGameHighScores, GetHistory,
            RequestUrlAuth, SendBotRequestedPeer, SendMessage, SetGameScore,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, access_hash: i64, name: &str, username: &str, bot: bool) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: id == 1,
        contact: !bot && id != 1,
        mutual_contact: false,
        deleted: false,
        bot,
        bot_chat_history: false,
        bot_nochats: false,
        verified: bot,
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
        bot_info_version: bot.then_some(1),
        restriction_reason: None,
        bot_inline_placeholder: None,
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

fn sample_channel(
    id: i64,
    access_hash: i64,
    title: &str,
    username: Option<&str>,
    broadcast: bool,
    creator: bool,
) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator,
        left: false,
        broadcast,
        verified: false,
        megagroup: !broadcast,
        restricted: false,
        signatures: false,
        min: false,
        scam: false,
        has_link: false,
        has_geo: false,
        slowmode_enabled: false,
        call_active: false,
        call_not_empty: false,
        fake: false,
        gigagroup: false,
        noforwards: false,
        join_to_send: false,
        join_request: false,
        forum: false,
        stories_hidden: false,
        stories_hidden_min: false,
        stories_unavailable: true,
        signature_profiles: false,
        autotranslation: false,
        broadcast_messages_allowed: false,
        monoforum: false,
        forum_tabs: false,
        forum_sidebar: false,
        in_news: false,
        id,
        access_hash: Some(access_hash),
        title: title.to_owned(),
        username: username.map(str::to_owned),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_770_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(42),
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        emoji_status: None,
        level: None,
        subscription_until_date: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_monoforum_id: None,
        linked_community_id: None,
        pinned_msg_id: None,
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

fn empty_updates() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: Vec::new(),
        users: Vec::new(),
        chats: Vec::new(),
        date: 1_770_000_100,
        seq: 0,
    }))
    .to_bytes()
}

#[test]
fn bot_url_login_confirmation_and_requested_peer_selection_roundtrip() {
    let bot_id = 7770_i64;
    let bot_chat = ChatId::User(bot_id);
    let owned_channel_id = 9101_i64;
    let other_channel_id = 9102_i64;
    let seen_accept = Arc::new(Mutex::new(None::<AcceptUrlAuth>));
    let seen_send_peers = Arc::new(Mutex::new(None::<SendBotRequestedPeer>));
    let seen_accept_c = Arc::clone(&seen_accept);
    let seen_send_peers_c = Arc::clone(&seen_send_peers);

    let mut s = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: Vec::new(),
                    messages: Vec::new(),
                    chats: Vec::new(),
                    users: Vec::new(),
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![
                    sample_dialog(enums::Peer::User(types::PeerUser { user_id: bot_id }), 11),
                    sample_dialog(
                        enums::Peer::Channel(types::PeerChannel {
                            channel_id: owned_channel_id,
                        }),
                        1,
                    ),
                    sample_dialog(
                        enums::Peer::Channel(types::PeerChannel {
                            channel_id: other_channel_id,
                        }),
                        1,
                    ),
                ],
                messages: Vec::new(),
                chats: vec![
                    sample_channel(
                        owned_channel_id,
                        501,
                        "My News Channel",
                        Some("mynews"),
                        true,
                        true,
                    ),
                    sample_channel(
                        other_channel_id,
                        502,
                        "Subscribed Channel",
                        Some("subnews"),
                        true,
                        false,
                    ),
                ],
                users: vec![
                    sample_user(1, 11, "Me", "me", false),
                    sample_user(bot_id, 777, "AuthBot", "authbot", true),
                    sample_user(8801, 881, "HelperBot", "helperbot", true),
                ],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }
        if GetHistory::from_bytes(query).is_ok() {
            let url_auth_msg = enums::Message::Message(Box::new(types::Message {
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
                id: 10,
                from_id: Some(enums::Peer::User(types::PeerUser { user_id: bot_id })),
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::User(types::PeerUser { user_id: bot_id }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                reply_to: None,
                date: 1_770_000_000,
                message: "Sign in to example.org".into(),
                media: None,
                reply_markup: Some(enums::ReplyMarkup::ReplyInlineMarkup(
                    types::ReplyInlineMarkup {
                        force_reply: false,
                        rows: vec![types::KeyboardInlineButtonRow {
                            buttons: vec![types::KeyboardInlineButton {
                                text: "Login with Telegram".into(),
                                r#type: enums::InlineButtonType::UrlAuth(
                                    types::InlineButtonTypeUrlAuth {
                                        fwd_text: Some("Open".into()),
                                        url: "https://example.org/login".into(),
                                        button_id: 42,
                                    },
                                ),
                                style: None,
                            }],
                        }],
                    },
                )),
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
                guestchat_via_from: None,
                rich_message: None,
            }));
            let req_peer_msg = enums::Message::Message(Box::new(types::Message {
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
                id: 11,
                from_id: Some(enums::Peer::User(types::PeerUser { user_id: bot_id })),
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::User(types::PeerUser { user_id: bot_id }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                reply_to: None,
                date: 1_770_000_005,
                message: "Pick your owned channel".into(),
                media: None,
                reply_markup: Some(enums::ReplyMarkup::ReplyKeyboardMarkup(
                    types::ReplyKeyboardMarkup {
                        resize: true,
                        single_use: true,
                        selective: false,
                        persistent: false,
                        force_reply: false,
                        rows: vec![types::KeyboardButtonRow {
                            buttons: vec![types::KeyboardButton {
                                text: "Choose Channel".into(),
                                r#type: enums::ButtonType::RequestPeer(
                                    types::ButtonTypeRequestPeer {
                                        button_id: 9,
                                        peer_type: enums::RequestPeerType::Broadcast(
                                            types::RequestPeerTypeBroadcast {
                                                creator: true,
                                                has_username: Some(true),
                                                user_admin_rights: None,
                                                bot_admin_rights: None,
                                            },
                                        ),
                                        max_quantity: 2,
                                    },
                                ),
                                style: None,
                            }],
                        }],
                        placeholder: Some("Pick channel".into()),
                    },
                )),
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
                guestchat_via_from: None,
                rich_message: None,
            }));
            let history =
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![req_peer_msg, url_auth_msg],
                    chats: Vec::new(),
                    users: Vec::new(),
                    topics: Vec::new(),
                }));
            return Reply::Result(history.to_bytes());
        }
        if let Ok(req) = RequestUrlAuth::from_bytes(query) {
            assert_eq!(req.button_id, Some(42));
            let res = enums::UrlAuthResult::Request(Box::new(types::UrlAuthResultRequest {
                request_write_access: true,
                request_phone_number: true,
                match_codes_first: false,
                is_app: false,
                request_wallet: false,
                bot: sample_user(bot_id, 777, "AuthBot", "authbot", true),
                domain: "example.org".into(),
                browser: Some("Cranpose".into()),
                platform: Some("macOS".into()),
                ip: Some("203.0.113.10".into()),
                region: Some("DE".into()),
                match_codes: None,
                user_id_hint: None,
                verified_app_name: None,
                tc_session_id: None,
                tc_client_id: None,
            }));
            return Reply::Result(res.to_bytes());
        }
        if let Ok(req) = AcceptUrlAuth::from_bytes(query) {
            *lock(&seen_accept_c) = Some(req);
            let res = enums::UrlAuthResult::Accepted(types::UrlAuthResultAccepted {
                url: Some("https://example.org/login?tg_auth=ok".into()),
            });
            return Reply::Result(res.to_bytes());
        }
        if let Ok(req) = SendBotRequestedPeer::from_bytes(query) {
            *lock(&seen_send_peers_c) = Some(req);
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::RefreshDialogs);
    assert!(s.tick_until(|c| c.snapshot_ref().dialogs.len() >= 3));
    s.client.dispatch(ClientCommand::OpenChat(Some(bot_chat)));
    assert!(s.tick_until(|c| {
        let snap = c.snapshot_ref();
        !snap.bot_inline_keyboards.is_empty() && snap.bot_chat.reply_keyboard.is_some()
    }));

    let snap = s.client.snapshot();
    assert!(matches!(
        snap.bot_inline_keyboards[0].1.rows[0][0].action,
        InlineButtonAction::UrlAuth {
            button_id: Some(42),
            ..
        }
    ));
    let reply_kb = snap.bot_chat.reply_keyboard.as_ref().expect("reply kb");
    let (btn_id, filter, max_qty) = match &reply_kb.rows[0][0].kind {
        ReplyKeyboardButtonKind::RequestPeer {
            button_id,
            filter,
            max_quantity,
        } => (*button_id, filter.clone(), *max_quantity),
        other => panic!("expected RequestPeer button, got {other:?}"),
    };
    assert_eq!(btn_id, 9);
    assert_eq!(max_qty, 2);
    assert!(matches!(
        filter,
        RequestedPeerFilter::Broadcast {
            creator: true,
            has_username: Some(true)
        }
    ));

    // 1. Bot URL login confirmation flow.
    s.client
        .dispatch(ClientCommand::RequestBotUrlAuth(UrlAuthTarget {
            chat: Some(bot_chat),
            message_id: Some(10),
            button_id: Some(42),
            url: "https://example.org/login".into(),
        }));
    assert!(s.tick_until(|c| c.snapshot_ref().bot_extensions.url_auth_prompt.is_some()));
    let prompt = s
        .client
        .snapshot()
        .bot_extensions
        .url_auth_prompt
        .expect("url auth prompt");
    assert_eq!(prompt.domain, "example.org");
    assert_eq!(prompt.bot_title, "AuthBot");
    assert!(prompt.request_write_access);
    assert!(prompt.request_phone_number);

    s.client
        .dispatch(ClientCommand::AcceptBotUrlAuth(UrlAuthDecision {
            write_allowed: true,
            share_phone_number: false,
            match_code: None,
        }));
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .bot_extensions
            .url_auth_accepted_url
            .is_some()
    }));
    assert_eq!(
        s.client
            .snapshot()
            .bot_extensions
            .url_auth_accepted_url
            .as_deref(),
        Some("https://example.org/login?tg_auth=ok")
    );
    let sent_accept = lock(&seen_accept).clone().expect("AcceptUrlAuth");
    assert!(sent_accept.write_allowed);
    assert!(!sent_accept.share_phone_number);
    assert_eq!(sent_accept.button_id, Some(42));

    // 2. Requested peer picker filters only owned channels with username and sends confirmation.
    s.client.dispatch(ClientCommand::OpenBotRequestedPeerPicker(
        RequestedPeerRequest {
            chat: bot_chat,
            message_id: 11,
            button_id: 9,
            button_text: "Choose Channel".into(),
            filter,
            max_quantity: 2,
        },
    ));
    assert!(s.tick_until(|c| c.snapshot_ref().bot_extensions.peer_picker.is_some()));
    let cands = s.client.snapshot().bot_extensions.peer_candidates;
    assert_eq!(cands.len(), 1);
    assert_eq!(cands[0].chat, ChatId::Channel(owned_channel_id));

    s.client
        .dispatch(ClientCommand::SubmitBotRequestedPeers(vec![
            ChatId::Channel(owned_channel_id),
        ]));
    assert!(s.tick_until(|c| c.snapshot_ref().bot_extensions.peer_picker.is_none()));
    let sent_req = lock(&seen_send_peers)
        .clone()
        .expect("SendBotRequestedPeer");
    assert_eq!(sent_req.button_id, 9);
    assert_eq!(sent_req.msg_id, Some(11));
    assert_eq!(sent_req.requested_peers.len(), 1);
}

#[test]
fn telegram_game_launch_high_scores_update_and_score_sharing() {
    let bot_id = 7780_i64;
    let bot_chat = ChatId::User(bot_id);
    let score_state = Arc::new(Mutex::new(150_i32));
    let shared_text = Arc::new(Mutex::new(None::<String>));
    let score_state_c = Arc::clone(&score_state);
    let shared_text_c = Arc::clone(&shared_text);

    let mut s = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: Vec::new(),
                    messages: Vec::new(),
                    chats: Vec::new(),
                    users: Vec::new(),
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(
                    enums::Peer::User(types::PeerUser { user_id: bot_id }),
                    55,
                )],
                messages: Vec::new(),
                chats: Vec::new(),
                users: vec![
                    sample_user(1, 11, "Alice", "alice", false),
                    sample_user(2, 22, "Bob", "bob", false),
                    sample_user(bot_id, 778, "GameBot", "gamebot", true),
                ],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }
        if GetHistory::from_bytes(query).is_ok() {
            let game_msg = enums::Message::Message(Box::new(types::Message {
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
                id: 55,
                from_id: Some(enums::Peer::User(types::PeerUser { user_id: bot_id })),
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::User(types::PeerUser { user_id: bot_id }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                reply_to: None,
                date: 1_770_000_000,
                message: String::new(),
                media: Some(enums::MessageMedia::Game(types::MessageMediaGame {
                    game: types::Game {
                        id: 3001,
                        access_hash: 9001,
                        short_name: "space_hop".into(),
                        title: "Space Hop".into(),
                        description: "Dodge asteroids".into(),
                        photo: enums::Photo::Empty(types::PhotoEmpty { id: 0 }),
                        document: None,
                    },
                })),
                reply_markup: Some(enums::ReplyMarkup::ReplyInlineMarkup(
                    types::ReplyInlineMarkup {
                        force_reply: false,
                        rows: vec![types::KeyboardInlineButtonRow {
                            buttons: vec![types::KeyboardInlineButton {
                                text: "Play Space Hop".into(),
                                r#type: enums::InlineButtonType::Game(types::InlineButtonTypeGame),
                                style: None,
                            }],
                        }],
                    },
                )),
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
                guestchat_via_from: None,
                rich_message: None,
            }));
            let history =
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![game_msg],
                    chats: Vec::new(),
                    users: Vec::new(),
                    topics: Vec::new(),
                }));
            return Reply::Result(history.to_bytes());
        }
        if GetGameHighScores::from_bytes(query).is_ok() {
            let current = *lock(&score_state_c);
            let scores = types::messages::HighScores {
                scores: vec![
                    types::HighScore {
                        pos: 1,
                        user_id: 1,
                        score: current,
                    },
                    types::HighScore {
                        pos: 2,
                        user_id: 2,
                        score: 90,
                    },
                ],
                users: vec![
                    sample_user(1, 11, "Alice", "alice", false),
                    sample_user(2, 22, "Bob", "bob", false),
                ],
            };
            return Reply::Result(scores.to_bytes());
        }
        if let Ok(req) = GetBotCallbackAnswer::from_bytes(query) {
            assert!(req.game);
            let ans = types::messages::BotCallbackAnswer {
                alert: false,
                has_url: true,
                native_ui: false,
                message: None,
                url: Some("https://games.example.org/space-hop".into()),
                cache_time: 0,
            };
            return Reply::Result(ans.to_bytes());
        }
        if let Ok(req) = SetGameScore::from_bytes(query) {
            assert!(req.edit_message);
            *lock(&score_state_c) = req.score;
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = SendMessage::from_bytes(query) {
            *lock(&shared_text_c) = Some(req.message);
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::RefreshDialogs);
    assert!(s.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    s.client.dispatch(ClientCommand::OpenChat(Some(bot_chat)));
    assert!(s.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));

    s.client.dispatch(ClientCommand::OpenBotGame {
        chat: bot_chat,
        message_id: 55,
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .bot_extensions
            .active_game
            .as_ref()
            .is_some_and(|g| !g.loading && g.launch_url.is_some() && g.scores.len() == 2)
    }));
    let game = s
        .client
        .snapshot()
        .bot_extensions
        .active_game
        .expect("active game");
    assert_eq!(game.title, "Space Hop");
    assert_eq!(
        game.launch_url.as_deref(),
        Some("https://games.example.org/space-hop")
    );
    assert_eq!(game.scores[0].score, 150);

    // Submit updated score -> triggers SetGameScore + leaderboard refresh.
    s.client
        .dispatch(ClientCommand::SubmitBotGameScore(GameScoreUpdate {
            score: 320,
            edit_message: true,
            force: false,
        }));
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .bot_extensions
            .active_game
            .as_ref()
            .is_some_and(|g| {
                !g.submitting_score && g.scores.first().is_some_and(|r| r.score == 320)
            })
    }));

    // Share formatted score to chat.
    s.client.dispatch(ClientCommand::ShareBotGameScore {
        target_chat: bot_chat,
    });
    assert!(s.tick_until(|_| lock(&shared_text).is_some()));
    assert_eq!(
        lock(&shared_text).as_deref(),
        Some(format_game_score_share("Space Hop", 320, Some(1)).as_str())
    );

    s.client.dispatch(ClientCommand::CloseBotGame);
    assert!(s.tick_until(|c| c.snapshot_ref().bot_extensions.active_game.is_none()));
}
