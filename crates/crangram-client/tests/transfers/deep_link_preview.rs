//! Offline integration tests for private invite previews (`messages.checkChatInvite`) and
//! extended public Telegram deep links (`D09`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    BotStartScope, ChatId, ClientCommand, ConnectionStatus, DeepLinkPreview, StickerPackKind,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            chatlists::{CheckChatlistInvite, JoinChatlistInvite},
            contacts::ResolveUsername,
            messages::{
                CheckChatInvite, GetDialogs, GetStickerSet, ImportChatInvite, InstallStickerSet,
                StartBot,
            },
            stories::GetStoriesById,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(
    id: i64,
    access_hash: i64,
    first: &str,
    username: Option<&str>,
    bot: bool,
) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: !bot,
        mutual_contact: false,
        deleted: false,
        bot,
        bot_chat_history: false,
        bot_nochats: false,
        verified: false,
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
        first_name: Some(first.into()),
        last_name: None,
        username: username.map(str::to_owned),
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

fn sample_channel(id: i64, access_hash: i64, title: &str, username: Option<&str>) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: false,
        left: false,
        broadcast: true,
        verified: true,
        megagroup: false,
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
        stories_unavailable: false,
        signature_profiles: false,
        autotranslation: false,
        broadcast_messages_allowed: false,
        monoforum: false,
        forum_tabs: false,
        in_news: false,
        forum_sidebar: false,
        id,
        access_hash: Some(access_hash),
        title: title.into(),
        username: username.map(str::to_owned),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(420),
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

fn sample_dialog(peer: enums::Peer) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer,
        top_message: 1,
        read_inbox_max_id: 1,
        read_outbox_max_id: 1,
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

#[test]
fn private_invite_previews_before_join_handles_already_and_blocks_paid_subscription() {
    let imported = Arc::new(Mutex::new(Vec::<String>::new()));
    let imported_srv = Arc::clone(&imported);

    let mut app = SignedIn::new(move |query| {
        if GetDialogs::from_bytes(query).is_ok() {
            let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![],
                messages: vec![],
                chats: vec![],
                users: vec![],
                topics: None,
            }));
            return Reply::Result(empty.to_bytes());
        }

        if let Ok(req) = CheckChatInvite::from_bytes(query) {
            let resp = match req.hash.as_str() {
                "FreeInvite" => enums::ChatInvite::ChatInvite(Box::new(types::ChatInvite {
                    channel: true,
                    broadcast: false,
                    public: false,
                    megagroup: true,
                    request_needed: true,
                    verified: true,
                    scam: false,
                    fake: false,
                    can_refulfill_subscription: false,
                    title: "Rust Core".into(),
                    about: Some("Core language discussions".into()),
                    photo: enums::Photo::Empty(types::PhotoEmpty { id: 0 }),
                    participants_count: 85,
                    participants: Some(vec![sample_user(501, 5001, "Alice", Some("alice"), false)]),
                    color: 2,
                    subscription_pricing: None,
                    subscription_form_id: None,
                    bot_verification: None,
                })),
                "PaidInvite" => enums::ChatInvite::ChatInvite(Box::new(types::ChatInvite {
                    channel: true,
                    broadcast: true,
                    public: false,
                    megagroup: false,
                    request_needed: false,
                    verified: false,
                    scam: false,
                    fake: false,
                    can_refulfill_subscription: false,
                    title: "Paid Club".into(),
                    about: None,
                    photo: enums::Photo::Empty(types::PhotoEmpty { id: 0 }),
                    participants_count: 10,
                    participants: None,
                    color: 1,
                    subscription_pricing: Some(types::StarsSubscriptionPricing {
                        period: 2_592_000,
                        amount: 500,
                    }),
                    subscription_form_id: Some(777),
                    bot_verification: None,
                })),
                "AlreadyInvite" => enums::ChatInvite::Already(types::ChatInviteAlready {
                    chat: sample_channel(9001, 90010, "Existing News", Some("existing_news")),
                }),
                _ => return Reply::Silence,
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = ImportChatInvite::from_bytes(query) {
            lock(&imported_srv).push(req.hash);
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![],
                users: vec![],
                chats: vec![sample_channel(9002, 90020, "Rust Core", None)],
                date: 1_700_000_010,
                seq: 1,
            }));
            return Reply::Result(updates.to_bytes());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().connection == ConnectionStatus::Connected));

    // 1. Opening a free invite previews via checkChatInvite WITHOUT calling importChatInvite!
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/+FreeInvite".into(),
    ));
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::PrivateInvite { .. })
        )
    }));
    assert!(lock(&imported).is_empty(), "preview must not auto-join");
    let Some(DeepLinkPreview::PrivateInvite {
        title,
        about,
        participants_count,
        sample_participants,
        request_needed,
        verified,
        paid_subscription_required,
        ..
    }) = app.client.snapshot_ref().deep_link_preview.preview.clone()
    else {
        panic!("expected PrivateInvite");
    };
    assert_eq!(title, "Rust Core");
    assert_eq!(about.as_deref(), Some("Core language discussions"));
    assert_eq!(participants_count, 85);
    assert_eq!(sample_participants, vec!["Alice"]);
    assert!(request_needed);
    assert!(verified);
    assert!(!paid_subscription_required);

    // 2. Explicit ConfirmPrivateInviteJoin triggers messages.importChatInvite.
    app.client
        .dispatch(ClientCommand::ConfirmPrivateInviteJoin {
            hash: "FreeInvite".into(),
        });
    assert!(app.tick_until(|_| lock(&imported).len() == 1));
    assert_eq!(lock(&imported)[0], "FreeInvite");

    // 3. Already-joined invite surfaces already_joined_chat without importing.
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "tg://join?invite=AlreadyInvite".into(),
    ));
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::PrivateInvite {
                already_joined_chat: Some(ChatId::Channel(9001)),
                ..
            })
        )
    }));

    // 4. Paid Stars subscription invite is flagged and ConfirmPrivateInviteJoin is blocked (0 RPCs).
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/+PaidInvite".into(),
    ));
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::PrivateInvite {
                paid_subscription_required: true,
                ..
            })
        )
    }));
    app.client
        .dispatch(ClientCommand::ConfirmPrivateInviteJoin {
            hash: "PaidInvite".into(),
        });
    app.client.tick();
    assert_eq!(lock(&imported).len(), 1, "paid invite must never import");
    assert!(
        app.client
            .snapshot_ref()
            .deep_link_preview
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Paid"))
    );
}

#[test]
fn extended_deep_links_resolve_bot_sticker_folder_story_share_and_proxy() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 701 });
    let started_bot_params = Arc::new(Mutex::new(Vec::<String>::new()));
    let started_srv = Arc::clone(&started_bot_params);
    let installed_packs = Arc::new(Mutex::new(Vec::<String>::new()));
    let installed_srv = Arc::clone(&installed_packs);
    let joined_folders = Arc::new(Mutex::new(Vec::<String>::new()));
    let joined_srv = Arc::clone(&joined_folders);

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
                dialogs: vec![sample_dialog(alice_peer.clone())],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(701, 7001, "Alice", Some("alice"), false)],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if let Ok(req) = ResolveUsername::from_bytes(query) {
            let (peer, users, chats) = if req.username == "helper_bot" {
                (
                    enums::Peer::User(types::PeerUser { user_id: 801 }),
                    vec![sample_user(
                        801,
                        8001,
                        "Helper Bot",
                        Some("helper_bot"),
                        true,
                    )],
                    vec![],
                )
            } else {
                (
                    enums::Peer::User(types::PeerUser { user_id: 701 }),
                    vec![sample_user(701, 7001, "Alice", Some("alice"), false)],
                    vec![],
                )
            };
            let resp = types::contacts::ResolvedPeer { peer, chats, users };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = StartBot::from_bytes(query) {
            lock(&started_srv).push(req.start_param);
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![],
                users: vec![],
                chats: vec![],
                date: 1_700_000_020,
                seq: 2,
            }));
            return Reply::Result(updates.to_bytes());
        }

        if let Ok(req) = GetStickerSet::from_bytes(query) {
            let enums::InputStickerSet::ShortName(sn) = req.stickerset else {
                return Reply::Silence;
            };
            let resp =
                enums::messages::StickerSet::StickerSet(Box::new(types::messages::StickerSet {
                    set: types::StickerSet {
                        archived: false,
                        official: false,
                        masks: false,
                        emojis: false,
                        text_color: false,
                        channel_emoji_status: false,
                        creator: false,
                        installed_date: None,
                        id: 4001,
                        access_hash: 40010,
                        title: "Cute Cats".into(),
                        short_name: sn.short_name,
                        thumbs: None,
                        thumb_dc_id: None,
                        thumb_version: None,
                        thumb_document_id: None,
                        count: 24,
                        hash: 1,
                    },
                    packs: vec![],
                    keywords: vec![],
                    documents: vec![],
                }));
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = InstallStickerSet::from_bytes(query) {
            if let enums::InputStickerSet::ShortName(sn) = req.stickerset {
                lock(&installed_srv).push(sn.short_name);
            }
            let resp = enums::messages::StickerSetInstallResult::Success(
                types::messages::StickerSetInstallResultSuccess,
            );
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = CheckChatlistInvite::from_bytes(query) {
            let _ = req;
            let resp = enums::chatlists::ChatlistInvite::ChatlistInvite(Box::new(
                types::chatlists::ChatlistInvite {
                    title_noanimate: false,
                    title: types::TextWithEntities {
                        text: "Dev Channels".into(),
                        entities: vec![],
                    },
                    emoticon: None,
                    peers: vec![enums::Peer::Channel(types::PeerChannel {
                        channel_id: 9101,
                    })],
                    chats: vec![sample_channel(9101, 91010, "Rust News", Some("rust_news"))],
                    users: vec![],
                },
            ));
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = JoinChatlistInvite::from_bytes(query) {
            lock(&joined_srv).push(req.slug);
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![],
                users: vec![],
                chats: vec![],
                date: 1_700_000_030,
                seq: 3,
            }));
            return Reply::Result(updates.to_bytes());
        }

        if let Ok(req) = GetStoriesById::from_bytes(query) {
            let story_id = req.id.first().copied().unwrap_or(1);
            let resp = types::stories::Stories {
                count: 1,
                stories: vec![enums::StoryItem::StoryItem(Box::new(types::StoryItem {
                    pinned: false,
                    public: true,
                    close_friends: false,
                    min: false,
                    noforwards: false,
                    edited: false,
                    contacts: false,
                    selected_contacts: false,
                    out: false,
                    id: story_id,
                    date: 1_700_000_000,
                    from_id: None,
                    fwd_from: None,
                    expire_date: 1_700_086_400,
                    caption: Some("Evening sunset".into()),
                    entities: None,
                    media: Box::new(enums::MessageMedia::Empty(types::MessageMediaEmpty)),
                    media_areas: None,
                    privacy: None,
                    views: Some(types::StoryViews {
                        has_viewers: false,
                        views_count: 123,
                        forwards_count: None,
                        reactions: None,
                        reactions_count: None,
                        recent_viewers: None,
                    }),
                    sent_reaction: None,
                    albums: None,
                    music: None,
                }))],
                pinned_to_top: None,
                chats: vec![],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }

        Reply::Silence
    });

    let alice = ChatId::User(701);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));

    // 1. Bot start deep link previews bot, then ConfirmBotStart sends messages.startBot.
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/helper_bot?start=promo_1".into(),
    ));
    let got_bot = app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::BotStart {
                bot_id: 801,
                scope: BotStartScope::Direct,
                ..
            })
        )
    });
    assert!(
        got_bot,
        "preview={:?}, banner={:?}",
        app.client.snapshot_ref().deep_link_preview,
        app.client.snapshot_ref().status_banner
    );
    app.client
        .dispatch(ClientCommand::ConfirmBotStart { target_chat: None });
    assert!(app.tick_until(|_| lock(&started_bot_params).len() == 1));
    assert_eq!(lock(&started_bot_params)[0], "promo_1");
    assert_eq!(
        app.client.snapshot_ref().active_chat,
        Some(ChatId::User(801))
    );

    // 2. Sticker pack deep link fetches metadata and installs on confirmation.
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/addstickers/CuteCats".into(),
    ));
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::StickerPack {
                kind: StickerPackKind::Stickers,
                count: 24,
                installed: false,
                ..
            })
        )
    }));
    app.client
        .dispatch(ClientCommand::ConfirmInstallStickerPack {
            short_name: "CuteCats".into(),
        });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::StickerPack {
                installed: true,
                ..
            })
        )
    }));
    assert_eq!(lock(&installed_packs).as_slice(), ["CuteCats"]);

    // 3. Shareable folder invite previews included channels and joins on confirmation.
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/addlist/devFolder".into(),
    ));
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::FolderInvite { ref title, ref peers, .. })
                if title == "Dev Channels" && peers.len() == 1
        )
    }));
    app.client.dispatch(ClientCommand::ConfirmJoinFolderInvite {
        slug: "devFolder".into(),
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::FolderInvite {
                already_added: true,
                ..
            })
        )
    }));
    assert_eq!(lock(&joined_folders).as_slice(), ["devFolder"]);

    // 4. Story link resolves peer and fetches story caption + views.
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/alice/s/45".into(),
    ));
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::Story {
                story_id: 45,
                views: Some(123),
                expired_or_missing: false,
                ..
            })
        )
    }));

    // 5. Proxy inspection card never exposes secret bytes in snapshot state.
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/proxy?server=10.0.0.1&port=443&secret=ddsupersecretkey".into(),
    ));
    app.client.tick();
    let proxy_dbg = format!("{:?}", app.client.snapshot_ref().deep_link_preview);
    assert!(!proxy_dbg.contains("ddsupersecretkey"), "{proxy_dbg}");
    assert!(matches!(
        app.client.snapshot_ref().deep_link_preview.preview,
        Some(DeepLinkPreview::Proxy {
            port: 443,
            has_credentials: true,
            ..
        })
    ));

    // 6. Share intent composes draft into chosen chat and opens it.
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/share/url?url=https%3A%2F%2Fcranpose.dev&text=Try+this".into(),
    ));
    app.client.tick();
    assert!(matches!(
        app.client.snapshot_ref().deep_link_preview.preview,
        Some(DeepLinkPreview::ShareIntent { ref composed, .. })
            if composed == "Try this\nhttps://cranpose.dev"
    ));
    app.client
        .dispatch(ClientCommand::ApplyShareIntent { chat: alice });
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_chat, Some(alice));
    assert!(!app.client.snapshot_ref().deep_link_preview.is_open());
}
