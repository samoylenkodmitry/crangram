//! End-to-end client tests for sticker pack discovery, installation, removal,
//! favorites, recents, ordering, creation, and inline GIF search/save (`C07`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, CreateStickerPackDraft, GifSaveAction, StickerFavoriteAction,
    StickerSetMove,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn, blobs::lock};

fn sample_sticker_set(
    id: i64,
    access_hash: i64,
    title: &str,
    short_name: &str,
) -> types::StickerSet {
    types::StickerSet {
        archived: false,
        official: false,
        masks: false,
        emojis: false,
        text_color: false,
        channel_emoji_status: false,
        creator: false,
        installed_date: Some(1_700_000_000),
        id,
        access_hash,
        title: title.into(),
        short_name: short_name.into(),
        thumbs: None,
        thumb_dc_id: None,
        thumb_version: None,
        thumb_document_id: None,
        count: 4,
        hash: 1,
    }
}

fn sample_sticker_doc(id: i64, emoji: &str) -> enums::Document {
    enums::Document::Document(Box::new(types::Document {
        id,
        access_hash: id * 10,
        file_reference: vec![1, 2],
        date: 1_700_000_000,
        mime_type: "image/webp".into(),
        size: 1024,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes: vec![enums::DocumentAttribute::Sticker(
            types::DocumentAttributeSticker {
                mask: false,
                alt: emoji.into(),
                stickerset: enums::InputStickerSet::Empty(types::InputStickerSetEmpty),
                mask_coords: None,
            },
        )],
    }))
}

fn sample_gif_doc(id: i64) -> enums::Document {
    enums::Document::Document(Box::new(types::Document {
        id,
        access_hash: id * 10,
        file_reference: vec![3, 4],
        date: 1_700_000_000,
        mime_type: "video/mp4".into(),
        size: 4096,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes: vec![enums::DocumentAttribute::Video(Box::new(
            types::DocumentAttributeVideo {
                round_message: false,
                supports_streaming: true,
                nosound: true,
                duration: 2.0,
                w: 320,
                h: 240,
                preload_prefix_size: None,
                video_start_ts: None,
                video_codec: None,
            },
        ))],
    }))
}

fn sample_user(id: i64, access_hash: i64, first_name: &str, bot: bool) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: false,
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
        first_name: Some(first_name.into()),
        last_name: None,
        username: Some(first_name.to_ascii_lowercase()),
        phone: None,
        photo: None,
        status: None,
        bot_info_version: bot.then_some(1),
        restriction_reason: None,
        bot_inline_placeholder: bot.then(|| "Search GIFs".into()),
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

#[test]
fn sticker_packs_discover_search_install_reorder_uninstall_favorites_and_recents() {
    let installed_sets = Arc::new(Mutex::new(vec![
        sample_sticker_set(501, 11, "Cranberry", "cranberry"),
        sample_sticker_set(502, 22, "Rust Crabs", "rust_crabs"),
    ]));
    let fave_calls = Arc::new(Mutex::new(Vec::<(i64, bool)>::new()));
    let clear_recents_calls = Arc::new(Mutex::new(0usize));
    let read_featured_calls = Arc::new(Mutex::new(Vec::<Vec<i64>>::new()));
    let reorder_calls = Arc::new(Mutex::new(Vec::<Vec<i64>>::new()));
    let uninstall_calls = Arc::new(Mutex::new(Vec::<i64>::new()));

    let installed_srv = Arc::clone(&installed_sets);
    let fave_srv = Arc::clone(&fave_calls);
    let clear_srv = Arc::clone(&clear_recents_calls);
    let read_feat_srv = Arc::clone(&read_featured_calls);
    let reorder_srv = Arc::clone(&reorder_calls);
    let uninstall_srv = Arc::clone(&uninstall_calls);

    let mut app = SignedIn::new(move |query| {
        if functions::messages::GetAllStickers::from_bytes(query).is_ok() {
            let resp = enums::messages::AllStickers::AllStickers(types::messages::AllStickers {
                hash: 1,
                sets: lock(&installed_srv).clone(),
            });
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::messages::GetStickerSet::from_bytes(query) {
            let id = match req.stickerset {
                enums::InputStickerSet::Id(s) => s.id,
                _ => 501,
            };
            let resp =
                enums::messages::StickerSet::StickerSet(Box::new(types::messages::StickerSet {
                    set: sample_sticker_set(id, 11, "Cranberry", "cranberry"),
                    packs: vec![types::StickerPack {
                        emoticon: "🦀".into(),
                        documents: vec![9001],
                    }],
                    keywords: vec![],
                    documents: vec![sample_sticker_doc(9001, "🦀")],
                }));
            return Reply::Result(resp.to_bytes());
        }

        if functions::messages::GetFavedStickers::from_bytes(query).is_ok() {
            let resp =
                enums::messages::FavedStickers::FavedStickers(types::messages::FavedStickers {
                    hash: 1,
                    packs: vec![],
                    stickers: vec![sample_sticker_doc(9100, "🔥")],
                });
            return Reply::Result(resp.to_bytes());
        }

        if functions::messages::GetRecentStickers::from_bytes(query).is_ok() {
            let resp = enums::messages::RecentStickers::RecentStickers(Box::new(
                types::messages::RecentStickers {
                    hash: 1,
                    packs: vec![],
                    stickers: vec![sample_sticker_doc(9200, "🎉")],
                    dates: vec![1_700_000_000],
                },
            ));
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::messages::FaveSticker::from_bytes(query) {
            if let enums::InputDocument::InputDocument(doc) = req.id {
                lock(&fave_srv).push((doc.id, req.unfave));
            }
            return Reply::Result(true.to_bytes());
        }

        if functions::messages::ClearRecentStickers::from_bytes(query).is_ok() {
            *lock(&clear_srv) += 1;
            return Reply::Result(true.to_bytes());
        }

        if functions::messages::GetFeaturedStickers::from_bytes(query).is_ok() {
            let mut featured = sample_sticker_set(601, 61, "Space Cats", "space_cats");
            featured.installed_date = None;
            let resp = enums::messages::FeaturedStickers::FeaturedStickers(Box::new(
                types::messages::FeaturedStickers {
                    premium: false,
                    hash: 1,
                    count: 1,
                    sets: vec![enums::StickerSetCovered::StickerSetCovered(
                        types::StickerSetCovered {
                            set: featured,
                            cover: sample_sticker_doc(9601, "🐱"),
                        },
                    )],
                    unread: vec![601],
                },
            ));
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::messages::ReadFeaturedStickers::from_bytes(query) {
            lock(&read_feat_srv).push(req.id);
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = functions::messages::SearchStickerSets::from_bytes(query) {
            if req.q == "stale" {
                return Reply::Silence;
            }
            let mut found = sample_sticker_set(602, 62, "Neon Dogs", "neon_dogs");
            found.installed_date = None;
            let resp = enums::messages::FoundStickerSets::FoundStickerSets(
                types::messages::FoundStickerSets {
                    hash: 1,
                    sets: vec![enums::StickerSetCovered::StickerSetNoCovered(
                        types::StickerSetNoCovered { set: found },
                    )],
                },
            );
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::messages::InstallStickerSet::from_bytes(query) {
            if let enums::InputStickerSet::Id(s) = req.stickerset {
                lock(&installed_srv).push(sample_sticker_set(
                    s.id,
                    s.access_hash,
                    "Space Cats",
                    "space_cats",
                ));
            }
            let archived = sample_sticker_set(400, 40, "Old Pack", "old_pack");
            let resp = enums::messages::StickerSetInstallResult::Archive(
                types::messages::StickerSetInstallResultArchive {
                    sets: vec![enums::StickerSetCovered::StickerSetNoCovered(
                        types::StickerSetNoCovered { set: archived },
                    )],
                },
            );
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::messages::ReorderStickerSets::from_bytes(query) {
            lock(&reorder_srv).push(req.order);
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = functions::messages::UninstallStickerSet::from_bytes(query) {
            if let enums::InputStickerSet::Id(s) = req.stickerset {
                lock(&uninstall_srv).push(s.id);
                lock(&installed_srv).retain(|set| set.id != s.id);
            }
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    // Load installed sets, favorites, and recents.
    app.client.dispatch(ClientCommand::LoadStickerSets);
    app.client
        .dispatch(ClientCommand::LoadFavedAndRecentStickers);
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        s.expression_picker.sticker_sets.len() == 2
            && s.expression_picker.stickers.len() == 1
            && s.sticker_gif_catalog.faved_stickers.len() == 1
            && s.sticker_gif_catalog.recent_stickers.len() == 1
    }));

    // Favorite sticker 9001, then unfavorite 9100, and clear recents.
    app.client.dispatch(ClientCommand::FaveSticker {
        doc_id: 9001,
        access_hash: 90010,
        file_reference: vec![1, 2],
        action: StickerFavoriteAction::Add,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .sticker_gif_catalog
            .faved_stickers
            .iter()
            .any(|s| s.doc_id == 9001)
    }));

    app.client.dispatch(ClientCommand::FaveSticker {
        doc_id: 9100,
        access_hash: 91000,
        file_reference: vec![1, 2],
        action: StickerFavoriteAction::Remove,
    });
    assert!(app.tick_until(|c| {
        !c.snapshot_ref()
            .sticker_gif_catalog
            .faved_stickers
            .iter()
            .any(|s| s.doc_id == 9100)
    }));
    assert_eq!(lock(&fave_calls).as_slice(), &[(9001, false), (9100, true)]);

    app.client.dispatch(ClientCommand::ClearRecentStickers);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .sticker_gif_catalog
            .recent_stickers
            .is_empty()
    }));
    assert_eq!(*lock(&clear_recents_calls), 1);

    // Featured packs load and mark unread featured sets read.
    app.client.dispatch(ClientCommand::LoadFeaturedStickers);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .sticker_gif_catalog
            .featured_sets
            .iter()
            .any(|s| s.id == 601 && !s.installed && s.unread)
    }));
    assert!(app.tick_until(|_| !lock(&read_featured_calls).is_empty()));
    assert_eq!(lock(&read_featured_calls).as_slice(), &[vec![601]]);

    // Stale search superseded by newer query.
    app.client
        .dispatch(ClientCommand::SearchStickerSets("stale".into()));
    app.client
        .dispatch(ClientCommand::SearchStickerSets("dogs".into()));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .sticker_gif_catalog
            .search_sets
            .iter()
            .any(|s| s.id == 602 && s.title == "Neon Dogs")
    }));

    // Install featured pack 601 (handles StickerSetInstallResultArchive & reloads installed sets).
    app.client.dispatch(ClientCommand::InstallStickerSet {
        set_id: 601,
        access_hash: 61,
        short_name: "space_cats".into(),
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.sticker_gif_catalog.mutating_packs
            && s.expression_picker.sticker_sets.len() == 3
            && s.sticker_gif_catalog
                .featured_sets
                .iter()
                .any(|f| f.id == 601 && f.installed)
            && s.sticker_gif_catalog
                .status_message
                .as_deref()
                .is_some_and(|m| m.contains("archived"))
    }));

    // Reorder installed packs: move 502 up -> [502, 501, 601].
    app.client.dispatch(ClientCommand::MoveStickerSet {
        set_id: 502,
        direction: StickerSetMove::Up,
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.sticker_gif_catalog.mutating_packs
            && s.expression_picker.sticker_sets[0].id == 502
            && s.expression_picker.sticker_sets[1].id == 501
    }));
    assert_eq!(lock(&reorder_calls).as_slice(), &[vec![502, 501, 601]]);

    // Uninstall pack 601 -> removed from installed sets and marked uninstalled in featured.
    app.client.dispatch(ClientCommand::UninstallStickerSet {
        set_id: 601,
        access_hash: 61,
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.sticker_gif_catalog.mutating_packs
            && !s.expression_picker.sticker_sets.iter().any(|p| p.id == 601)
            && s.sticker_gif_catalog
                .featured_sets
                .iter()
                .any(|f| f.id == 601 && !f.installed)
    }));
    assert_eq!(lock(&uninstall_calls).as_slice(), &[601]);
}

#[test]
fn sticker_pack_creation_gif_search_save_unsave_and_home_dc_migration() {
    let created_sets = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let saved_gif_calls = Arc::new(Mutex::new(Vec::<(i64, bool)>::new()));
    let inline_sends = Arc::new(Mutex::new(Vec::<(i64, String)>::new()));
    let gif_offsets = Arc::new(Mutex::new(Vec::<String>::new()));
    let migrate_once = Arc::new(Mutex::new(true));

    let created_srv = Arc::clone(&created_sets);
    let save_gif_srv = Arc::clone(&saved_gif_calls);
    let send_srv = Arc::clone(&inline_sends);
    let offset_srv = Arc::clone(&gif_offsets);
    let migrate_srv = Arc::clone(&migrate_once);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                    pinned: false,
                    unread_mark: false,
                    view_forum_as_messages: false,
                    spam: false,
                    peer: enums::Peer::User(types::PeerUser { user_id: 77 }),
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
                }))],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(77, 770, "Alice", false)],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if functions::upload::SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }

        if functions::messages::UploadMedia::from_bytes(query).is_ok() {
            let media = enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
                nopremium: false,
                spoiler: false,
                video: false,
                round: false,
                voice: false,
                document: Some(sample_sticker_doc(9801, "🦀")),
                alt_documents: None,
                video_cover: None,
                video_timestamp: None,
                ttl_seconds: None,
            }));
            return Reply::Result(media.to_bytes());
        }

        if let Ok(req) = functions::stickers::CreateStickerSet::from_bytes(query) {
            lock(&created_srv).push((req.title.clone(), req.short_name.clone()));
            let resp =
                enums::messages::StickerSet::StickerSet(Box::new(types::messages::StickerSet {
                    set: sample_sticker_set(801, 81, &req.title, &req.short_name),
                    packs: vec![types::StickerPack {
                        emoticon: "🦀".into(),
                        documents: vec![9801],
                    }],
                    keywords: vec![],
                    documents: vec![sample_sticker_doc(9801, "🦀")],
                }));
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::contacts::ResolveUsername::from_bytes(query)
            && req.username == "gif"
        {
            let resolved = types::contacts::ResolvedPeer {
                peer: enums::Peer::User(types::PeerUser { user_id: 140267078 }),
                chats: vec![],
                users: vec![sample_user(140267078, 9991, "gif", true)],
            };
            return Reply::Result(resolved.to_bytes());
        }

        if let Ok(req) = functions::messages::GetInlineBotResults::from_bytes(query) {
            lock(&offset_srv).push(req.offset.clone());
            let (id, doc_id, next_offset) = if req.offset.is_empty() {
                ("gif_1", 7001, Some("page2".into()))
            } else {
                ("gif_2", 7002, None)
            };
            let resp = types::messages::BotResults {
                gallery: true,
                query_id: 555_111,
                next_offset,
                switch_pm: None,
                switch_webview: None,
                results: vec![enums::BotInlineResult::BotInlineMediaResult(Box::new(
                    types::BotInlineMediaResult {
                        id: id.into(),
                        r#type: "gif".into(),
                        photo: None,
                        document: Some(sample_gif_doc(doc_id)),
                        title: Some(format!("Funny {id}")),
                        description: None,
                        send_message: enums::BotInlineMessage::MediaAuto(
                            types::BotInlineMessageMediaAuto {
                                invert_media: false,
                                message: String::new(),
                                entities: None,
                                reply_markup: None,
                            },
                        ),
                    },
                ))],
                cache_time: 60,
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::messages::SaveGif::from_bytes(query) {
            if let enums::InputDocument::InputDocument(doc) = req.id {
                lock(&save_gif_srv).push((doc.id, req.unsave));
            }
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = functions::messages::SendInlineBotResult::from_bytes(query) {
            lock(&send_srv).push((req.query_id, req.id));
            let empty = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![],
                users: vec![],
                chats: vec![],
                date: 1_700_000_500,
                seq: 2,
            }));
            return Reply::Result(empty.to_bytes());
        }

        if functions::messages::GetFeaturedStickers::from_bytes(query).is_ok() {
            let mut do_migrate = lock(&migrate_srv);
            if *do_migrate {
                *do_migrate = false;
                return Reply::Error(303, "USER_MIGRATE_3".into());
            }
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));

    // 1. Invalid short_name rejected locally without uploading or calling RPCs.
    app.client
        .dispatch(ClientCommand::CreateStickerPack(CreateStickerPackDraft {
            title: "Bad Pack".into(),
            short_name: "123__invalid".into(),
            emoji: "🦀".into(),
            file_name: "s.webp".into(),
            bytes: vec![1, 2, 3],
        }));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .sticker_gif_catalog
            .error
            .is_some()
    );
    assert!(lock(&created_sets).is_empty());

    // 2. Valid sticker pack creation uploads parts -> messages.uploadMedia -> stickers.createStickerSet.
    app.client
        .dispatch(ClientCommand::CreateStickerPack(CreateStickerPackDraft {
            title: "My Crabs".into(),
            short_name: "my_crabs_by_bot".into(),
            emoji: "🦀".into(),
            file_name: "crab.webp".into(),
            bytes: vec![0x52, 0x49, 0x46, 0x46, 0x00, 0x01],
        }));
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.sticker_gif_catalog.mutating_packs
            && s.expression_picker
                .sticker_sets
                .first()
                .is_some_and(|p| p.id == 801 && p.title == "My Crabs")
            && s.expression_picker.selected_set_id == Some(801)
    }));
    assert_eq!(
        lock(&created_sets).as_slice(),
        &[("My Crabs".into(), "my_crabs_by_bot".into())]
    );

    // 3. Secret chats refuse GIF search cleanly.
    app.client.dispatch(ClientCommand::SearchGifs {
        chat: ChatId::Secret(99),
        query: "cat".into(),
        offset: String::new(),
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .sticker_gif_catalog
            .error
            .as_deref()
            .is_some_and(|e| e.contains("secret"))
    );

    // 4. Search @gif in cloud chat (resolves @gif -> page 1 -> paginate page 2).
    app.client.dispatch(ClientCommand::SearchGifs {
        chat: CHAT,
        query: "cat".into(),
        offset: String::new(),
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.sticker_gif_catalog.loading_gif_search
            && s.sticker_gif_catalog.gif_search_results.len() == 1
            && s.sticker_gif_catalog.gif_next_offset.as_deref() == Some("page2")
    }));

    app.client.dispatch(ClientCommand::SearchGifs {
        chat: CHAT,
        query: "cat".into(),
        offset: "page2".into(),
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.sticker_gif_catalog.loading_gif_search
            && s.sticker_gif_catalog.gif_search_results.len() == 2
            && s.sticker_gif_catalog.gif_next_offset.is_none()
    }));
    assert_eq!(lock(&gif_offsets).as_slice(), &["", "page2"]);

    // 5. Save and unsave a discovered GIF, and send inline GIF result.
    app.client.dispatch(ClientCommand::SaveGif {
        doc_id: 7001,
        access_hash: 70010,
        file_reference: vec![3, 4],
        action: GifSaveAction::Save,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .expression_picker
            .saved_gifs
            .iter()
            .any(|g| g.doc_id == 7001)
    }));

    app.client.dispatch(ClientCommand::SaveGif {
        doc_id: 7001,
        access_hash: 70010,
        file_reference: vec![3, 4],
        action: GifSaveAction::Remove,
    });
    assert!(app.tick_until(|c| {
        !c.snapshot_ref()
            .expression_picker
            .saved_gifs
            .iter()
            .any(|g| g.doc_id == 7001)
    }));
    assert_eq!(
        lock(&saved_gif_calls).as_slice(),
        &[(7001, false), (7001, true)]
    );

    app.client.dispatch(ClientCommand::SendInlineGif {
        chat: CHAT,
        query_id: 555_111,
        result_id: "gif_1".into(),
        reply_to_id: None,
    });
    assert!(app.tick_until(|_| lock(&inline_sends).len() == 1));
    assert_eq!(
        lock(&inline_sends).as_slice(),
        &[(555_111, "gif_1".to_owned())]
    );

    // 6. Home DC migration clears loading_discovery via auth::migrate_home_dc.
    app.client.dispatch(ClientCommand::LoadFeaturedStickers);
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_dc_id == 3
            && !c.snapshot_ref().sticker_gif_catalog.loading_discovery
    }));
}

fn edited_animation(doc_id: i64) -> ClientCommand {
    ClientCommand::SendEditedGif {
        target: crangram_client::client::DraftTarget {
            chat: ChatId::User(super::media_editor::PEER_USER_ID),
            topic_id: None,
        },
        request: crangram_client::EditedGifRequest {
            doc_id,
            caption: "**Original** animation".into(),
            placement: crangram_client::CaptionPlacement::Above,
            spoiler: crangram_client::MediaSpoilerMode::Spoiler,
            reply: None,
            delivery: crangram_client::SendDeliveryMode::Silent,
            effect_id: None,
        },
    }
}

#[test]
fn a_captioned_gif_uses_the_original_document_without_uploading_a_thumbnail() {
    use crangram_client::client::DispatchFeedback;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&sent);
    let mut app = super::media_editor::photo_session(move |query| {
        if functions::messages::GetSavedGifs::from_bytes(query).is_ok() {
            return Reply::Result(
                types::messages::SavedGifs {
                    hash: 1,
                    gifs: vec![sample_gif_doc(901)],
                }
                .to_bytes(),
            );
        }
        assert!(functions::upload::SaveFilePart::from_bytes(query).is_err());
        if let Ok(request) = functions::messages::SendMedia::from_bytes(query) {
            lock(&record).push(request);
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::LoadSavedGifs);
    assert!(app.tick_until(|c| !c.snapshot_ref().expression_picker.saved_gifs.is_empty()));
    assert_eq!(
        app.client.dispatch_with_feedback(edited_animation(902)),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client.dispatch_with_feedback(edited_animation(901)),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|_| !lock(&sent).is_empty()));
    let sent = lock(&sent);
    assert_eq!(sent.len(), 1);
    let request = &sent[0];
    assert!(request.silent && request.invert_media && !request.clear_draft);
    assert_eq!(request.message, "Original animation");
    assert_eq!(request.entities.as_ref().expect("bold caption").len(), 1);
    let enums::InputMedia::Document(media) = &request.media else {
        panic!("expected the original animation")
    };
    assert!(media.spoiler);
    let enums::InputDocument::InputDocument(doc) = &media.id else {
        panic!("expected a document reference")
    };
    assert_eq!(doc.id, 901);
    assert_eq!(doc.access_hash, 9010);
    assert_eq!(doc.file_reference, [3, 4]);
}
