//! Offline integration tests for voice/video transcription (`messages.transcribeAudio`,
//! `updateTranscribedAudio`, `messages.rateTranscribedAudio`) and message/caption translation
//! (`messages.translateText`, `messages.togglePeerTranslations`, language exclusions) (`C06`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatAutoTranslateMode, ChatId, ClientCommand, ExcludedLanguageAction, PeerTranslationAction,
    TranscriptionRating, TranscriptionStatus, TranslationPreferences, TranslationStatus,
    detect_language_hint,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{
            GetDialogs, GetHistory, RateTranscribedAudio, ToggleDialogPin, TogglePeerTranslations,
            TranscribeAudio, TranslateText,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, access_hash: i64, first: &str) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
        mutual_contact: true,
        deleted: false,
        bot: false,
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
        username: None,
        phone: None,
        photo: None,
        status: None,
        bot_info_version: None,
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

fn base_message(
    id: i32,
    peer: enums::Peer,
    text: &str,
    media: Option<enums::MessageMedia>,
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

fn voice_media(doc_id: i64) -> enums::MessageMedia {
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: false,
        round: false,
        voice: true,
        document: Some(enums::Document::Document(Box::new(types::Document {
            id: doc_id,
            access_hash: doc_id * 10,
            file_reference: vec![1, 2, 3],
            date: 1_700_000_000,
            mime_type: "audio/ogg".into(),
            size: 1024,
            thumbs: None,
            video_thumbs: None,
            dc_id: 2,
            attributes: vec![enums::DocumentAttribute::Audio(Box::new(
                types::DocumentAttributeAudio {
                    voice: true,
                    duration: 12,
                    title: None,
                    performer: None,
                    waveform: Some(vec![0x55; 12]),
                },
            ))],
        }))),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }))
}

fn round_video_media(doc_id: i64) -> enums::MessageMedia {
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: true,
        round: true,
        voice: false,
        document: Some(enums::Document::Document(Box::new(types::Document {
            id: doc_id,
            access_hash: doc_id * 10,
            file_reference: vec![4, 5, 6],
            date: 1_700_000_000,
            mime_type: "video/mp4".into(),
            size: 4096,
            thumbs: None,
            video_thumbs: None,
            dc_id: 2,
            attributes: vec![enums::DocumentAttribute::Video(Box::new(
                types::DocumentAttributeVideo {
                    round_message: true,
                    supports_streaming: true,
                    nosound: false,
                    duration: 8.0,
                    w: 240,
                    h: 240,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                },
            ))],
        }))),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds: None,
    }))
}

#[test]
fn transcription_handles_pending_live_update_rating_and_quota_exhaustion() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 601 });
    let rated = Arc::new(Mutex::new(Vec::<(i64, bool)>::new()));
    let rated_srv = Arc::clone(&rated);
    let transcribe_calls = Arc::new(Mutex::new(Vec::<i32>::new()));
    let transcribe_srv = Arc::clone(&transcribe_calls);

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
                dialogs: vec![sample_dialog(alice_peer.clone(), 12)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(601, 6001, "Alice")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![
                    base_message(10, alice_peer.clone(), "", Some(voice_media(100))),
                    base_message(11, alice_peer.clone(), "", Some(round_video_media(101))),
                    base_message(12, alice_peer.clone(), "Plain text", None),
                ],
                topics: vec![],
                chats: vec![],
                users: vec![sample_user(601, 6001, "Alice")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if let Ok(req) = TranscribeAudio::from_bytes(query) {
            lock(&transcribe_srv).push(req.msg_id);
            if req.msg_id == 10 {
                // Pending initial reply with free trial quota remaining.
                let resp = types::messages::TranscribedAudio {
                    pending: true,
                    transcription_id: 9001,
                    text: "Hello...".into(),
                    trial_remains_num: Some(1),
                    trial_remains_until_date: Some(1_700_600_000),
                };
                return Reply::Result(resp.to_bytes());
            }
            if req.msg_id == 11 {
                return Reply::Error(400, "PREMIUM_ACCOUNT_REQUIRED".into());
            }
        }

        if ToggleDialogPin::from_bytes(query).is_ok() {
            let update = types::UpdateShort {
                update: enums::Update::TranscribedAudio(Box::new(types::UpdateTranscribedAudio {
                    pending: false,
                    peer: enums::Peer::User(types::PeerUser { user_id: 601 }),
                    msg_id: 10,
                    transcription_id: 9001,
                    text: "Hello from voice note!".into(),
                })),
                date: 1_700_000_050,
            };
            return Reply::Update(update.to_bytes());
        }

        if let Ok(req) = RateTranscribedAudio::from_bytes(query) {
            lock(&rated_srv).push((req.transcription_id, req.good));
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    let alice = ChatId::User(601);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));
    app.client.dispatch(ClientCommand::OpenChat(Some(alice)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 3));

    // 1. Plain text message is rejected locally without hitting the network.
    app.client.dispatch(ClientCommand::TranscribeAudio {
        chat: alice,
        message_id: 12,
    });
    app.client.tick();
    assert!(lock(&transcribe_calls).is_empty());
    assert!(matches!(
        app.client
            .snapshot_ref()
            .transcribe_translate
            .transcriptions
            .get(&(alice, 12)),
        Some(TranscriptionStatus::Failed {
            quota_exhausted: false,
            ..
        })
    ));

    // 2. Voice note receives Pending state + trial quota readout.
    app.client.dispatch(ClientCommand::TranscribeAudio {
        chat: alice,
        message_id: 10,
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref()
                .transcribe_translate
                .transcriptions
                .get(&(alice, 10)),
            Some(TranscriptionStatus::Pending {
                transcription_id: 9001,
                text,
            }) if text == "Hello..."
        )
    }));
    assert_eq!(
        app.client
            .snapshot_ref()
            .transcribe_translate
            .transcription_quota
            .trial_remains_num,
        Some(1)
    );

    // 3. Server pushes final updateTranscribedAudio -> transitions to Ready.
    app.client.dispatch(ClientCommand::PinDialog {
        chat: alice,
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref()
                .transcribe_translate
                .transcriptions
                .get(&(alice, 10)),
            Some(TranscriptionStatus::Ready {
                transcription_id: 9001,
                text,
                rated: None,
            }) if text == "Hello from voice note!"
        )
    }));

    // 4. Rating sends messages.rateTranscribedAudio.
    app.client.dispatch(ClientCommand::RateTranscription {
        chat: alice,
        message_id: 10,
        rating: TranscriptionRating::Good,
    });
    assert!(app.tick_until(|_| lock(&rated).len() == 1));
    assert_eq!(lock(&rated)[0], (9001, true));

    // 5. Round video note hitting PREMIUM_ACCOUNT_REQUIRED flags quota_exhausted honestly.
    app.client.dispatch(ClientCommand::TranscribeAudio {
        chat: alice,
        message_id: 11,
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref()
                .transcribe_translate
                .transcriptions
                .get(&(alice, 11)),
            Some(TranscriptionStatus::Failed {
                quota_exhausted: true,
                ..
            })
        )
    }));
}

#[test]
fn translation_translates_messages_and_captions_respects_exclusions_peer_toggle_and_edits() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 602 });
    let translate_reqs = Arc::new(Mutex::new(Vec::<(Vec<i32>, String)>::new()));
    let translate_srv = Arc::clone(&translate_reqs);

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
                dialogs: vec![sample_dialog(alice_peer.clone(), 21)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(602, 6002, "Bob")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![
                    base_message(20, alice_peer.clone(), "Привет мир", None),
                    base_message(
                        21,
                        alice_peer.clone(),
                        "Подпись к фото",
                        Some(voice_media(200)),
                    ),
                ],
                topics: vec![],
                chats: vec![],
                users: vec![sample_user(602, 6002, "Bob")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if let Ok(req) = TranslateText::from_bytes(query) {
            let ids = req.id.clone().unwrap_or_default();
            lock(&translate_srv).push((ids.clone(), req.to_lang));
            let translated = if ids == [21] {
                "Photo caption"
            } else {
                "Hello world"
            };
            let resp = types::messages::TranslateResult {
                result: vec![types::TextWithEntities {
                    text: translated.into(),
                    entities: vec![],
                }],
            };
            return Reply::Result(resp.to_bytes());
        }

        if TogglePeerTranslations::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }

        if ToggleDialogPin::from_bytes(query).is_ok() {
            let edit = types::UpdateShort {
                update: enums::Update::EditMessage(types::UpdateEditMessage {
                    message: base_message(
                        20,
                        enums::Peer::User(types::PeerUser { user_id: 602 }),
                        "Новый текст",
                        None,
                    ),
                    pts: 10,
                    pts_count: 1,
                }),
                date: 1_700_000_090,
            };
            return Reply::Update(edit.to_bytes());
        }

        Reply::Silence
    });

    // Language detection & exclusion preferences check.
    let mut prefs = TranslationPreferences::default();
    assert_eq!(detect_language_hint("Привет мир"), Some("ru"));
    assert_eq!(detect_language_hint("Hello this is a test"), Some("en"));
    assert!(prefs.should_suggest_translation("Привет мир"));
    assert!(!prefs.should_suggest_translation("Hello this is a test"));
    prefs.excluded_langs.push("ru".into());
    assert!(!prefs.should_suggest_translation("Привет мир"));

    let bob = ChatId::User(602);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == bob)));
    app.client.dispatch(ClientCommand::OpenChat(Some(bob)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));

    // 1. Secret chats are NEVER sent to Telegram servers for translation.
    app.client.dispatch(ClientCommand::TranslateMessage {
        chat: ChatId::Secret(77),
        message_id: 1,
        to_lang: None,
    });
    app.client.tick();
    assert!(lock(&translate_reqs).is_empty());

    // 2. Translate text message & media caption into chosen language.
    app.client
        .dispatch(ClientCommand::SetTranslationTargetLanguage("de".into()));
    app.client.dispatch(ClientCommand::UpdateExcludedLanguage {
        lang: "fr".into(),
        action: ExcludedLanguageAction::Exclude,
    });
    app.client.dispatch(ClientCommand::TranslateMessage {
        chat: bob,
        message_id: 20,
        to_lang: None,
    });
    app.client.dispatch(ClientCommand::TranslateMessage {
        chat: bob,
        message_id: 21,
        to_lang: Some("en".into()),
    });
    assert!(app.tick_until(|c| {
        let map = &c.snapshot_ref().transcribe_translate.translations;
        matches!(
            map.get(&(bob, 20)),
            Some(TranslationStatus::Ready { target_lang, text })
                if target_lang == "de" && text == "Hello world"
        ) && matches!(
            map.get(&(bob, 21)),
            Some(TranslationStatus::Ready { target_lang, text })
                if target_lang == "en" && text == "Photo caption"
        )
    }));
    assert!(
        app.client
            .snapshot_ref()
            .transcribe_translate
            .preferences
            .is_excluded("fr")
    );

    // 3. Incoming edit evicts stale translation for message 20 automatically.
    app.client.dispatch(ClientCommand::PinDialog {
        chat: bob,
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        !c.snapshot_ref()
            .transcribe_translate
            .translations
            .contains_key(&(bob, 20))
    }));

    // 4. Disabling peer translations sends messages.togglePeerTranslations and clears translations.
    app.client.dispatch(ClientCommand::TogglePeerTranslations {
        chat: bob,
        action: PeerTranslationAction::Disable,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .transcribe_translate
            .active_chat_translations_disabled
            && c.snapshot_ref()
                .transcribe_translate
                .translations
                .is_empty()
    }));
}

#[test]
fn out_of_order_translation_reply_and_error_for_same_language_cannot_overwrite_newer_request() {
    let bob_peer = enums::Peer::User(types::PeerUser { user_id: 603 });
    let translate_count = Arc::new(Mutex::new(0usize));
    let translate_srv = Arc::clone(&translate_count);
    let trigger_step = Arc::new(Mutex::new(0usize));
    let trigger_srv = Arc::clone(&trigger_step);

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
                dialogs: vec![sample_dialog(bob_peer.clone(), 30)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(603, 6003, "Carol")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![base_message(30, bob_peer.clone(), "Привет мир", None)],
                topics: vec![],
                chats: vec![],
                users: vec![sample_user(603, 6003, "Carol")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if TranslateText::from_bytes(query).is_ok() {
            *lock(&translate_srv) += 1;
            return Reply::Hold;
        }

        if ToggleDialogPin::from_bytes(query).is_ok() {
            let mut step = lock(&trigger_srv);
            *step += 1;
            return match *step {
                // Step 1: flush stale request #1's result out of order while request #2 is Loading.
                1 => {
                    let resp = types::messages::TranslateResult {
                        result: vec![types::TextWithEntities {
                            text: "STALE_RESULT_1".into(),
                            entities: vec![],
                        }],
                    };
                    Reply::FlushOldestHeldResult(resp.to_bytes())
                }
                // Step 2: flush stale request #2's error out of order while request #3 is Loading.
                2 => Reply::FlushOldestHeldError(400, "STALE_ERROR_2".into()),
                // Step 3: flush fresh request #3's result.
                _ => {
                    let resp = types::messages::TranslateResult {
                        result: vec![types::TextWithEntities {
                            text: "FRESH_RESULT_3".into(),
                            entities: vec![],
                        }],
                    };
                    Reply::FlushOldestHeldResult(resp.to_bytes())
                }
            };
        }

        Reply::Silence
    });

    let carol = ChatId::User(603);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == carol)));
    app.client.dispatch(ClientCommand::OpenChat(Some(carol)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 1));

    // Request #1 ("en") is held on server.
    app.client.dispatch(ClientCommand::TranslateMessage {
        chat: carol,
        message_id: 30,
        to_lang: Some("en".into()),
    });
    assert!(app.tick_until(|_| *lock(&translate_count) == 1));

    // User dismisses and immediately re-requests the SAME language ("en") -> Request #2.
    app.client
        .dispatch(ClientCommand::DismissMessageTranslation {
            chat: carol,
            message_id: 30,
        });
    app.client.dispatch(ClientCommand::TranslateMessage {
        chat: carol,
        message_id: 30,
        to_lang: Some("en".into()),
    });
    assert!(app.tick_until(|_| *lock(&translate_count) == 2));

    // Flush stale Request #1 result -> MUST be ignored; Request #2 stays Loading!
    app.client.dispatch(ClientCommand::PinDialog {
        chat: carol,
        pinned: true,
    });
    assert!(app.tick_until(|_| *lock(&trigger_step) == 1));
    for _ in 0..8 {
        app.client.tick();
    }
    assert!(matches!(
        app.client
            .snapshot_ref()
            .transcribe_translate
            .translations
            .get(&(carol, 30)),
        Some(TranslationStatus::Loading { target_lang }) if target_lang == "en"
    ));

    // Dismiss again and issue Request #3 ("en").
    app.client
        .dispatch(ClientCommand::DismissMessageTranslation {
            chat: carol,
            message_id: 30,
        });
    app.client.dispatch(ClientCommand::TranslateMessage {
        chat: carol,
        message_id: 30,
        to_lang: Some("en".into()),
    });
    assert!(app.tick_until(|_| *lock(&translate_count) == 3));

    // Flush stale Request #2 error -> MUST be ignored; Request #3 stays Loading!
    app.client.dispatch(ClientCommand::PinDialog {
        chat: carol,
        pinned: false,
    });
    assert!(app.tick_until(|_| *lock(&trigger_step) == 2));
    for _ in 0..8 {
        app.client.tick();
    }
    assert!(matches!(
        app.client
            .snapshot_ref()
            .transcribe_translate
            .translations
            .get(&(carol, 30)),
        Some(TranslationStatus::Loading { target_lang }) if target_lang == "en"
    ));

    // Flush Request #3's fresh result -> accepted!
    app.client.dispatch(ClientCommand::PinDialog {
        chat: carol,
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref()
                .transcribe_translate
                .translations
                .get(&(carol, 30)),
            Some(TranslationStatus::Ready { target_lang, text })
                if target_lang == "en" && text == "FRESH_RESULT_3"
        )
    }));
}

#[test]
fn whole_chat_auto_translate_batches_existing_and_translates_live_incoming_messages() {
    let dave_peer = enums::Peer::User(types::PeerUser { user_id: 604 });
    let batches = Arc::new(Mutex::new(Vec::<(Vec<i32>, String)>::new()));
    let batches_srv = Arc::clone(&batches);
    let pin_step = Arc::new(Mutex::new(0usize));
    let pin_srv = Arc::clone(&pin_step);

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
                dialogs: vec![sample_dialog(dave_peer.clone(), 41)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(604, 6004, "Dave")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![
                    base_message(40, dave_peer.clone(), "Привет, мир", None),
                    base_message(41, dave_peer.clone(), "Доброе утро", None),
                ],
                topics: vec![],
                chats: vec![],
                users: vec![sample_user(604, 6004, "Dave")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if let Ok(req) = TranslateText::from_bytes(query) {
            let ids = req.id.unwrap_or_default();
            lock(&batches_srv).push((ids.clone(), req.to_lang.clone()));
            let result = ids
                .into_iter()
                .map(|id| types::TextWithEntities {
                    text: format!("TR[{}:{}]", req.to_lang, id),
                    entities: vec![],
                })
                .collect();
            return Reply::Result(types::messages::TranslateResult { result }.to_bytes());
        }

        if ToggleDialogPin::from_bytes(query).is_ok() {
            let mut step = lock(&pin_srv);
            *step += 1;
            let next_id = if *step == 1 { 42 } else { 43 };
            let update = types::UpdateShort {
                update: enums::Update::NewMessage(types::UpdateNewMessage {
                    message: base_message(next_id, dave_peer.clone(), "Новое сообщение", None),
                    pts: 100 + next_id,
                    pts_count: 1,
                }),
                date: 1_700_000_200 + next_id,
            };
            return Reply::Update(update.to_bytes());
        }

        if TogglePeerTranslations::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    let dave = ChatId::User(604);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == dave)));
    app.client.dispatch(ClientCommand::OpenChat(Some(dave)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));

    // 1. Enabling whole-chat auto-translate translates loaded messages in ONE batched RPC.
    app.client.dispatch(ClientCommand::SetChatAutoTranslate {
        chat: dave,
        mode: ChatAutoTranslateMode::Enabled,
    });
    assert!(app.tick_until(|c| {
        let tt = &c.snapshot_ref().transcribe_translate;
        tt.active_chat_auto_translate
            && matches!(
                tt.translations.get(&(dave, 40)),
                Some(TranslationStatus::Ready { text, .. }) if text == "TR[en:40]"
            )
            && matches!(
                tt.translations.get(&(dave, 41)),
                Some(TranslationStatus::Ready { text, .. }) if text == "TR[en:41]"
            )
    }));
    assert_eq!(lock(&batches).len(), 1);
    assert_eq!(lock(&batches)[0].0.len(), 2);

    // 2. A live incoming UpdateNewMessage is translated automatically while auto-translate is on.
    app.client.dispatch(ClientCommand::PinDialog {
        chat: dave,
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref()
                .transcribe_translate
                .translations
                .get(&(dave, 42)),
            Some(TranslationStatus::Ready { text, .. }) if text == "TR[en:42]"
        )
    }));

    // 3. Disabling whole-chat auto-translate clears chat translations and stops auto-translating.
    app.client.dispatch(ClientCommand::SetChatAutoTranslate {
        chat: dave,
        mode: ChatAutoTranslateMode::Disabled,
    });
    assert!(app.tick_until(|c| {
        let tt = &c.snapshot_ref().transcribe_translate;
        !tt.active_chat_auto_translate && tt.translations.is_empty()
    }));
    let batch_count_after_disable = lock(&batches).len();

    app.client.dispatch(ClientCommand::PinDialog {
        chat: dave,
        pinned: false,
    });
    assert!(app.tick_until(|c| { c.snapshot_ref().active_messages.iter().any(|m| m.id == 43) }));
    for _ in 0..8 {
        app.client.tick();
    }
    assert_eq!(lock(&batches).len(), batch_count_after_disable);
    assert!(
        !app.client
            .snapshot_ref()
            .transcribe_translate
            .translations
            .contains_key(&(dave, 43))
    );
}

#[test]
fn send_shared_text_preserves_drafts_and_ignores_active_forum_topic() {
    use crangram_client::{TopicHistory, client::DraftTarget};
    use crangram_tl::api::functions::messages::{
        GetForumTopics, GetReplies, SaveDraft, SendMessage,
    };

    let forum_chat = ChatId::Channel(super::forum::FORUM);
    let sent_messages = Arc::new(Mutex::new(Vec::<SendMessage>::new()));
    let sent_srv = Arc::clone(&sent_messages);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            return Reply::Result(if req.folder_id != Some(1) {
                let mut dialogs = super::dialogs::forum_dialogs();
                if let enums::Dialog::Dialog(chat) = &mut dialogs.dialogs[0] {
                    chat.folder_id = None;
                }
                dialogs.dialogs.push(sample_dialog(
                    enums::Peer::User(types::PeerUser { user_id: 605 }),
                    1,
                ));
                dialogs.users.push(sample_user(605, 6005, "Bob"));
                dialogs.to_bytes()
            } else {
                types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }
                .to_bytes()
            });
        }
        if GetForumTopics::from_bytes(query).is_ok() {
            return Reply::Result(
                super::forum::page(
                    2,
                    vec![
                        super::forum::topic(TopicHistory::GENERAL, "General", 12, 0),
                        super::forum::topic(42, "Topic A", 10, 0),
                    ],
                )
                .to_bytes(),
            );
        }
        if GetHistory::from_bytes(query).is_ok() || GetReplies::from_bytes(query).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if SaveDraft::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = SendMessage::from_bytes(query) {
            lock(&sent_srv).push(req);
            return Reply::Result(
                enums::Updates::UpdateShortSentMessage(Box::new(types::UpdateShortSentMessage {
                    out: true,
                    id: 777,
                    pts: 777,
                    pts_count: 1,
                    date: 1_700_000_777,
                    media: None,
                    entities: None,
                    ttl_period: None,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == forum_chat)));
    app.client
        .dispatch(ClientCommand::ReviewShareForum(Some(forum_chat)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .share_forum
            .as_ref()
            .is_some_and(|f| f.chat == forum_chat && f.topics.len() == 2)
    }));
    assert_ne!(app.client.snapshot_ref().active_chat, Some(forum_chat));
    app.client.dispatch(ClientCommand::ReviewShareForum(None));
    app.client
        .dispatch(ClientCommand::OpenChat(Some(forum_chat)));
    assert!(app.tick_until(|c| c.snapshot_ref().forum_topics.iter().any(|t| t.id == 42)));

    // Save a draft on the channel root first, then enter Topic 42 and save a topic draft too.
    let private_chat = ChatId::User(605);
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: private_chat,
        text: "keep private draft".into(),
    });
    app.client.tick();
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: forum_chat,
        topic_id: Some(42),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_forum_topic_id == Some(42)));
    app.client.dispatch(ClientCommand::SaveTopicDraft {
        chat: forum_chat,
        topic_id: 42,
        text: "keep topic draft".into(),
    });
    app.client.tick();

    app.client.dispatch(ClientCommand::SendSharedText {
        target: DraftTarget {
            chat: forum_chat,
            topic_id: Some(TopicHistory::GENERAL),
        },
        text: "Shared from OS".into(),
    });
    app.client.dispatch(ClientCommand::SendSharedText {
        target: DraftTarget {
            chat: private_chat,
            topic_id: None,
        },
        text: "Shared to Bob".into(),
    });
    app.client.dispatch(ClientCommand::SendSharedText {
        target: DraftTarget {
            chat: ChatId::User(crate::support::ACCOUNT),
            topic_id: None,
        },
        text: "Shared to myself".into(),
    });
    assert!(app.tick_until(|_| lock(&sent_messages).len() == 3));

    let sent = lock(&sent_messages).clone();
    let sent_forum = &sent[0];
    assert_eq!(sent_forum.message, "Shared from OS");
    assert!(
        !sent_forum.clear_draft,
        "shared text must not clear composer draft"
    );
    assert!(
        sent_forum.reply_to.is_none(),
        "shared text must not inherit active forum topic: {:?}",
        sent_forum.reply_to
    );
    assert!(sent_forum.effect.is_none());

    let saved = &sent[2];
    assert!(matches!(saved.peer, enums::InputPeer::Self_(_)));
    assert_eq!(saved.message, "Shared to myself");
    assert!(!saved.clear_draft);
    assert!(saved.reply_to.is_none());

    let sent_private = &sent[1];
    assert_eq!(sent_private.message, "Shared to Bob");
    assert!(!sent_private.clear_draft);
    assert!(sent_private.reply_to.is_none());

    // Neither the active forum topic draft nor the private chat draft was cleared.
    let snap = app.client.snapshot_ref();
    let topic_draft = snap
        .forum_topics
        .iter()
        .find(|t| t.id == 42)
        .and_then(|t| t.draft.as_deref());
    assert_eq!(topic_draft, Some("keep topic draft"));
    let private_draft = snap
        .dialogs
        .iter()
        .find(|d| d.id == private_chat)
        .and_then(|d| d.draft.as_deref());
    assert_eq!(private_draft, Some("keep private draft"));
}
