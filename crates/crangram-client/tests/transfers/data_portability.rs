//! Offline integration tests for account data export (JSON/HTML, cooperative progress,
//! protected-content redaction, cancellation) and Telegram message-history imports (`E10`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    AccountExportFormat, AccountExportOptions, ChatId, ClientCommand, ExportContent,
    ExportJobPhase, HistoryImportDraft, HistoryImportPhase, OfflineExportArchive,
    OfflineExportError,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{
                CheckHistoryImport, CheckHistoryImportPeer, GetDialogs, GetHistory,
                InitHistoryImport, StartHistoryImport,
            },
            upload::SaveFilePart,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, access_hash: i64, name: &str) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: id == 1,
        contact: id != 1,
        mutual_contact: false,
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
        first_name: Some(name.into()),
        last_name: None,
        username: Some(name.to_lowercase()),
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

fn sample_msg(id: i32, peer_uid: i64, text: &str, noforwards: bool) -> enums::Message {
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
        noforwards,
        invert_media: false,
        offline: false,
        video_processing_pending: false,
        paid_suggested_post_stars: false,
        paid_suggested_post_ton: false,
        id,
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: peer_uid })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::User(types::PeerUser { user_id: peer_uid }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_770_000_000,
        message: text.to_owned(),
        media: None,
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
        guestchat_via_from: None,
        rich_message: None,
    }))
}

#[test]
fn account_data_export_honors_protected_content_and_cancellation() {
    let peer_uid = 4201_i64;
    let peer_chat = ChatId::User(peer_uid);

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
                    enums::Peer::User(types::PeerUser { user_id: peer_uid }),
                    2,
                )],
                messages: Vec::new(),
                chats: Vec::new(),
                users: vec![
                    sample_user(1, 11, "Owner"),
                    sample_user(peer_uid, 420, "Alice"),
                ],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }
        if GetHistory::from_bytes(query).is_ok() {
            let history =
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![
                        sample_msg(2, peer_uid, "Secret Protected Message", true),
                        sample_msg(1, peer_uid, "Hello public export!", false),
                    ],
                    chats: Vec::new(),
                    users: Vec::new(),
                    topics: Vec::new(),
                }));
            return Reply::Result(history.to_bytes());
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::RefreshDialogs);
    assert!(s.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    s.client.dispatch(ClientCommand::OpenChat(Some(peer_chat)));
    assert!(s.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));

    // 1. JSON export omits protected `noforwards` message and emits MediaExport.
    s.client.dispatch(ClientCommand::StartAccountDataExport(
        AccountExportOptions {
            format: AccountExportFormat::Json,
            include_profile: true,
            include_contacts: true,
            include_dialogs: true,
            include_messages: true,
        },
    ));
    assert!(s.tick_until(|c| {
        matches!(
            &c.snapshot_ref().data_portability.export_phase,
            ExportJobPhase::Completed { file_name, .. } if file_name == "crangram-export.json"
        )
    }));
    let snap = s.client.snapshot();
    assert!(matches!(
        snap.data_portability.export_phase,
        ExportJobPhase::Completed {
            exported_messages: 1,
            protected_omitted: 1,
            ..
        }
    ));
    let export = snap.pending_export.expect("pending export");
    assert_eq!(export.file_name, "crangram-export.json");
    assert!(snap.data_portability.last_export_json.is_none());
    let save = export.archive_save().expect("archive picker");
    s.client.dispatch(ClientCommand::ClearPendingExport);
    assert!(s.client.can_export(&export));
    let ExportContent::Bytes(raw) = &export.content else {
        panic!("expected ExportContent::Bytes");
    };
    let json = std::str::from_utf8(raw.as_slice()).expect("utf8 json");
    assert!(json.contains("Hello public export!"));
    assert!(
        !json.contains("Secret Protected Message"),
        "protected message must never leak into export: {json}"
    );
    let parsed = OfflineExportArchive::parse_json(raw.as_slice()).expect("parse exported json");
    assert_eq!(parsed.profile.as_ref().map(|p| p.user_id), Some(5));
    assert_eq!(parsed.chats.len(), 1);
    assert_eq!(parsed.chats[0].messages.len(), 1);
    assert_eq!(parsed.chats[0].messages[0].text, "Hello public export!");
    assert_eq!(parsed.search_messages("public").len(), 1);

    let lock = s.client.app_lock();
    lock.set_pin(None, "321098").expect("enable local test PIN");
    lock.lock_now();
    lock.unlock_with_pin("321098").expect("unlock");
    assert!(!s.client.can_export(&export));
    s.client.dispatch(ClientCommand::FinishArchiveSave(
        save,
        crangram_client::client::ArchiveOutcome::Blocked,
    ));
    s.client.tick();
    let snap = s.client.snapshot_ref();
    assert!(snap.pending_export.is_none());
    assert!(snap.data_portability.last_export_json.is_none());
    assert_eq!(
        snap.data_portability.export_phase,
        ExportJobPhase::Cancelled
    );

    // 2. HTML export builds a self-contained browsable archive with sidebar index and search.
    s.client.dispatch(ClientCommand::StartAccountDataExport(
        AccountExportOptions {
            format: AccountExportFormat::Html,
            include_profile: true,
            include_contacts: true,
            include_dialogs: true,
            include_messages: true,
        },
    ));
    assert!(s.tick_until(|c| {
        matches!(
            &c.snapshot_ref().data_portability.export_phase,
            ExportJobPhase::Completed { file_name, .. } if file_name == "crangram-export.html"
        )
    }));
    let html_export = s
        .client
        .snapshot()
        .pending_export
        .expect("pending html export");
    assert_eq!(html_export.file_name, "crangram-export.html");
    let ExportContent::Bytes(html_raw) = html_export.content else {
        panic!("expected ExportContent::Bytes");
    };
    let html = std::str::from_utf8(html_raw.as_slice()).expect("utf8 html");
    assert!(html.contains("id=\"chat-index\""));
    assert!(html.contains("id=\"offline-search\""));
    assert!(html.contains(&format!("href=\"#chat-{peer_uid}\"")));
    assert!(html.contains("Hello public export!"));
    assert!(!html.contains("Secret Protected Message"));

    // 3. HTML export cancellation stops mid-flight cleanly.
    s.client.dispatch(ClientCommand::StartAccountDataExport(
        AccountExportOptions {
            format: AccountExportFormat::Html,
            include_profile: true,
            include_contacts: true,
            include_dialogs: true,
            include_messages: true,
        },
    ));
    s.client.dispatch(ClientCommand::CancelAccountDataExport);
    assert!(s.tick_until(|c| {
        matches!(
            c.snapshot_ref().data_portability.export_phase,
            ExportJobPhase::Cancelled
        )
    }));
}

#[test]
fn offline_export_parser_reads_telegram_desktop_result_json_and_rejects_bad_input() {
    let tdesktop = br#"{
        "personal_information": {"user_id": 77, "first_name": "Dmitry", "last_name": "S", "username": "dmitry", "phone_number": "+1000"},
        "contacts": {"list": [{"user_id": 42, "first_name": "Alice", "last_name": "K"}]},
        "chats": {
            "list": [
                {
                    "id": 42,
                    "name": "Alice K",
                    "messages": [
                        {"id": 10, "date_unixtime": "1770000100", "from": "Alice K", "text": ["Check ", {"type": "bold", "text": "CranGram"}, "!"], "media_type": "photo"}
                    ]
                }
            ]
        }
    }"#;
    let archive = OfflineExportArchive::parse_json(tdesktop).expect("parse tdesktop json");
    assert_eq!(
        archive.profile.as_ref().map(|p| p.name.as_str()),
        Some("Dmitry S")
    );
    assert_eq!(archive.contacts.len(), 1);
    assert_eq!(archive.chats.len(), 1);
    assert_eq!(archive.chats[0].messages[0].text, "Check CranGram!");
    assert_eq!(
        archive.chats[0].messages[0].attachment.as_deref(),
        Some("photo")
    );
    assert_eq!(archive.search_messages("crangram").len(), 1);

    assert_eq!(
        OfflineExportArchive::parse_json(b"{}"),
        Err(OfflineExportError::UnrecognizedSchema)
    );
    assert_eq!(
        OfflineExportArchive::parse_json(b""),
        Err(OfflineExportError::Empty)
    );
}

#[test]
fn history_import_checks_uploads_initializes_starts_and_supports_cancel() {
    let peer_uid = 5501_i64;
    let peer_chat = ChatId::User(peer_uid);
    let started_import_id = Arc::new(Mutex::new(None::<i64>));
    let started_c = Arc::clone(&started_import_id);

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
                    enums::Peer::User(types::PeerUser { user_id: peer_uid }),
                    1,
                )],
                messages: Vec::new(),
                chats: Vec::new(),
                users: vec![
                    sample_user(1, 11, "Owner"),
                    sample_user(peer_uid, 550, "Bob"),
                ],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }
        if CheckHistoryImport::from_bytes(query).is_ok() {
            let parsed = types::messages::HistoryImportParsed {
                pm: true,
                group: false,
                title: Some("Bob Chat".into()),
            };
            return Reply::Result(parsed.to_bytes());
        }
        if CheckHistoryImportPeer::from_bytes(query).is_ok() {
            let checked = types::messages::CheckedHistoryImportPeer {
                confirm_text: "Messages will be imported into your chat with Bob.".into(),
            };
            return Reply::Result(checked.to_bytes());
        }
        if SaveFilePart::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if InitHistoryImport::from_bytes(query).is_ok() {
            let init = types::messages::HistoryImport { id: 987_654 };
            return Reply::Result(init.to_bytes());
        }
        if let Ok(req) = StartHistoryImport::from_bytes(query) {
            *lock(&started_c) = Some(req.import_id);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::RefreshDialogs);
    assert!(s.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));

    // 1. Check transcript -> ReadyToConfirm -> Confirm -> Upload -> Init -> Start -> Completed.
    s.client
        .dispatch(ClientCommand::CheckHistoryImport(HistoryImportDraft {
            target_chat: peer_chat,
            file_name: "_chat.txt".into(),
            transcript_bytes: b"[12/29/26, 10:00:00] Bob: Hey from WhatsApp!\n".to_vec(),
            media_count: 0,
        }));
    assert!(s.tick_until(|c| {
        matches!(
            c.snapshot_ref().data_portability.import_phase,
            HistoryImportPhase::ReadyToConfirm(_)
        )
    }));

    s.client.dispatch(ClientCommand::ConfirmHistoryImport);
    assert!(s.tick_until(|c| {
        matches!(
            c.snapshot_ref().data_portability.import_phase,
            HistoryImportPhase::Completed {
                import_id: 987_654,
                ..
            }
        )
    }));
    assert_eq!(*lock(&started_import_id), Some(987_654));

    // 2. Cancelling while checking transitions cleanly to Cancelled.
    s.client
        .dispatch(ClientCommand::CheckHistoryImport(HistoryImportDraft {
            target_chat: peer_chat,
            file_name: "_chat.txt".into(),
            transcript_bytes: b"[12/29/26, 10:05:00] Bob: Second file\n".to_vec(),
            media_count: 0,
        }));
    s.client.dispatch(ClientCommand::CancelHistoryImport);
    assert!(s.tick_until(|c| {
        matches!(
            c.snapshot_ref().data_portability.import_phase,
            HistoryImportPhase::Cancelled
        )
    }));
}
