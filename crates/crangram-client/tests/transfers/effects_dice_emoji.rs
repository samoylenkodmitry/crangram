//! Offline integration tests for custom emoji pack search, animated reaction bursts,
//! message effects (free vs Premium lock), and interactive dice (`C08`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, MessageAttachment, ReactionKind, decode_dice_outcome,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{
            GetAvailableEffects, GetCustomEmojiDocuments, GetDialogs, GetEmojiStickers,
            GetFeaturedEmojiStickers, GetHistory, InstallStickerSet, SearchCustomEmoji,
            SearchEmojiStickerSets, SendMedia, SendMessage, SendReaction, UninstallStickerSet,
        },
        types,
    },
};

use super::support::{
    Reply, SignedIn,
    blobs::lock,
    user::{UserRole, user_peer},
};

const PEER_USER_ID: i64 = 5_100_200;
const PEER_ACCESS_HASH: i64 = 77_333;
const FREE_EFFECT_ID: i64 = 5159385139981059251;
const PREMIUM_EFFECT_ID: i64 = 5159385139981059999;

fn empty_notify_settings() -> types::PeerNotifySettings {
    types::PeerNotifySettings {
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
    }
}

fn dialogs_reply() -> Reply {
    Reply::Result(
        enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
            dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                pinned: false,
                unread_mark: false,
                view_forum_as_messages: false,
                spam: false,
                peer: enums::Peer::User(types::PeerUser {
                    user_id: PEER_USER_ID,
                }),
                top_message: 10,
                read_inbox_max_id: 0,
                read_outbox_max_id: 0,
                unread_count: 0,
                unread_mentions_count: 0,
                unread_reactions_count: 0,
                unread_poll_votes_count: 0,
                notify_settings: empty_notify_settings(),
                pts: None,
                draft: None,
                folder_id: None,
                ttl_period: None,
            }))],
            messages: vec![],
            chats: vec![],
            users: vec![
                user_peer(1, 111, UserRole::FreeAccount),
                user_peer(PEER_USER_ID, PEER_ACCESS_HASH, UserRole::Contact),
            ],
            topics: None,
        }))
        .to_bytes(),
    )
}

fn sample_message(
    id: i32,
    out: bool,
    text: &str,
    media: Option<enums::MessageMedia>,
    effect: Option<i64>,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out,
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
        from_id: Some(enums::Peer::User(types::PeerUser {
            user_id: if out { 1 } else { PEER_USER_ID },
        })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::User(types::PeerUser {
            user_id: PEER_USER_ID,
        }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        guestchat_via_from: None,
        reply_to: None,
        date: 1_700_000_000 + id,
        message: text.into(),
        media,
        reply_markup: None,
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
        effect,
        factcheck: None,
        report_delivery_until_date: None,
        paid_message_stars: None,
        suggested_post: None,
        schedule_repeat_period: None,
        summary_from_language: None,
        rich_message: None,
    }))
}

fn sample_sticker_set(id: i64, title: &str, short_name: &str, count: i32) -> types::StickerSet {
    types::StickerSet {
        archived: false,
        official: false,
        masks: false,
        emojis: true,
        text_color: false,
        channel_emoji_status: false,
        creator: false,
        installed_date: None,
        id,
        access_hash: id * 10,
        title: title.into(),
        short_name: short_name.into(),
        thumbs: None,
        thumb_dc_id: None,
        thumb_version: None,
        thumb_document_id: None,
        count,
        hash: 42,
    }
}

pub(super) fn custom_emoji_doc(id: i64, alt: &str) -> enums::Document {
    enums::Document::Document(Box::new(types::Document {
        id,
        access_hash: id * 3,
        file_reference: vec![1, 2],
        date: 1_700_000_000,
        mime_type: "image/webp".into(),
        size: 128,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes: vec![enums::DocumentAttribute::CustomEmoji(
            types::DocumentAttributeCustomEmoji {
                free: true,
                text_color: false,
                alt: alt.into(),
                stickerset: enums::InputStickerSet::Empty(types::InputStickerSetEmpty),
            },
        )],
    }))
}

#[test]
fn effect_preview_rejects_short_and_long_responses_before_a_successful_retry() {
    use crangram_client::media::{CacheLookup, DownloadTarget, MediaQueue};

    let mut queue = MediaQueue::new();
    let sample = b"sample preview";
    for size in [sample.len() - 1, sample.len() + 1, sample.len()] {
        queue.enqueue_download_with_cache(
            "effect_sticker_21".into(),
            DownloadTarget::EffectSticker {
                file: crangram_client::media::EffectFile::Preview,
                doc_id: 21,
                access_hash: 31,
                file_reference: vec![1, 2],
                dc_id: 2,
                size: sample.len(),
            },
            CacheLookup::MemoryOnly,
        );
        let part = queue.next_download_part().expect("new or retried transfer");
        let file = types::upload::File {
            r#type: enums::storage::FileType::FileUnknown(types::storage::FileUnknown {}),
            mtime: 0,
            bytes: vec![1; size],
        };
        queue.on_download_result(part.job_id, enums::upload::File::File(file));
        if size == sample.len() {
            let done = queue.pop_completed_download().expect("complete preview");
            assert_eq!(done.bytes.len(), sample.len());
            assert!(queue.pop_failed_download().is_none());
        } else {
            assert!(queue.pop_completed_download().is_none());
            assert!(matches!(
                queue.pop_failed_download(),
                Some(DownloadTarget::EffectSticker { doc_id: 21, .. })
            ));
        }
    }
}

#[test]
fn the_picker_fetches_only_the_visible_preview_document_and_reuses_it() {
    use crangram_client::EffectPreview;
    use crangram_tl::api::functions::upload::GetFile;

    const DATA: &[u8] = b"sample preview";
    let downloads = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&downloads);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            return dialogs_reply();
        }
        if let Ok(request) = GetAvailableEffects::from_bytes(query) {
            if request.hash == 1 {
                return Reply::Result(types::messages::AvailableEffectsNotModified.to_bytes());
            }
            let documents = [21, 22, 23, 24]
                .into_iter()
                .map(|id| {
                    let mut doc = custom_emoji_doc(id, "🔥");
                    let enums::Document::Document(sticker) = &mut doc else {
                        panic!("sticker")
                    };
                    sticker.mime_type = if id == 23 {
                        "video/webm"
                    } else {
                        "application/x-tgsticker"
                    }
                    .into();
                    sticker.size = if id == 24 {
                        64 * 1024 + 1
                    } else {
                        DATA.len() as i64
                    };
                    doc
                })
                .collect();
            return Reply::Result(
                types::messages::AvailableEffects {
                    hash: 1,
                    effects: [21, 23, 24]
                        .into_iter()
                        .map(|id| types::AvailableEffect {
                            id: FREE_EFFECT_ID + id,
                            emoticon: "🔥".into(),
                            premium_required: false,
                            static_icon_id: None,
                            effect_sticker_id: id,
                            effect_animation_id: Some(22),
                        })
                        .collect(),
                    documents,
                }
                .to_bytes(),
            );
        }
        if let Ok(request) = GetFile::from_bytes(query) {
            let enums::InputFileLocation::InputDocumentFileLocation(location) = request.location
            else {
                return Reply::Silence;
            };
            lock(&requests).push(location.id);
            assert!(location.thumb_size.is_empty());
            assert_eq!(location.file_reference, [1, 2]);
            return super::support::file(DATA.to_vec());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    assert!(app.tick_until(|c| {
        !c.snapshot_ref()
            .effects_dice_emoji
            .available_effects
            .is_empty()
    }));
    assert!(lock(&downloads).is_empty());
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .previews
            .get(&21),
        Some(&EffectPreview::Available)
    );
    assert_eq!(
        app.client.snapshot_ref().effects_dice_emoji.previews.len(),
        1
    );
    for id in [22, 23, 24, 21, 21] {
        app.client.dispatch(ClientCommand::LoadEffectPreview(id));
    }
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().effects_dice_emoji.previews.get(&21),
        Some(EffectPreview::Ready(bytes)) if bytes.as_slice() == DATA
    )));
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    app.client.dispatch(ClientCommand::LoadEffectPreview(21));
    app.client.tick();
    assert_eq!(*lock(&downloads), [21]);
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        None
    );
}

#[test]
fn interactive_dice_sends_decodes_and_effects_enforce_free_vs_premium_and_bursts() {
    let sent_dice_emoticons = Arc::new(Mutex::new(Vec::<String>::new()));
    let sent_text_effects = Arc::new(Mutex::new(Vec::<Option<i64>>::new()));
    let effects_hashes = Arc::new(Mutex::new(Vec::<i32>::new()));

    let sd_c = Arc::clone(&sent_dice_emoticons);
    let se_c = Arc::clone(&sent_text_effects);
    let eh_c = Arc::clone(&effects_hashes);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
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
            return dialogs_reply();
        }
        if GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![sample_message(
                        10,
                        false,
                        "Congrats!",
                        None,
                        Some(FREE_EFFECT_ID),
                    )],
                    topics: vec![],
                    chats: vec![],
                    users: vec![user_peer(PEER_USER_ID, PEER_ACCESS_HASH, UserRole::Contact)],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = GetAvailableEffects::from_bytes(body) {
            lock(&eh_c).push(req.hash);
            if req.hash == 777 {
                return Reply::Result(
                    enums::messages::AvailableEffects::NotModified(
                        types::messages::AvailableEffectsNotModified,
                    )
                    .to_bytes(),
                );
            }
            return Reply::Result(
                enums::messages::AvailableEffects::AvailableEffects(
                    types::messages::AvailableEffects {
                        hash: 777,
                        effects: vec![
                            types::AvailableEffect {
                                premium_required: false,
                                id: FREE_EFFECT_ID,
                                emoticon: "🔥".into(),
                                static_icon_id: None,
                                effect_sticker_id: 9001,
                                effect_animation_id: Some(9002),
                            },
                            types::AvailableEffect {
                                premium_required: true,
                                id: PREMIUM_EFFECT_ID,
                                emoticon: "👑".into(),
                                static_icon_id: None,
                                effect_sticker_id: 9003,
                                effect_animation_id: None,
                            },
                        ],
                        documents: vec![],
                    },
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = SendMedia::from_bytes(body)
            && let enums::InputMedia::Dice(dice) = &req.media
        {
            lock(&sd_c).push(dice.emoticon.clone());
            let rolled_value = if dice.emoticon == "🎰" { 64 } else { 6 };
            let msg = sample_message(
                42,
                true,
                "",
                Some(enums::MessageMedia::Dice(types::MessageMediaDice {
                    value: rolled_value,
                    emoticon: dice.emoticon.clone(),
                    game_outcome: None,
                })),
                req.effect,
            );
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::NewMessage(types::UpdateNewMessage {
                        message: msg,
                        pts: 20,
                        pts_count: 1,
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_042,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = SendMessage::from_bytes(body) {
            lock(&se_c).push(req.effect);
            return Reply::Result(
                enums::Updates::UpdateShortSentMessage(Box::new(types::UpdateShortSentMessage {
                    out: true,
                    id: 50,
                    pts: 21,
                    pts_count: 1,
                    date: 1_700_000_050,
                    media: None,
                    entities: None,
                    ttl_period: None,
                }))
                .to_bytes(),
            );
        }
        if SendReaction::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_060,
                    seq: 2,
                }))
                .to_bytes(),
            );
        }
        Reply::unknown()
    });

    let peer = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(ClientCommand::OpenChat(Some(peer)));
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));

    // Incoming history message effect is recorded.
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .active_chat_message_effects
            .contains(&(10, FREE_EFFECT_ID))
    );

    app.client.dispatch(ClientCommand::ReplayMessageEffect {
        chat: peer,
        message_id: 10,
        effect_id: PREMIUM_EFFECT_ID,
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .active_effect_burst
            .is_none()
    );

    // Load available effects & verify hash caching on reload.
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    assert!(app.tick_until(|c| c.snapshot_ref().effects_dice_emoji.available_effects.len() == 2));
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    assert!(app.tick_until(|_| lock(&effects_hashes).as_slice() == [0, 777]));

    // A stale catalog item must never become a Telegram effect on the next send.
    app.client
        .dispatch(ClientCommand::SelectMessageEffect(Some(FREE_EFFECT_ID + 1)));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        None
    );

    // Premium effect must be rejected on non-Premium account.
    app.client
        .dispatch(ClientCommand::SelectMessageEffect(Some(PREMIUM_EFFECT_ID)));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        None
    );
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Premium"))
    );

    // Arm free effect, send text, confirm SendMessage.effect carried it and cleared arm state.
    app.client
        .dispatch(ClientCommand::SelectMessageEffect(Some(FREE_EFFECT_ID)));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        Some(FREE_EFFECT_ID)
    );
    // A second private conversation must not reuse or consume the first selection.
    let saved = ChatId::User(1);
    app.client.dispatch(ClientCommand::OpenChat(Some(saved)));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_chat, Some(saved));
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        None
    );
    app.client.dispatch(ClientCommand::SendText {
        chat: saved,
        text: "Ordinary message".into(),
        entities: Vec::new(),
        reply_to_id: None,
        delivery_mode: Default::default(),
        quote: None,
        preview: Default::default(),
    });
    assert!(app.tick_until(|_| !lock(&sent_text_effects).is_empty()));
    assert_eq!(lock(&sent_text_effects).as_slice(), [None]);
    app.client.dispatch(ClientCommand::OpenChat(Some(peer)));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        Some(FREE_EFFECT_ID)
    );
    app.client.dispatch(ClientCommand::SendText {
        chat: peer,
        text: "Boom!".into(),
        entities: Vec::new(),
        reply_to_id: None,
        delivery_mode: Default::default(),
        quote: None,
        preview: Default::default(),
    });
    assert!(app.tick_until(|_| lock(&sent_text_effects).len() == 2));
    assert_eq!(
        lock(&sent_text_effects).as_slice(),
        [None, Some(FREE_EFFECT_ID)]
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        None
    );

    // Replay effect burst + animated reaction burst.
    app.client.dispatch(ClientCommand::ReplayMessageEffect {
        chat: peer,
        message_id: 10,
        effect_id: FREE_EFFECT_ID,
    });
    app.client.dispatch(ClientCommand::ToggleReaction {
        chat: peer,
        message_id: 10,
        reaction: ReactionKind::Emoji("🔥".into()),
    });
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .active_effect_burst
            .as_ref()
            .map(|b| (b.message_id, b.emoticon.as_str())),
        Some((10, "🔥"))
    );
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .active_reaction_bursts
            .iter()
            .any(|b| b.message_id == 10 && b.emoji == "🔥")
    );

    // Send interactive slot-machine dice and verify jackpot decoding.
    app.client.dispatch(ClientCommand::SendDice {
        chat: peer,
        emoticon: "🎰".into(),
        reply_to_id: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            matches!(
                &m.attachment,
                Some(MessageAttachment::Dice { emoticon, value: 64 }) if emoticon == "🎰"
            )
        })
    }));
    assert_eq!(lock(&sent_dice_emoticons).as_slice(), ["🎰"]);
    let jackpot = decode_dice_outcome("🎰", 64);
    assert!(jackpot.is_win);
    assert_eq!(jackpot.label, "777 Jackpot!");
    assert_eq!(jackpot.slot_reels, Some(["7️⃣", "7️⃣", "7️⃣"]));
}

#[test]
fn custom_emoji_pack_search_stale_guard_emoticon_lookup_and_install_uninstall() {
    let installed_calls = Arc::new(Mutex::new(Vec::<i64>::new()));
    let uninstalled_calls = Arc::new(Mutex::new(Vec::<i64>::new()));
    let ic = Arc::clone(&installed_calls);
    let uc = Arc::clone(&uninstalled_calls);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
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
            return dialogs_reply();
        }
        if GetEmojiStickers::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::AllStickers::AllStickers(types::messages::AllStickers {
                    hash: 11,
                    sets: vec![sample_sticker_set(100, "Installed Pack", "inst_pack", 20)],
                })
                .to_bytes(),
            );
        }
        if GetFeaturedEmojiStickers::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::FeaturedStickers::FeaturedStickers(Box::new(
                    types::messages::FeaturedStickers {
                        premium: false,
                        hash: 22,
                        count: 1,
                        sets: vec![enums::StickerSetCovered::StickerSetMultiCovered(
                            types::StickerSetMultiCovered {
                                set: sample_sticker_set(200, "Featured Glow", "feat_glow", 15),
                                covers: vec![custom_emoji_doc(901, "✨")],
                            },
                        )],
                        unread: vec![],
                    },
                ))
                .to_bytes(),
            );
        }
        if let Ok(req) = SearchEmojiStickerSets::from_bytes(body) {
            if req.q == "old" {
                // Hold the older search query so the newer query answers first.
                return Reply::Hold;
            }
            if req.q == "flush" {
                let stale = enums::messages::FoundStickerSets::FoundStickerSets(
                    types::messages::FoundStickerSets {
                        hash: 1,
                        sets: vec![enums::StickerSetCovered::StickerSetNoCovered(
                            types::StickerSetNoCovered {
                                set: sample_sticker_set(999, "Stale Pack", "stale_pack", 5),
                            },
                        )],
                    },
                )
                .to_bytes();
                return Reply::FlushOldestHeldResult(stale);
            }
            return Reply::Result(
                enums::messages::FoundStickerSets::FoundStickerSets(
                    types::messages::FoundStickerSets {
                        hash: 33,
                        sets: vec![enums::StickerSetCovered::StickerSetCovered(
                            types::StickerSetCovered {
                                set: sample_sticker_set(300, "Neon Cats", "neon_cats", 12),
                                cover: custom_emoji_doc(902, "🐱"),
                            },
                        )],
                    },
                )
                .to_bytes(),
            );
        }
        if SearchCustomEmoji::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::EmojiList::EmojiList(types::EmojiList {
                    hash: 44,
                    document_id: vec![8001, 8002],
                })
                .to_bytes(),
            );
        }
        if GetCustomEmojiDocuments::from_bytes(body).is_ok() {
            return Reply::Result(
                vec![custom_emoji_doc(8001, "🔥"), custom_emoji_doc(8002, "💥")].to_bytes(),
            );
        }
        if let Ok(req) = InstallStickerSet::from_bytes(body) {
            if let enums::InputStickerSet::Id(id) = req.stickerset {
                lock(&ic).push(id.id);
            }
            return Reply::Result(
                enums::messages::StickerSetInstallResult::Success(
                    types::messages::StickerSetInstallResultSuccess,
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = UninstallStickerSet::from_bytes(body) {
            if let enums::InputStickerSet::Id(id) = req.stickerset {
                lock(&uc).push(id.id);
            }
            return Reply::Result(true.to_bytes());
        }
        Reply::unknown()
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));

    // Load installed + featured emoji packs.
    app.client.dispatch(ClientCommand::LoadCustomEmojiPacks);
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().effects_dice_emoji;
        s.installed_emoji_packs.len() == 1 && s.featured_emoji_packs.len() == 1
    }));

    // Stale out-of-order pack search reply cannot overwrite newer search results.
    app.client.dispatch(ClientCommand::SearchCustomEmojiPacks {
        query: "old".into(),
    });
    app.client.tick();
    app.client.dispatch(ClientCommand::SearchCustomEmojiPacks {
        query: "cats".into(),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .searched_emoji_packs
            .iter()
            .any(|p| p.id == 300 && p.title == "Neon Cats")
    }));
    // Flush the held older reply and assert Neon Cats remains intact.
    app.client.dispatch(ClientCommand::SearchCustomEmojiPacks {
        query: "flush".into(),
    });
    app.client.tick();
    app.client.tick();
    assert!(
        !app.client
            .snapshot_ref()
            .effects_dice_emoji
            .searched_emoji_packs
            .iter()
            .any(|p| p.id == 999)
    );

    // Re-search "cats", install pack 300, then uninstall it.
    app.client.dispatch(ClientCommand::SearchCustomEmojiPacks {
        query: "cats".into(),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .searched_emoji_packs
            .iter()
            .any(|p| p.id == 300 && !p.installed)
    }));
    app.client.dispatch(ClientCommand::InstallCustomEmojiPack {
        set_id: 300,
        access_hash: 3000,
        short_name: "neon_cats".into(),
    });
    // The user returns to Installed before Telegram acknowledges the install.
    app.client.dispatch(ClientCommand::SearchCustomEmojiPacks {
        query: String::new(),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .installed_emoji_packs
            .iter()
            .any(|p| p.id == 300)
    }));
    assert_eq!(lock(&installed_calls).as_slice(), [300]);

    app.client
        .dispatch(ClientCommand::UninstallCustomEmojiPack {
            set_id: 300,
            access_hash: 3000,
        });
    assert!(app.tick_until(|c| {
        !c.snapshot_ref()
            .effects_dice_emoji
            .installed_emoji_packs
            .iter()
            .any(|p| p.id == 300)
    }));
    assert_eq!(lock(&uninstalled_calls).as_slice(), [300]);

    // Emoticon lookup resolves custom emoji documents via GetCustomEmojiDocuments.
    app.client
        .dispatch(ClientCommand::SearchCustomEmojiByEmoticon {
            emoticon: "🔥".into(),
        });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .matched_custom_emojis
            .iter()
            .any(|m| m.document_id == 8002 && m.alt == "💥")
    }));
}

fn playback_catalog(size: i64) -> Reply {
    let mut standalone = custom_emoji_doc(302, "🔥");
    let enums::Document::Document(animation) = &mut standalone else {
        panic!("expected animation");
    };
    animation.mime_type = "application/x-tgsticker".into();
    animation.size = size;
    let mut premium = custom_emoji_doc(303, "👏");
    let enums::Document::Document(sticker) = &mut premium else {
        panic!("expected premium sticker");
    };
    sticker.mime_type = "application/x-tgsticker".into();
    sticker.video_thumbs = Some(
        ["v", "f"]
            .map(|kind| {
                enums::VideoSize::VideoSize(Box::new(types::VideoSize {
                    r#type: kind.into(),
                    w: 512,
                    h: 512,
                    size: i32::try_from(size).expect("small animation"),
                    video_start_ts: None,
                }))
            })
            .into(),
    );
    Reply::Result(
        types::messages::AvailableEffects {
            hash: 3,
            effects: vec![
                types::AvailableEffect {
                    id: FREE_EFFECT_ID,
                    emoticon: "🔥".into(),
                    premium_required: false,
                    static_icon_id: None,
                    effect_sticker_id: 301,
                    effect_animation_id: Some(302),
                },
                types::AvailableEffect {
                    id: PREMIUM_EFFECT_ID,
                    emoticon: "👏".into(),
                    premium_required: true,
                    static_icon_id: None,
                    effect_sticker_id: 303,
                    effect_animation_id: None,
                },
            ],
            documents: vec![standalone, premium],
        }
        .to_bytes(),
    )
}

#[test]
fn replay_requests_the_animation_or_premium_thumb_and_ignores_obsolete_completions() {
    use crangram_tl::api::functions::upload::GetFile;
    const DATA: &[u8] = b"mock effect";
    let downloads = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&downloads);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            return dialogs_reply();
        }
        if GetHistory::from_bytes(query).is_ok() {
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![
                        sample_message(11, false, "Two", None, Some(PREMIUM_EFFECT_ID)),
                        sample_message(10, false, "One", None, Some(FREE_EFFECT_ID)),
                    ],
                    topics: vec![],
                    chats: vec![],
                    users: vec![user_peer(PEER_USER_ID, PEER_ACCESS_HASH, UserRole::Contact)],
                }
                .to_bytes(),
            );
        }
        if GetAvailableEffects::from_bytes(query).is_ok() {
            return playback_catalog(DATA.len() as i64);
        }
        if let Ok(req) = GetFile::from_bytes(query)
            && let enums::InputFileLocation::InputDocumentFileLocation(location) = req.location
        {
            lock(&requests).push((location.id, location.thumb_size));
            return super::support::file(DATA.to_vec());
        }
        Reply::Silence
    });
    let peer = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(ClientCommand::OpenChat(Some(peer)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .active_chat_message_effects
            .len()
            == 2
    }));
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .active_effect_burst
            .is_none()
    );
    assert!(lock(&downloads).is_empty());
    let replay = |message_id, effect_id| ClientCommand::ReplayMessageEffect {
        chat: peer,
        message_id,
        effect_id,
    };
    let current = |app: &SignedIn| {
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .active_effect_burst
            .as_ref()
            .expect("current replay")
            .playback_id
    };
    app.client.dispatch(ClientCommand::MarkRead {
        chat: peer,
        max_id: 10,
    });
    app.client.tick();
    let first = current(&app);
    app.client.dispatch(ClientCommand::MarkRead {
        chat: peer,
        max_id: 10,
    });
    app.client.tick();
    assert_eq!(current(&app), first);
    app.client
        .dispatch(ClientCommand::LoadEffectAnimation(first));
    app.client.dispatch(replay(10, FREE_EFFECT_ID));
    app.client.tick();
    let second = current(&app);
    assert_ne!(first, second);
    app.client
        .dispatch(ClientCommand::FinishMessageEffect(first));
    app.client
        .dispatch(ClientCommand::LoadEffectAnimation(second));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .active_effect_burst
            .as_ref()
            .is_some_and(|b| {
                b.playback_id == second
                    && b.animation
                        .as_ref()
                        .is_some_and(|bytes| bytes.as_slice() == DATA)
            })
    }));
    assert_eq!(*lock(&downloads), [(302, String::new())]);
    app.client
        .dispatch(ClientCommand::FinishMessageEffect(second));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .active_effect_burst
            .is_none()
    );

    app.client.dispatch(replay(11, PREMIUM_EFFECT_ID));
    app.client.tick();
    let third = current(&app);
    app.client
        .dispatch(ClientCommand::LoadEffectAnimation(third));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .active_effect_burst
            .as_ref()
            .is_some_and(|b| b.animation.is_some())
    }));
    assert_eq!(*lock(&downloads), [(302, String::new()), (303, "f".into())]);
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.dispatch(replay(11, PREMIUM_EFFECT_ID));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .active_effect_burst
            .is_none()
    );
}

fn effect_draft(date: i32, effect: Option<i64>) -> enums::DraftMessage {
    enums::DraftMessage::DraftMessage(Box::new(types::DraftMessage {
        date,
        message: "A private draft".into(),
        invert_media: false,
        no_webpage: false,
        reply_to: None,
        entities: None,
        media: None,
        effect,
        suggested_post: None,
        rich_message: None,
        ai_style: None,
    }))
}

#[test]
fn rejected_schedule_keeps_the_selected_effect_for_the_next_attempt() {
    use crangram_client::{ScheduledSend, SendDeliveryMode, schedule_now};
    let mut app = SignedIn::new(|query| {
        if let Ok(req) = GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            return dialogs_reply();
        }
        if GetAvailableEffects::from_bytes(query).is_ok() {
            return playback_catalog(32);
        }
        if let Ok(req) = SendMessage::from_bytes(query) {
            assert_eq!(req.effect, Some(FREE_EFFECT_ID));
            assert!(req.schedule_date.is_some());
            return Reply::Error(400, "SCHEDULE_TOO_MUCH".into());
        }
        Reply::Silence
    });
    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .available_effects
            .iter()
            .any(|e| e.id == FREE_EFFECT_ID)
    }));
    app.client.dispatch(ClientCommand::SaveDraft {
        chat,
        text: "Later".into(),
    });
    app.client
        .dispatch(ClientCommand::SelectMessageEffect(Some(FREE_EFFECT_ID)));
    app.client.dispatch(ClientCommand::SendText {
        chat,
        text: "Later".into(),
        entities: vec![],
        reply_to_id: None,
        quote: None,
        preview: Default::default(),
        delivery_mode: SendDeliveryMode::Scheduled(
            i32::try_from(schedule_now() + 3600).expect("date"),
        ),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().scheduled_send == ScheduledSend::Failed));
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        Some(FREE_EFFECT_ID)
    );
}

#[test]
fn private_drafts_restore_effects_and_sync_a_change_without_echoing_server_updates() {
    use crangram_tl::api::functions::messages::SaveDraft;
    let writes = Arc::new(Mutex::new(Vec::new()));
    let saved = Arc::clone(&writes);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let Reply::Result(raw) = dialogs_reply() else {
                panic!("dialog")
            };
            let mut dialogs = types::messages::Dialogs::from_bytes(&raw).expect("dialogs");
            if let enums::Dialog::Dialog(dialog) = &mut dialogs.dialogs[0] {
                dialog.draft = Some(effect_draft(10, Some(FREE_EFFECT_ID)));
            }
            return Reply::Result(dialogs.to_bytes());
        }
        if GetAvailableEffects::from_bytes(query).is_ok() {
            return playback_catalog(32);
        }
        if let Ok(req) = SaveDraft::from_bytes(query) {
            lock(&saved).push((req.message, req.effect));
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    assert!(app.tick_until(
        |c| c.snapshot_ref().effects_dice_emoji.selected_effect_id == Some(FREE_EFFECT_ID)
    ));
    assert!(lock(&writes).is_empty());
    let change = |date, effect| {
        types::UpdateShort {
            update: enums::Update::DraftMessage(Box::new(types::UpdateDraftMessage {
                peer: enums::Peer::User(types::PeerUser {
                    user_id: PEER_USER_ID,
                }),
                draft: effect_draft(date, effect),
                top_msg_id: None,
                saved_peer_id: None,
            })),
            date,
        }
        .to_bytes()
    };
    app.deliver(change(9, None));
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        Some(FREE_EFFECT_ID)
    );
    app.deliver(change(12, None));
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id
            .is_none()
    );
    app.deliver(change(11, Some(FREE_EFFECT_ID)));
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id
            .is_none()
    );
    assert!(lock(&writes).is_empty());
    app.client
        .dispatch(ClientCommand::SelectMessageEffect(Some(FREE_EFFECT_ID)));
    assert!(app.tick_until(|_| !lock(&writes).is_empty()));
    app.client.dispatch(ClientCommand::SaveDraft {
        chat,
        text: "A longer draft".into(),
    });
    assert!(app.tick_until(|_| lock(&writes).len() >= 2));
    app.client
        .dispatch(ClientCommand::SelectMessageEffect(None));
    assert!(app.tick_until(|_| lock(&writes).len() >= 3));
    assert_eq!(
        *lock(&writes),
        [
            ("A private draft".to_owned(), Some(FREE_EFFECT_ID)),
            ("A longer draft".to_owned(), Some(FREE_EFFECT_ID)),
            ("A longer draft".to_owned(), None),
        ]
    );
}

#[test]
fn changing_a_pack_query_retires_old_actions_and_stale_errors() {
    let mut app = SignedIn::new(|body| {
        if let Ok(req) = GetDialogs::from_bytes(body)
            && req.folder_id != Some(1)
        {
            return dialogs_reply();
        }
        if GetEmojiStickers::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::AllStickers::AllStickers(types::messages::AllStickers {
                    hash: 44,
                    sets: vec![sample_sticker_set(81, "Installed", "installed", 10)],
                })
                .to_bytes(),
            );
        }
        if GetFeaturedEmojiStickers::from_bytes(body).is_ok() {
            return Reply::Silence;
        }
        if let Ok(req) = SearchEmojiStickerSets::from_bytes(body) {
            return match req.q.as_str() {
                "late" => Reply::Hold,
                "new" => Reply::FlushOldestHeldError(400, "QUERY_TOO_SHORT".into()),
                _ => Reply::Result(
                    enums::messages::FoundStickerSets::FoundStickerSets(
                        types::messages::FoundStickerSets {
                            hash: 45,
                            sets: vec![enums::StickerSetCovered::StickerSetNoCovered(
                                types::StickerSetNoCovered {
                                    set: sample_sticker_set(82, "First pack", "first_pack", 4),
                                },
                            )],
                        },
                    )
                    .to_bytes(),
                ),
            };
        }
        Reply::unknown()
    });
    let search = |query: &str| ClientCommand::SearchCustomEmojiPacks {
        query: query.into(),
    };
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(search("first"));
    assert!(app.tick_until(|c| {
        !c.snapshot_ref()
            .effects_dice_emoji
            .searched_emoji_packs
            .is_empty()
    }));
    app.client.dispatch(search("late"));
    app.client.tick();
    let state = &app.client.snapshot_ref().effects_dice_emoji;
    assert!(state.emoji_packs_loading);
    assert!(
        state.searched_emoji_packs.is_empty(),
        "cannot install a result from the previous query"
    );

    app.client.dispatch(search("new"));
    app.client.dispatch(ClientCommand::LoadCustomEmojiPacks);
    assert!(app.tick_until(|c| {
        !c.snapshot_ref()
            .effects_dice_emoji
            .installed_emoji_packs
            .is_empty()
    }));
    let state = &app.client.snapshot_ref().effects_dice_emoji;
    assert_eq!(state.emoji_pack_search_query, "new");
    assert!(
        state.error.is_none(),
        "an older search error must not replace this search"
    );
    assert!(
        state.emoji_packs_loading,
        "an unrelated catalog response ended the search"
    );
    app.client.dispatch(search(""));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .emoji_pack_search_query
            .is_empty()
    );
}
