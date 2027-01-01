//! Offline end-to-end tests for pinned dialog reordering, server pin limits, and batch dialog
//! actions with partial-failure isolation (`D03`).

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, DialogBatchAction};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, first_name: &str) -> enums::User {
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
        stories_unavailable: true,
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
        access_hash: Some(id * 100 + 7),
        first_name: Some(first_name.to_owned()),
        last_name: None,
        username: Some(first_name.to_lowercase()),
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

fn sample_dialog(user_id: i64, pinned: bool, unread_count: i32, top_message: i32) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: enums::Peer::User(types::PeerUser { user_id }),
        top_message,
        read_inbox_max_id: 0,
        read_outbox_max_id: 0,
        unread_count,
        unread_mentions_count: 0,
        unread_reactions_count: 0,
        unread_poll_votes_count: 0,
        notify_settings: types::PeerNotifySettings {
            show_previews: None,
            silent: None,
            mute_until: Some(0),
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
        folder_id: Some(0),
        ttl_period: None,
    }))
}

fn sample_message(user_id: i64, id: i32, date: i32, text: &str) -> enums::Message {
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
        guestchat_via_from: None,
        id,
        from_id: Some(enums::Peer::User(types::PeerUser { user_id })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::User(types::PeerUser { user_id }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date,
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
        rich_message: None,
    }))
}

fn peer_user_id(peer: &enums::InputPeer) -> Option<i64> {
    match peer {
        enums::InputPeer::User(u) => Some(u.user_id),
        _ => None,
    }
}

#[test]
fn pinned_reorder_limit_guard_and_batch_partial_failures() {
    type ReorderLog = Arc<Mutex<Vec<(i32, Vec<i64>)>>>;
    let reorders: ReorderLog = Arc::new(Mutex::new(Vec::new()));
    let pin_rpcs: Arc<Mutex<Vec<(i64, bool)>>> = Arc::new(Mutex::new(Vec::new()));
    let archive_calls: Arc<Mutex<Vec<Vec<i64>>>> = Arc::new(Mutex::new(Vec::new()));
    let fail_next_reorder: Arc<Mutex<bool>> = Arc::new(Mutex::new(true));

    let reorders_dc = Arc::clone(&reorders);
    let pins_dc = Arc::clone(&pin_rpcs);
    let archive_dc = Arc::clone(&archive_calls);
    let fail_reorder_dc = Arc::clone(&fail_next_reorder);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(body)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![
                        sample_dialog(10, true, 2, 101),
                        sample_dialog(20, true, 3, 201),
                        sample_dialog(30, false, 1, 301),
                    ],
                    messages: vec![
                        sample_message(10, 101, 1_700_000_100, "First pin"),
                        sample_message(20, 201, 1_700_000_500, "Second pin newer"),
                        sample_message(30, 301, 1_700_000_900, "Unpinned newest"),
                    ],
                    topics: None,
                    chats: Vec::new(),
                    users: vec![
                        sample_user(10, "Alice"),
                        sample_user(20, "Bob"),
                        sample_user(30, "Carol"),
                    ],
                }))
                .to_bytes(),
            );
        }
        if functions::messages::UpdateDialogFilter::from_bytes(body).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::ReorderPinnedDialogs::from_bytes(body) {
            let ids: Vec<i64> = req
                .order
                .iter()
                .filter_map(|p| match p {
                    enums::InputDialogPeer::InputDialogPeer(inner) => peer_user_id(&inner.peer),
                    _ => None,
                })
                .collect();
            reorders_dc.lock().expect("lock").push((req.folder_id, ids));
            let mut fail = fail_reorder_dc.lock().expect("lock");
            if *fail {
                *fail = false;
                return Reply::Error(400, "PEER_ID_INVALID".to_owned());
            }
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::ToggleDialogPin::from_bytes(body) {
            let uid = match &req.peer {
                enums::InputDialogPeer::InputDialogPeer(inner) => {
                    peer_user_id(&inner.peer).unwrap_or(0)
                }
                _ => 0,
            };
            pins_dc.lock().expect("lock").push((uid, req.pinned));
            if req.pinned && uid == 30 {
                return Reply::Error(400, "PINNED_DIALOGS_TOO_MUCH".to_owned());
            }
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::folders::EditPeerFolders::from_bytes(body) {
            let ids: Vec<i64> = req
                .folder_peers
                .iter()
                .filter_map(|fp| peer_user_id(&fp.peer))
                .collect();
            archive_dc.lock().expect("lock").push(ids.clone());
            // Fail any batch or single call containing user 20 so multi-peer chunk splits!
            if ids.contains(&20) {
                return Reply::Error(400, "CHAT_RESTRICTED".to_owned());
            }
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: Vec::new(),
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_700_001_000,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::account::UpdateNotifySettings::from_bytes(body) {
            let uid = match &req.peer {
                enums::InputNotifyPeer::InputNotifyPeer(inner) => {
                    peer_user_id(&inner.peer).unwrap_or(0)
                }
                _ => 0,
            };
            if uid == 20 {
                return Reply::Error(400, "PEER_ID_INVALID".to_owned());
            }
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::ReadHistory::from_bytes(body) {
            let uid = peer_user_id(&req.peer).unwrap_or(0);
            if uid == 20 {
                return Reply::Error(500, "RPC_CALL_FAIL".to_owned());
            }
            return Reply::Result(
                types::messages::AffectedMessages {
                    pts: 10,
                    pts_count: 1,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::DeleteHistory::from_bytes(body) {
            let uid = peer_user_id(&req.peer).unwrap_or(0);
            if uid == 20 {
                return Reply::Error(403, "CHAT_ADMIN_REQUIRED".to_owned());
            }
            return Reply::Result(
                types::messages::AffectedHistory {
                    pts: 12,
                    pts_count: 1,
                    offset: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    // Initial server pin order puts Alice (10) BEFORE Bob (20), even though Bob has a newer date!
    assert!(app.tick_until(|c| c.snapshot().dialogs.len() == 3));
    let initial_ids: Vec<ChatId> = app.client.snapshot().dialogs.iter().map(|d| d.id).collect();
    assert_eq!(
        initial_ids,
        vec![ChatId::User(10), ChatId::User(20), ChatId::User(30)]
    );

    check_filter_pins(&mut app);
    assert!(
        lock(&pin_rpcs).is_empty(),
        "folder pins must not change the main list"
    );
    assert!(
        lock(&reorders).is_empty(),
        "folder order belongs in the dialog filter"
    );

    // 1. Reorder fails once -> rolls back to [10, 20], then succeeds -> [20, 10].
    app.client.dispatch(ClientCommand::ReorderPinnedDialogs {
        folder_id: 0,
        order: vec![ChatId::User(20), ChatId::User(10)],
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("PEER_ID_INVALID"))
    }));
    let rolled_back: Vec<ChatId> = app.client.snapshot().dialogs.iter().map(|d| d.id).collect();
    assert_eq!(
        rolled_back,
        vec![ChatId::User(10), ChatId::User(20), ChatId::User(30)]
    );

    app.client.dispatch(ClientCommand::ReorderPinnedDialogs {
        folder_id: 0,
        order: vec![ChatId::User(20), ChatId::User(10)],
    });
    assert!(app.tick_until(|_| reorders.lock().expect("lock").len() == 2));
    let reordered: Vec<ChatId> = app.client.snapshot().dialogs.iter().map(|d| d.id).collect();
    assert_eq!(
        reordered,
        vec![ChatId::User(20), ChatId::User(10), ChatId::User(30)]
    );

    // 2. Pin limit guard: Telegram returns PINNED_DIALOGS_TOO_MUCH for Carol -> rollback + learn limit.
    app.client.dispatch(ClientCommand::PinDialog {
        chat: ChatId::User(30),
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("pin limit"))
    }));
    assert!(
        !app.client
            .snapshot()
            .dialogs
            .iter()
            .find(|d| d.id == ChatId::User(30))
            .expect("carol")
            .pinned
    );
    let pin_rpc_count = pin_rpcs.lock().expect("lock").len();
    // Second pin attempt past learned limit is blocked locally without sending another RPC.
    app.client.dispatch(ClientCommand::PinDialog {
        chat: ChatId::User(30),
        pinned: true,
    });
    app.client.tick();
    assert_eq!(pin_rpcs.lock().expect("lock").len(), pin_rpc_count);

    // 3. Batch Archive across [Alice (10), Bob (20), Secret (99)]:
    //    - Secret fails immediately (cannot archive secret chats).
    //    - Chunk [10, 20] fails because of 20 -> splits into [10] (succeeds!) and [20] (fails!).
    app.client.dispatch(ClientCommand::BatchDialogs {
        action: DialogBatchAction::Archive,
        chats: vec![ChatId::User(10), ChatId::User(20), ChatId::Secret(99)],
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .dialog_batch
            .as_ref()
            .is_some_and(|s| !s.in_progress)
    }));
    let summary = app.client.snapshot().dialog_batch.expect("batch summary");
    assert_eq!(summary.total, 3);
    assert_eq!(summary.succeeded, 1);
    assert_eq!(summary.failed.len(), 2);
    assert!(
        summary
            .failed
            .iter()
            .any(|f| f.chat_id == ChatId::Secret(99))
    );
    assert!(summary.failed.iter().any(|f| f.chat_id == ChatId::User(20)));
    // Alice moved to archive (no longer in All Chats), Bob stayed in All Chats!
    assert!(
        !app.client
            .snapshot()
            .dialogs
            .iter()
            .any(|d| d.id == ChatId::User(10))
    );
    assert!(
        app.client
            .snapshot()
            .dialogs
            .iter()
            .any(|d| d.id == ChatId::User(20))
    );

    // 4. Batch Mute across [Carol (30), Bob (20)] -> Carol muted, Bob stays unmuted & reported failed.
    app.client.dispatch(ClientCommand::BatchDialogs {
        action: DialogBatchAction::Mute,
        chats: vec![ChatId::User(30), ChatId::User(20)],
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .dialog_batch
            .as_ref()
            .is_some_and(|s| s.action == DialogBatchAction::Mute && !s.in_progress)
    }));
    let mute_summary = app.client.snapshot().dialog_batch.expect("mute summary");
    assert_eq!(mute_summary.succeeded, 1);
    assert_eq!(mute_summary.failed.len(), 1);
    assert_eq!(mute_summary.failed[0].chat_id, ChatId::User(20));
    assert!(
        app.client
            .snapshot()
            .dialogs
            .iter()
            .find(|d| d.id == ChatId::User(30))
            .expect("carol")
            .muted
    );
    assert!(
        !app.client
            .snapshot()
            .dialogs
            .iter()
            .find(|d| d.id == ChatId::User(20))
            .expect("bob")
            .muted
    );

    // 5. Batch MarkRead + ClearHistory with partial failure: Carol succeeds, Bob preserves unread & preview.
    app.client.dispatch(ClientCommand::BatchDialogs {
        action: DialogBatchAction::MarkRead,
        chats: vec![ChatId::User(30), ChatId::User(20)],
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .dialog_batch
            .as_ref()
            .is_some_and(|s| s.action == DialogBatchAction::MarkRead && !s.in_progress)
    }));
    assert_eq!(
        app.client
            .snapshot()
            .dialogs
            .iter()
            .find(|d| d.id == ChatId::User(30))
            .expect("carol")
            .unread_count,
        0
    );
    assert_eq!(
        app.client
            .snapshot()
            .dialogs
            .iter()
            .find(|d| d.id == ChatId::User(20))
            .expect("bob")
            .unread_count,
        3
    );

    app.client.dispatch(ClientCommand::BatchDialogs {
        action: DialogBatchAction::ClearHistory,
        chats: vec![ChatId::User(30), ChatId::User(20)],
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .dialog_batch
            .as_ref()
            .is_some_and(|s| s.action == DialogBatchAction::ClearHistory && !s.in_progress)
    }));
    assert!(
        app.client
            .snapshot()
            .dialogs
            .iter()
            .find(|d| d.id == ChatId::User(30))
            .expect("carol")
            .preview
            .is_empty()
    );
    assert_eq!(
        app.client
            .snapshot()
            .dialogs
            .iter()
            .find(|d| d.id == ChatId::User(20))
            .expect("bob")
            .preview,
        "Second pin newer"
    );

    app.client
        .dispatch(ClientCommand::DismissDialogBatchSummary);
    app.client.tick();
    assert!(app.client.snapshot().dialog_batch.is_none());
}

fn check_filter_pins(app: &mut SignedIn) {
    let [alice, bob, carol] = [ChatId::User(10), ChatId::User(20), ChatId::User(30)];
    app.client
        .dispatch(ClientCommand::SaveFolder(crangram_client::FolderRule {
            title: "Work".to_owned(),
            pinned_peers: vec![bob],
            include_peers: vec![alice, carol],
            ..Default::default()
        }));
    assert!(app.tick_until(|c| c.snapshot_ref().folder_rules.len() == 1));
    let folder_id = app.client.snapshot_ref().folder_rules[0].id;
    app.client.dispatch(ClientCommand::SelectFolder(folder_id));
    app.client.dispatch(ClientCommand::SetFolderPin {
        folder_id,
        chat: carol,
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.folder_rules[0].pinned_peers == [carol, bob]
            && snap
                .dialogs
                .iter()
                .filter(|d| d.pinned)
                .map(|d| d.id)
                .eq([carol, bob])
    }));
    app.client.dispatch(ClientCommand::ReorderPinnedDialogs {
        folder_id,
        order: vec![bob, carol],
    });
    assert!(app.tick_until(|c| c.snapshot_ref().folder_rules[0].pinned_peers == [bob, carol]));
    app.client.dispatch(ClientCommand::SetFolderPin {
        folder_id,
        chat: bob,
        pinned: false,
    });
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.folder_rules[0].pinned_peers == [carol]
            && snap.dialogs.iter().any(|d| d.id == bob && !d.pinned)
    }));
    app.client.dispatch(ClientCommand::SelectFolder(0));
    let main = app.client.snapshot();
    assert!(
        main.dialogs
            .iter()
            .filter(|d| d.pinned)
            .map(|d| d.id)
            .eq([alice, bob])
    );
}

#[test]
fn batch_clear_loops_positive_offset_updates_pts_and_retains_newer_messages() {
    type ClearBounds = Arc<Mutex<Vec<(i32, Option<i32>)>>>;
    let delete_boundaries: ClearBounds = Arc::new(Mutex::new(Vec::new()));
    let chunk_calls = Arc::new(Mutex::new(0usize));

    let boundaries_dc = Arc::clone(&delete_boundaries);
    let calls_dc = Arc::clone(&chunk_calls);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(body)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![sample_dialog(30, false, 0, 103)],
                    messages: vec![sample_message(30, 103, 1_700_000_050, "Old message")],
                    topics: None,
                    chats: vec![],
                    users: vec![sample_user(30, "Carol")],
                }))
                .to_bytes(),
            );
        }
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![sample_message(30, 103, 1_700_000_050, "Old message")],
                    topics: vec![],
                    chats: vec![],
                    users: vec![sample_user(30, "Carol")],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::DeleteHistory::from_bytes(body) {
            lock(&boundaries_dc).push((req.max_id, req.max_date));
            let mut calls = lock(&calls_dc);
            *calls += 1;
            if *calls == 1 {
                // Deliver a newer message (ID 105) while chunk 1 returns a positive offset!
                let arriving = enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::NewMessage(types::UpdateNewMessage {
                        message: sample_message(30, 105, 1_700_000_999, "Arrived mid-clear"),
                        pts: 42,
                        pts_count: 1,
                    })],
                    users: vec![sample_user(30, "Carol")],
                    chats: vec![],
                    date: 1_700_000_999,
                    seq: 0,
                }))
                .to_bytes();
                let first_chunk = types::messages::AffectedHistory {
                    pts: 43,
                    pts_count: 1,
                    offset: 5,
                }
                .to_bytes();
                return Reply::UpdateAndResult(arriving, first_chunk);
            }
            return Reply::Result(
                types::messages::AffectedHistory {
                    pts: 44,
                    pts_count: 1,
                    offset: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot().dialogs.is_empty()));
    app.client
        .dispatch(ClientCommand::OpenChat(Some(ChatId::User(30))));
    app.client.tick();
    assert!(app.tick_until(|c| { c.snapshot().active_messages.iter().any(|m| m.id == 103) }));

    app.client.dispatch(ClientCommand::BatchDialogs {
        action: DialogBatchAction::ClearHistory,
        chats: vec![ChatId::User(30)],
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot()
            .dialog_batch
            .as_ref()
            .is_some_and(|s| s.action == DialogBatchAction::ClearHistory && !s.in_progress)
    }));

    // Both chunks must use the exact fixed boundary captured at request time (max_id = 103, max_date = None).
    assert_eq!(
        *lock(&delete_boundaries),
        vec![(103, None), (103, None)],
        "chunked DeleteHistory must loop positive offset with fixed boundary"
    );
    let summary = app.client.snapshot().dialog_batch.expect("batch summary");
    assert_eq!(summary.succeeded, 1);
    assert!(summary.failed.is_empty());

    // Old message 103 was removed, while newer message 105 that arrived mid-clear is retained!
    let msgs = app.client.snapshot().active_messages;
    assert!(!msgs.iter().any(|m| m.id == 103));
    assert!(
        msgs.iter()
            .any(|m| m.id == 105 && m.text == "Arrived mid-clear"),
        "newer message arriving during chunked clear must be retained: {msgs:?}"
    );
    assert_eq!(
        app.client
            .snapshot()
            .dialogs
            .iter()
            .find(|d| d.id == ChatId::User(30))
            .expect("carol dialog")
            .preview,
        "Arrived mid-clear"
    );
}
