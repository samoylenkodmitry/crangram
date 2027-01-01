//! Offline integration tests for private invite previews (`messages.checkChatInvite`) and
//! extended public Telegram deep links (`D09`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    BotStartScope, ChatId, ClientCommand, ConnectionStatus, DeepLinkPreview, StickerPackKind,
    deep_link_preview::{
        GiftDecision, GiftOffer, GiftStage, InviteAccess, SubscriptionDecision, SubscriptionOffer,
    },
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
                SaveDraft, StartBot, ToggleDialogPin,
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
fn private_invite_previews_before_join_handles_existing_members_and_blocks_unreviewed_payment() {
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
                "PaidInvite" => channel_invite(false, Some(777)),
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
        access,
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
    assert_eq!(access, InviteAccess::Free);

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
                access: InviteAccess::Subscription(_),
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

#[test]
fn share_intent_protects_existing_draft_via_draft_target_and_late_start_bot_cannot_clobber_newer_preview()
 {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 702 });
    let saved_drafts = Arc::new(Mutex::new(Vec::<String>::new()));
    let saved_drafts_srv = Arc::clone(&saved_drafts);
    let start_bot_seen = Arc::new(Mutex::new(0usize));
    let start_bot_srv = Arc::clone(&start_bot_seen);
    let flushed = Arc::new(Mutex::new(false));
    let flushed_srv = Arc::clone(&flushed);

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
                users: vec![sample_user(702, 7002, "Alice", Some("alice"), false)],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if let Ok(req) = SaveDraft::from_bytes(query) {
            lock(&saved_drafts_srv).push(req.message);
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = ResolveUsername::from_bytes(query) {
            let _ = req;
            let resp = types::contacts::ResolvedPeer {
                peer: enums::Peer::User(types::PeerUser { user_id: 802 }),
                chats: vec![],
                users: vec![sample_user(802, 8002, "Slow Bot", Some("slow_bot"), true)],
            };
            return Reply::Result(resp.to_bytes());
        }

        if StartBot::from_bytes(query).is_ok() {
            *lock(&start_bot_srv) += 1;
            return Reply::Hold;
        }

        if ToggleDialogPin::from_bytes(query).is_ok() {
            *lock(&flushed_srv) = true;
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![],
                users: vec![],
                chats: vec![],
                date: 1_700_000_040,
                seq: 4,
            }));
            return Reply::FlushOldestHeldResult(updates.to_bytes());
        }

        Reply::Silence
    });

    let alice = ChatId::User(702);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));

    // 1. Pre-populate an existing draft on Alice, then apply a share intent.
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: alice,
        text: "Existing unsent note".into(),
    });
    assert!(app.tick_until(|_| lock(&saved_drafts).len() == 1));

    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/share/url?url=https%3A%2F%2Fcranpose.dev&text=Check+this".into(),
    ));
    app.client.tick();
    app.client
        .dispatch(ClientCommand::ApplyShareIntent { chat: alice });
    assert!(app.tick_until(|_| lock(&saved_drafts).len() == 2));
    assert_eq!(
        lock(&saved_drafts)[1],
        "Existing unsent note\nCheck this\nhttps://cranpose.dev"
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == alice)
            .and_then(|d| d.draft.as_deref()),
        Some("Existing unsent note\nCheck this\nhttps://cranpose.dev")
    );
    assert_eq!(app.client.snapshot_ref().active_chat, Some(alice));

    // 2. StartBot is sent and held; user opens a newer preview before StartBot returns.
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/slow_bot?start=late_token".into(),
    ));
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().deep_link_preview.preview,
            Some(DeepLinkPreview::BotStart { bot_id: 802, .. })
        )
    }));
    app.client
        .dispatch(ClientCommand::ConfirmBotStart { target_chat: None });
    assert!(app.tick_until(|_| *lock(&start_bot_seen) == 1));

    // Open a different preview while StartBot is still in flight.
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/proxy?server=10.0.0.2&port=8443&secret=ddother".into(),
    ));
    app.client.tick();
    assert!(matches!(
        app.client.snapshot_ref().deep_link_preview.preview,
        Some(DeepLinkPreview::Proxy { port: 8443, .. })
    ));

    // Flush the late StartBot response: MUST NOT close the Proxy preview or switch to ChatId::User(802)!
    app.client.dispatch(ClientCommand::PinDialog {
        chat: alice,
        pinned: true,
    });
    assert!(app.tick_until(|_| *lock(&flushed)));
    for _ in 0..8 {
        app.client.tick();
    }
    assert!(matches!(
        app.client.snapshot_ref().deep_link_preview.preview,
        Some(DeepLinkPreview::Proxy { port: 8443, .. })
    ));
    assert_eq!(app.client.snapshot_ref().active_chat, Some(alice));
}

#[test]
fn auction_links_use_one_public_slug_and_never_resolve_as_a_username() {
    use crangram_client::parse_telegram_link;
    for wrong in [
        "t.me/auction",
        "t.me/auction/12/post",
        "tg://stargift_auction?slug=x&slug=y",
        "tg://stargift_auction?slug=a%2Fb",
    ] {
        assert!(parse_telegram_link(wrong).is_none(), "{wrong}");
    }
    for slug in ["fair", "101", "Winter_Fair-2"] {
        let public = parse_telegram_link(&format!("https://t.me/auction/{slug}"));
        assert!(public.is_some());
        assert_eq!(
            public,
            parse_telegram_link(&format!("tg://stargift_auction?slug={slug}"))
        );
    }
}

#[test]
fn premium_gift_links_reject_extra_segments_and_hide_the_value_from_diagnostics() {
    use crangram_client::{TelegramDeepLink, parse_telegram_link};
    let link = parse_telegram_link("https://t.me/giftcode/Sample_1-X").expect("gift");
    assert!(matches!(link, TelegramDeepLink::GiftCode(_)));
    assert_eq!(
        Some(link.clone()),
        parse_telegram_link("tg://giftcode?slug=Sample_1-X")
    );
    assert!(!format!("{link:?}").contains("Sample_1-X"));
    for malformed in [
        "https://t.me/giftcode/",
        "https://t.me/giftcode/x/y",
        "tg://giftcode?slug=A&slug=B",
        "tg://giftcode?slug=a%2Fb",
    ] {
        assert!(parse_telegram_link(malformed).is_none());
    }
}

#[test]
fn gift_preview_is_read_only_and_marks_the_intended_account_and_prior_use() {
    use crangram_client::deep_link_preview::GiftRecipient;
    use crangram_tl::api::functions::payments::{ApplyGiftCode, CheckGiftCode};
    let mut app = SignedIn::new(|query| {
        assert!(ApplyGiftCode::from_bytes(query).is_err());
        let Ok(request) = CheckGiftCode::from_bytes(query) else {
            return Reply::Silence;
        };
        let used = match request.slug.as_str() {
            "SyntheticOne" => false,
            "SyntheticTwo" => true,
            _ => return Reply::Error(400, "GIFT_SLUG_INVALID".into()),
        };
        Reply::Result(checked_gift(used))
    });
    for (url, used, recipient) in [
        (
            "https://t.me/giftcode/SyntheticOne",
            false,
            GiftRecipient::CurrentAccount,
        ),
        (
            "tg://giftcode?slug=SyntheticTwo",
            true,
            GiftRecipient::Other(Some("Other".into())),
        ),
    ] {
        app.client
            .dispatch(ClientCommand::OpenTelegramLink(url.into()));
        assert!(app.tick_until(|c| c.snapshot_ref().deep_link_preview.preview.is_some()));
        let state = &app.client.snapshot_ref().deep_link_preview;
        assert!(state.raw_link.is_none());
        let Some(DeepLinkPreview::GiftCode {
            days,
            sender,
            recipient: actual,
            account_name: _,
            stage,
            giveaway,
        }) = &state.preview
        else {
            panic!("expected a checked gift");
        };
        assert_eq!(*days, 90);
        assert_eq!(sender.as_deref(), Some("Reader Club"));
        assert_eq!(actual, &recipient);
        assert_eq!(*giveaway, !used);
        assert_eq!(matches!(stage, GiftStage::Used), used);
        assert_eq!(matches!(stage, GiftStage::Ready(_)), !used);
        app.client.dispatch(ClientCommand::CloseDeepLinkPreview);
        app.client.tick();
        assert!(!app.client.snapshot_ref().deep_link_preview.is_open());
    }
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "tg://giftcode?slug=Unavailable".into(),
    ));
    assert!(app.tick_until(|c| c.snapshot_ref().deep_link_preview.error.is_some()));
    let state = &app.client.snapshot_ref().deep_link_preview;
    assert!(state.preview.is_none() && !state.loading && state.raw_link.is_none());
    assert_eq!(
        state.error.as_deref(),
        Some("Telegram could not verify this gift code.")
    );
}

pub(super) fn checked_gift(used: bool) -> Vec<u8> {
    types::payments::CheckedGiftCode {
        via_giveaway: !used,
        from_id: Some(enums::Peer::Channel(types::PeerChannel { channel_id: 42 })),
        giveaway_msg_id: None,
        to_id: Some(if used { 83 } else { super::support::ACCOUNT }),
        date: 1700000000,
        days: 90,
        used_date: used.then_some(1700000001),
        chats: vec![sample_channel(42, 482, "Reader Club", None)],
        users: vec![sample_user(83, 987, "Other", None, false)],
    }
    .to_bytes()
}

#[test]
fn a_late_gift_response_cannot_replace_a_newer_share_preview() {
    use crangram_tl::api::functions::{messages::SetTyping, payments::CheckGiftCode};
    let held = Arc::new(Mutex::new(false));
    let received = Arc::clone(&held);
    let mut app = SignedIn::new(move |query| {
        if CheckGiftCode::from_bytes(query).is_ok() {
            *lock(&received) = true;
            return Reply::Hold;
        }
        if SetTyping::from_bytes(query).is_ok() {
            *lock(&received) = false;
            return Reply::FlushOldestHeldResult(checked_gift(false));
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "tg://giftcode?slug=DelayedExample".into(),
    ));
    assert!(app.tick_until(|_| *lock(&held)));
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/share/url?url=https%3A%2F%2Fexample.org".into(),
    ));
    app.client
        .dispatch(ClientCommand::SendTyping(super::support::CHAT));
    assert!(app.tick_until(|_| !*lock(&held)));
    app.client.tick();
    let state = &app.client.snapshot_ref().deep_link_preview;
    assert!(matches!(
        state.preview,
        Some(DeepLinkPreview::ShareIntent { .. })
    ));
    assert!(state.error.is_none());
}

fn gift_update() -> Vec<u8> {
    let mut user = sample_user(super::support::ACCOUNT, 56, "Reader", None, false);
    if let enums::User::User(details) = &mut user {
        details.self_ = true;
        details.premium = true;
    }
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![user],
        chats: vec![],
        date: 1_700_000_042,
        seq: 4,
    }))
    .to_bytes()
}

fn open_gift(app: &mut SignedIn) -> GiftOffer {
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "tg://giftcode?slug=SyntheticGift".into(),
    ));
    assert!(app.tick_until(|c| c.snapshot_ref().deep_link_preview.preview.is_some()));
    let GiftStage::Ready(offer) = current_gift(app) else {
        panic!("expected an available gift")
    };
    offer
}

fn current_gift(app: &SignedIn) -> GiftStage {
    let state = &app.client.snapshot_ref().deep_link_preview;
    assert!(state.raw_link.is_none() && !format!("{state:?}").contains("SyntheticGift"));
    let Some(DeepLinkPreview::GiftCode { stage, .. }) = state.preview else {
        panic!("missing gift")
    };
    stage
}

fn decide(app: &mut SignedIn, offer: GiftOffer, decision: GiftDecision) {
    app.client
        .dispatch(ClientCommand::DecideGift { offer, decision });
    app.client.tick();
}

fn review_gift(app: &mut SignedIn, offer: GiftOffer) -> GiftOffer {
    decide(app, offer, GiftDecision::Review);
    let GiftStage::Confirm(confirm) = current_gift(app) else {
        panic!("expected confirmation")
    };
    confirm
}

#[test]
fn only_the_latest_confirmed_gift_can_apply_once_and_refresh_the_account() {
    use crangram_tl::api::functions::payments::{ApplyGiftCode, CheckGiftCode};
    let calls = Arc::new(Mutex::new(0));
    let seen = Arc::clone(&calls);
    let mut app = SignedIn::new(move |query| {
        if CheckGiftCode::from_bytes(query).is_ok() {
            return Reply::Result(checked_gift(false));
        }
        if crangram_tl::api::functions::help::GetAppConfig::from_bytes(query).is_ok() {
            return super::account_limits::config(&[
                ("dialogs_pinned_limit_default", 9.0),
                ("dialogs_pinned_limit_premium", 19.0),
            ]);
        }
        if let Ok(request) = ApplyGiftCode::from_bytes(query) {
            assert_eq!(request.slug, "SyntheticGift");
            *lock(&seen) += 1;
            return Reply::Result(gift_update());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadAccountLimits);
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().self_extended_profile.account_limits,
        crangram_client::AccountLimits::Available { premium: None, .. }
    )));
    let ready = open_gift(&mut app);
    decide(&mut app, ready, GiftDecision::Redeem);
    assert_eq!(current_gift(&app), GiftStage::Ready(ready));
    assert!(
        !app.client
            .snapshot_ref()
            .effects_dice_emoji
            .premium_effects_available
    );
    let first = review_gift(&mut app, ready);
    decide(&mut app, first, GiftDecision::Cancel);
    let GiftStage::Ready(next) = current_gift(&app) else {
        panic!("expected cancellation")
    };
    let second = review_gift(&mut app, next);
    decide(&mut app, first, GiftDecision::Redeem);
    decide(
        &mut app,
        GiftOffer {
            account: 83,
            ..second
        },
        GiftDecision::Redeem,
    );
    assert_eq!(current_gift(&app), GiftStage::Confirm(second));
    app.client.dispatch(ClientCommand::CloseDeepLinkPreview);
    app.client.tick();
    let ready = open_gift(&mut app);
    let last = review_gift(&mut app, ready);
    decide(&mut app, second, GiftDecision::Redeem);
    assert_eq!(current_gift(&app), GiftStage::Confirm(last));
    assert_eq!(*lock(&calls), 0);
    for _ in 0..2 {
        app.client.dispatch(ClientCommand::DecideGift {
            offer: last,
            decision: GiftDecision::Redeem,
        });
    }
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().deep_link_preview.preview,
        Some(DeepLinkPreview::GiftCode {
            stage: GiftStage::Redeemed,
            ..
        })
    )));
    assert_eq!(*lock(&calls), 1);
    assert!(!app.client.snapshot_ref().deep_link_preview.busy);
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .premium_effects_available
    );
    assert!(matches!(
        app.client
            .snapshot_ref()
            .self_extended_profile
            .account_limits,
        crangram_client::AccountLimits::Available {
            premium: Some(true),
            ..
        }
    ));
    assert!(
        app.client
            .snapshot_ref()
            .profile
            .as_ref()
            .is_some_and(|p| p.premium)
    );
}

#[test]
fn gift_failures_hide_codes_and_require_a_fresh_check() {
    use crangram_tl::api::functions::payments::{ApplyGiftCode, CheckGiftCode};
    for (answer, expected) in [
        (Reply::Error(400, "GIFT_SLUG_EXPIRED".into()), "expired"),
        (Reply::Error(400, "GIFT_SLUG_INVALID".into()), "invalid"),
        (
            Reply::Error(420, "PREMIUM_SUB_ACTIVE_UNTIL_1900000000".into()),
            "subscription ends",
        ),
        (Reply::Error(400, "SyntheticGift".into()), "Reopen"),
        (Reply::Result(Vec::new()), "Reopen"),
        (Reply::Disconnect, "Reopen"),
    ] {
        let mut response = Some(answer);
        let mut app = SignedIn::new(move |query| {
            if CheckGiftCode::from_bytes(query).is_ok() {
                return Reply::Result(checked_gift(false));
            }
            if ApplyGiftCode::from_bytes(query).is_ok() {
                return response.take().expect("no automatic retry");
            }
            Reply::Silence
        });
        let ready = open_gift(&mut app);
        let offer = review_gift(&mut app, ready);
        decide(&mut app, offer, GiftDecision::Redeem);
        assert!(app.tick_until(|c| c.snapshot_ref().deep_link_preview.error.is_some()));
        decide(&mut app, offer, GiftDecision::Redeem);
        let snapshot = app.client.snapshot_ref();
        let state = &snapshot.deep_link_preview;
        assert!(
            state
                .error
                .as_deref()
                .is_some_and(|message| message.contains(expected)),
            "{state:?}"
        );
        assert!(!state.busy && state.preview.is_none());
        assert!(!format!("{state:?}").contains("SyntheticGift"));
        assert!(
            !snapshot
                .status_banner
                .as_deref()
                .is_some_and(|message| message.contains("SyntheticGift"))
        );
    }
}

#[test]
fn late_gift_success_syncs_the_account_without_replacing_a_new_sheet() {
    use crangram_tl::api::functions::{
        messages::SetTyping,
        payments::{ApplyGiftCode, CheckGiftCode},
    };
    let held = Arc::new(Mutex::new(false));
    let received = Arc::clone(&held);
    let mut app = SignedIn::new(move |query| {
        if CheckGiftCode::from_bytes(query).is_ok() {
            let mut gift = types::payments::CheckedGiftCode::from_bytes(&checked_gift(false))
                .expect("checked gift");
            gift.to_id = Some(83);
            return Reply::Result(gift.to_bytes());
        }
        if ApplyGiftCode::from_bytes(query).is_ok() {
            assert!(!*lock(&received));
            *lock(&received) = true;
            return Reply::Hold;
        }
        if SetTyping::from_bytes(query).is_ok() {
            return Reply::FlushOldestHeldResult(gift_update());
        }
        Reply::Silence
    });
    let ready = open_gift(&mut app);
    let offer = review_gift(&mut app, ready);
    decide(&mut app, offer, GiftDecision::Redeem);
    assert!(app.tick_until(|_| *lock(&held)));
    assert_eq!(current_gift(&app), GiftStage::Redeeming);
    assert!(app.client.snapshot_ref().deep_link_preview.busy);
    decide(&mut app, offer, GiftDecision::Redeem);
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/share/url?url=https%3A%2F%2Fexample.org".into(),
    ));
    app.client
        .dispatch(ClientCommand::SendTyping(super::support::CHAT));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .profile
            .as_ref()
            .is_some_and(|profile| profile.premium)
    }));
    let state = &app.client.snapshot_ref().deep_link_preview;
    assert!(matches!(
        state.preview,
        Some(DeepLinkPreview::ShareIntent { .. })
    ));
    assert!(!state.busy && state.error.is_none());
}

#[test]
fn business_links_require_a_single_slug_in_both_url_forms() {
    use crangram_client::{TelegramDeepLink, parse_telegram_link};
    let expected = TelegramDeepLink::BusinessChat {
        slug: "abc-D_12".into(),
    };
    for link in ["https://t.me/m/abc-D_12", "tg://message?slug=abc-D_12"] {
        assert_eq!(parse_telegram_link(link).as_ref(), Some(&expected));
    }
    for link in [
        "https://t.me/m",
        "https://t.me/m/foo/bar",
        "tg://message?slug=",
        "tg://message?slug=one&slug=two",
    ] {
        assert!(parse_telegram_link(link).is_none(), "{link}");
    }
}

fn business_prefill() -> Vec<u8> {
    types::account::ResolvedBusinessChatLinks {
        peer: enums::Peer::User(types::PeerUser { user_id: 702 }),
        message: "👋 Hello".into(),
        entities: Some(vec![enums::MessageEntity::Bold(types::MessageEntityBold {
            offset: 3,
            length: 5,
        })]),
        chats: vec![],
        users: vec![sample_user(702, 7702, "Florist", None, false)],
    }
    .to_bytes()
}

#[test]
fn business_link_preserves_formatted_text_and_the_current_draft_without_sending() {
    use crangram_tl::api::functions::{account::ResolveBusinessChatLink, messages::SendMessage};
    let saved = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&saved);
    let mut app = SignedIn::new(move |query| {
        assert!(SendMessage::from_bytes(query).is_err());
        if let Ok(req) = ResolveBusinessChatLink::from_bytes(query) {
            assert_eq!(req.slug, "hello");
            return Reply::Result(business_prefill());
        }
        if let Ok(req) = SaveDraft::from_bytes(query) {
            lock(&record).push(req);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    let chat = ChatId::User(702);
    let open = |app: &mut SignedIn, previous: Option<u64>| {
        app.client.dispatch(ClientCommand::OpenTelegramLink(
            "tg://message?slug=hello".into(),
        ));
        assert!(app.tick_until(|c| matches!(&c.snapshot_ref().deep_link_preview.preview, Some(DeepLinkPreview::BusinessChat { preview_id, .. }) if Some(*preview_id) != previous)));
        let Some(DeepLinkPreview::BusinessChat {
            preview_id,
            chat: recipient,
            name,
            message,
        }) = &app.client.snapshot_ref().deep_link_preview.preview
        else {
            panic!("business chat")
        };
        assert_eq!(*recipient, chat);
        assert_eq!(name, "Florist");
        assert_eq!(message, "👋 **Hello**");
        *preview_id
    };
    let old = open(&mut app, None);
    assert!(lock(&saved).is_empty());
    let current = open(&mut app, Some(old));
    app.client
        .dispatch(ClientCommand::OpenBusinessDraft { preview_id: old });
    assert_ne!(app.client.snapshot_ref().active_chat, Some(chat));
    app.client.dispatch(ClientCommand::SaveDraft {
        chat,
        text: "Note  ".into(),
    });
    assert!(app.tick_until(|_| lock(&saved).len() == 1));
    app.client.dispatch(ClientCommand::OpenBusinessDraft {
        preview_id: current,
    });
    assert!(app.tick_until(|_| lock(&saved).len() == 2));
    assert_eq!(app.client.snapshot_ref().active_chat, Some(chat));
    assert_eq!(
        app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == chat)
            .and_then(|d| d.draft.as_deref()),
        Some("Note  \n👋 **Hello**")
    );
    assert!(
        app.client
            .snapshot_ref()
            .deep_link_preview
            .preview
            .is_none()
    );
    let latest = open(&mut app, Some(current));
    app.client
        .dispatch(ClientCommand::OpenBusinessDraft { preview_id: latest });
    app.client.tick();
    let saved = lock(&saved);
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[1].message, "Note  \n👋 Hello");
    assert!(
        matches!(saved[1].entities.as_deref(), Some([enums::MessageEntity::Bold(b)]) if b.offset == 10 && b.length == 5)
    );
}

#[test]
fn closing_a_business_preview_discards_late_resolution() {
    use crangram_tl::api::functions::{account::ResolveBusinessChatLink, messages::SetTyping};
    let held = Arc::new(Mutex::new(false));
    let received = Arc::clone(&held);
    let mut app = SignedIn::new(move |query| {
        if ResolveBusinessChatLink::from_bytes(query).is_ok() {
            *lock(&received) = true;
            return Reply::Hold;
        }
        if SetTyping::from_bytes(query).is_ok() {
            *lock(&received) = false;
            return Reply::FlushOldestHeldResult(business_prefill());
        }
        assert!(SaveDraft::from_bytes(query).is_err());
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/m/example".into(),
    ));
    assert!(app.tick_until(|_| *lock(&held)));
    app.client.dispatch(ClientCommand::CloseDeepLinkPreview);
    app.client
        .dispatch(ClientCommand::SendTyping(super::support::CHAT));
    assert!(app.tick_until(|_| !*lock(&held)));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .deep_link_preview
            .preview
            .is_none()
    );
    assert_eq!(
        app.client.snapshot_ref().active_chat,
        Some(super::support::CHAT)
    );
}

fn channel_invite(rejoin: bool, form: Option<i64>) -> enums::ChatInvite {
    enums::ChatInvite::ChatInvite(Box::new(types::ChatInvite {
        channel: true,
        broadcast: true,
        public: false,
        megagroup: false,
        request_needed: false,
        verified: false,
        scam: false,
        fake: false,
        can_refulfill_subscription: rejoin,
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
        subscription_form_id: form,
        bot_verification: None,
    }))
}

#[test]
fn a_subscriber_can_rejoin_without_a_second_charge() {
    use crangram_tl::api::functions::payments::SendStarsForm;
    let joins = Arc::new(Mutex::new(Vec::new()));
    let server = Arc::clone(&joins);
    let mut app = SignedIn::new(move |query| {
        if CheckChatInvite::from_bytes(query).is_ok() {
            return Reply::Result(channel_invite(true, None).to_bytes());
        }
        assert!(
            SendStarsForm::from_bytes(query).is_err(),
            "an existing subscription needs no new charge"
        );
        if let Ok(req) = ImportChatInvite::from_bytes(query) {
            lock(&server).push(req.hash);
            return Reply::Result(subscription_updates().to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/+RejoinInvite".into(),
    ));
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().deep_link_preview.preview,
        Some(DeepLinkPreview::PrivateInvite { .. })
    )));
    assert!(lock(&joins).is_empty());
    for hash in ["StaleInvite", "RejoinInvite", "RejoinInvite"] {
        app.client
            .dispatch(ClientCommand::ConfirmPrivateInviteJoin { hash: hash.into() });
    }
    assert!(
        app.tick_until(|c| c.snapshot_ref().active_chat == Some(ChatId::Channel(9003))),
        "rejoin should open the channel"
    );
    assert_eq!(*lock(&joins), ["RejoinInvite"]);
}

fn subscription_updates() -> enums::Updates {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![sample_channel(9003, 90030, "Paid Club", None)],
        date: 1_700_000_010,
        seq: 1,
    }))
}

fn current_subscription(app: &SignedIn) -> SubscriptionOffer {
    let Some(DeepLinkPreview::PrivateInvite {
        access: InviteAccess::Subscription(offer),
        ..
    }) = &app.client.snapshot_ref().deep_link_preview.preview
    else {
        panic!("expected a current subscription offer");
    };
    *offer
}

fn subscription_app(mut answer: impl FnMut() -> Reply + Send + 'static) -> SignedIn {
    let mut app = SignedIn::new(move |body| {
        use crangram_tl::api::functions::payments::SendStarsForm;
        if let Ok(req) = CheckChatInvite::from_bytes(body) {
            assert_eq!(req.hash, "PaidInvite");
            return Reply::Result(channel_invite(false, Some(777)).to_bytes());
        }
        assert!(
            ImportChatInvite::from_bytes(body).is_err(),
            "a subscription joins via its payment result"
        );
        if let Ok(req) = SendStarsForm::from_bytes(body) {
            assert_eq!(req.form_id, 777);
            let enums::InputInvoice::ChatInviteSubscription(invoice) = req.invoice else {
                panic!("wrong invoice")
            };
            assert_eq!(invoice.hash, "PaidInvite");
            return answer();
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/+PaidInvite".into(),
    ));
    assert!(app.tick_until(|c| c.snapshot_ref().deep_link_preview.preview.is_some()));
    app
}

fn act_on_offer(app: &mut SignedIn, offer: SubscriptionOffer, decision: SubscriptionDecision) {
    app.client
        .dispatch(ClientCommand::DecideSubscription { offer, decision });
    app.client.tick();
}

#[test]
fn a_paid_join_needs_the_current_review_and_opens_the_paid_channel_once() {
    use SubscriptionDecision::{Cancel, Review, Subscribe};
    let calls = Arc::new(Mutex::new(0));
    let server = Arc::clone(&calls);
    let mut app = subscription_app(move || {
        *lock(&server) += 1;
        Reply::Result(
            types::payments::PaymentResult {
                updates: subscription_updates(),
            }
            .to_bytes(),
        )
    });
    let start = current_subscription(&app);
    assert_eq!(start.price(), "500 Stars");
    assert_eq!(start.period.as_secs(), 2_592_000);
    assert!(!start.reviewing);
    act_on_offer(&mut app, start, Subscribe);
    act_on_offer(&mut app, start, Review);
    let old = current_subscription(&app);
    assert!(old.reviewing);
    act_on_offer(&mut app, old, Cancel);
    let returned = current_subscription(&app);
    assert!(!returned.reviewing);
    act_on_offer(&mut app, returned, Review);
    let current = current_subscription(&app);
    assert_ne!(current, old);
    for stale in [
        old,
        SubscriptionOffer {
            account: current.account + 1,
            ..current
        },
        SubscriptionOffer {
            period: std::time::Duration::from_secs(1),
            ..current
        },
    ] {
        act_on_offer(&mut app, stale, Subscribe);
    }
    assert_eq!(*lock(&calls), 0);
    act_on_offer(&mut app, current, Subscribe);
    act_on_offer(&mut app, current, Subscribe);
    assert!(app.tick_until(|c| c.snapshot_ref().active_chat == Some(ChatId::Channel(9003))));
    assert_eq!(*lock(&calls), 1);
    assert!(!app.client.snapshot_ref().deep_link_preview.is_open());
}

#[test]
fn a_failed_or_uncertain_subscription_requires_a_fresh_invite_check() {
    use SubscriptionDecision::{Review, Subscribe};
    for (reply, expected) in [
        (
            Reply::Error(400, "STARS_FORM_AMOUNT_MISMATCH".into()),
            "current subscription price",
        ),
        (Reply::Error(400, "BALANCE_TOO_LOW".into()), "more Stars"),
        (Reply::Result(vec![]), "before paying again"),
        (Reply::Disconnect, "before paying again"),
    ] {
        let mut answer = Some(reply);
        let mut app = subscription_app(move || answer.take().expect("one attempt per form"));
        let offer = current_subscription(&app);
        act_on_offer(&mut app, offer, Review);
        let review = current_subscription(&app);
        act_on_offer(&mut app, review, Subscribe);
        assert!(app.tick_until(|c| c.snapshot_ref().deep_link_preview.error.is_some()));
        let preview = &app.client.snapshot_ref().deep_link_preview;
        assert!(
            preview
                .error
                .as_deref()
                .is_some_and(|e| e.contains(expected)),
            "{:?}",
            preview.error
        );
        assert!(!preview.busy);
        assert!(matches!(
            preview.preview,
            Some(DeepLinkPreview::PrivateInvite {
                access: InviteAccess::Unavailable,
                ..
            })
        ));
        act_on_offer(&mut app, review, Subscribe);
        assert_ne!(
            app.client.snapshot_ref().active_chat,
            Some(ChatId::Channel(9003))
        );
    }
}

#[test]
fn an_incomplete_subscription_form_never_becomes_a_free_invite() {
    let mut app = SignedIn::new(|body| {
        assert!(ImportChatInvite::from_bytes(body).is_err());
        assert!(crangram_tl::api::functions::payments::SendStarsForm::from_bytes(body).is_err());
        if CheckChatInvite::from_bytes(body).is_ok() {
            return Reply::Result(channel_invite(false, None).to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenTelegramLink(
        "https://t.me/+IncompleteInvite".into(),
    ));
    assert!(app.tick_until(|c| c.snapshot_ref().deep_link_preview.preview.is_some()));
    app.client
        .dispatch(ClientCommand::ConfirmPrivateInviteJoin {
            hash: "IncompleteInvite".into(),
        });
    app.client.tick();
    assert!(matches!(
        app.client.snapshot_ref().deep_link_preview.preview,
        Some(DeepLinkPreview::PrivateInvite {
            access: InviteAccess::Unavailable,
            ..
        })
    ));
}
