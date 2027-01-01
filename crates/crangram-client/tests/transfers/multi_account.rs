//! End-to-end offline tests for multi-account switching, cancelable Add Account,
//! isolated drafts/stores/notifications, legacy migration, free 3-account cap,
//! and independent per-account sign-out (`A05`).

use std::sync::{
    Arc,
    atomic::{AtomicI64, AtomicUsize, Ordering},
};

use crangram_client::{
    AccountKey, AuthStage, ChatId, ClientCommand, NotificationLink, NotificationQuickAction,
    ReactionKind, TelegramClient,
    storage::{
        DRAFTS_KEY, STORE_NAMESPACE, load_account_session, load_drafts, save_account_session,
        save_drafts, save_session,
    },
};
use crangram_mtproto::{DcId, Environment};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};
use cranpose_services::blob_store;

use super::{
    dialogs::settings,
    member_directory::user,
    support::{AUTH_KEY, Reply, SignedIn},
};

const ME: i64 = 5;
const FRIEND: i64 = 42;
const FRIEND_CHAT: ChatId = ChatId::User(FRIEND);
const ACCOUNT_A: AccountKey = AccountKey::new(Environment::Production, ME);
const ACCOUNT_B: AccountKey = AccountKey::new(Environment::Production, 200);
const ACCOUNT_C: AccountKey = AccountKey::new(Environment::Production, 300);

fn peer_user(user_id: i64) -> enums::Peer {
    enums::Peer::User(types::PeerUser { user_id })
}

fn single_dialog_reply(self_id: i64) -> Vec<u8> {
    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
        dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
            pinned: false,
            unread_mark: false,
            view_forum_as_messages: false,
            spam: false,
            peer: peer_user(FRIEND),
            top_message: 5,
            read_inbox_max_id: 5,
            read_outbox_max_id: 5,
            unread_count: 0,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            unread_poll_votes_count: 0,
            notify_settings: settings(0),
            pts: None,
            draft: None,
            folder_id: None,
            ttl_period: None,
        }))],
        messages: vec![enums::Message::Message(Box::new(types::Message {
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
            id: 5,
            from_id: Some(peer_user(FRIEND)),
            from_boosts_applied: None,
            from_rank: None,
            guestchat_via_from: None,
            saved_peer_id: None,
            peer_id: peer_user(FRIEND),
            fwd_from: None,
            via_bot_id: None,
            via_business_bot_id: None,
            reply_to: None,
            date: 1_760_000_000,
            message: format!("Hello to account {self_id}"),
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
        }))],
        chats: vec![],
        users: vec![user(self_id), user(FRIEND)],
        topics: None,
    }))
    .to_bytes()
}

fn empty_history_reply() -> Vec<u8> {
    enums::messages::Messages::Messages(Box::new(types::messages::Messages {
        messages: vec![],
        topics: vec![],
        chats: vec![],
        users: vec![],
    }))
    .to_bytes()
}

fn add_and_activate_account_b(app: &mut SignedIn) {
    // Register Account B with an independent auth_key (FakeDc speaks AUTH_KEY without DH)
    // and verify the live SwitchAccount path loads Account B cleanly.
    let mut rec = load_account_session(ACCOUNT_A)
        .expect("read A session")
        .expect("A session present");
    rec.user_id = Some(ACCOUNT_B.user_id);
    rec.auth_key = Some(AUTH_KEY);
    rec.home_dc = DcId(2);
    save_account_session(ACCOUNT_B, &rec).expect("save B session");
    save_session(&rec).expect("activate B session");
    app.client = TelegramClient::new();
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        matches!(snap.auth, AuthStage::Authorized)
            && snap.accounts.active_account == Some(ACCOUNT_B)
            && snap.dialogs.iter().any(|d| d.id == FRIEND_CHAT)
    }));
}

#[test]
fn add_switch_isolate_stores_route_notifications_and_sign_out_independently() {
    let active_server_uid = Arc::new(AtomicI64::new(ME));
    let send_msg_hits = Arc::new(AtomicUsize::new(0));
    let server_uid = Arc::clone(&active_server_uid);
    let msg_hits = Arc::clone(&send_msg_hits);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(data) {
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
            return Reply::Result(single_dialog_reply(server_uid.load(Ordering::Acquire)));
        }
        if functions::messages::GetHistory::from_bytes(data).is_ok() {
            return Reply::Result(empty_history_reply());
        }
        if functions::messages::SaveDraft::from_bytes(data).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if functions::messages::SetDefaultReaction::from_bytes(data).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if functions::messages::SendMessage::from_bytes(data).is_ok() {
            msg_hits.fetch_add(1, Ordering::AcqRel);
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_001,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        if functions::auth::SendCode::from_bytes(data).is_ok() {
            return Reply::Result(
                enums::auth::SentCode::SentCode(Box::new(types::auth::SentCode {
                    r#type: enums::auth::SentCodeType::App(types::auth::SentCodeTypeApp {
                        length: 5,
                    }),
                    phone_code_hash: "hash-acct-b".into(),
                    next_type: None,
                    timeout: Some(60),
                }))
                .to_bytes(),
            );
        }
        if functions::auth::SignIn::from_bytes(data).is_ok() {
            server_uid.store(ACCOUNT_B.user_id, Ordering::Release);
            return Reply::Result(
                enums::auth::Authorization::Authorization(Box::new(types::auth::Authorization {
                    setup_password_required: false,
                    otherwise_relogin_days: None,
                    tmp_sessions: None,
                    future_auth_token: None,
                    user: user(ACCOUNT_B.user_id),
                }))
                .to_bytes(),
            );
        }
        if functions::auth::LogOut::from_bytes(data).is_ok() {
            return Reply::Result(
                types::auth::LoggedOut {
                    future_auth_token: None,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == FRIEND_CHAT)));

    // Populate Account A isolated state: draft, translation target, and default reaction.
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: FRIEND_CHAT,
        text: "Draft from Account A".into(),
    });
    app.client
        .dispatch(ClientCommand::SetTranslationTargetLanguage("de".into()));
    app.client
        .dispatch(ClientCommand::SetDefaultReaction(ReactionKind::Emoji(
            "🔥".into(),
        )));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .transcribe_translate
            .preferences
            .target_lang
            == "de"
            && c.snapshot_ref().reaction_catalog.default_reaction
                == ReactionKind::Emoji("🔥".into())
    }));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].draft.as_deref(),
        Some("Draft from Account A")
    );

    // Cancelable Add Account preserves Account A completely.
    app.client.dispatch(ClientCommand::StartAddAccount);
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().auth, AuthStage::EnterPhone { .. })));
    app.client.dispatch(ClientCommand::CancelAddAccount);
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        matches!(snap.auth, AuthStage::Authorized)
            && snap.accounts.active_account == Some(ACCOUNT_A)
            && snap.dialogs.iter().any(|d| d.id == FRIEND_CHAT)
    }));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].draft.as_deref(),
        Some("Draft from Account A")
    );

    // Activate Account B and verify total store isolation from Account A.
    active_server_uid.store(ACCOUNT_B.user_id, Ordering::Release);
    add_and_activate_account_b(&mut app);
    {
        let snap = app.client.snapshot_ref();
        assert_eq!(snap.accounts.accounts.len(), 2);
        assert_eq!(snap.accounts.active_account, Some(ACCOUNT_B));
        assert_eq!(
            snap.dialogs[0].draft, None,
            "Account B must not inherit A's draft"
        );
        assert_eq!(
            snap.transcribe_translate.preferences.target_lang, "en",
            "Account B must not inherit A's translation target"
        );
        assert_ne!(
            snap.reaction_catalog.default_reaction,
            ReactionKind::Emoji("🔥".into()),
            "Account B must not inherit A's default reaction"
        );
    }

    // Write distinct isolated state for Account B on the same chat.
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: FRIEND_CHAT,
        text: "Draft from Account B".into(),
    });
    app.client
        .dispatch(ClientCommand::SetTranslationTargetLanguage("fr".into()));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .transcribe_translate
            .preferences
            .target_lang
            == "fr"
    }));

    // Notification isolation & cross-account tap routing.
    let link_a = NotificationLink::for_accounts(
        &format!("crangram://notification/production/{ME}/user/{FRIEND}/5"),
        &app.client.snapshot_ref().accounts.accounts,
    )
    .expect("Account A notification link must resolve while both accounts are signed in");
    assert!(
        NotificationLink::for_accounts(
            &format!("crangram://notification/production/999/user/{FRIEND}/5"),
            &app.client.snapshot_ref().accounts.accounts,
        )
        .is_none(),
        "unknown account link must be rejected"
    );

    // Wrong-account quick action must NEVER send a message on Account B's connection.
    app.client
        .dispatch(ClientCommand::HandleNotificationAction {
            link: link_a,
            action: NotificationQuickAction::InlineReply("Must not leak".into()),
        });
    app.client.tick();
    assert_eq!(
        send_msg_hits.load(Ordering::Acquire),
        0,
        "notification action for Account A must never run while Account B is active"
    );

    // Tapping Account A's notification while on Account B switches to Account A and opens FRIEND_CHAT.
    active_server_uid.store(ME, Ordering::Release);
    app.client.dispatch(ClientCommand::OpenNotification(link_a));
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.accounts.active_account == Some(ACCOUNT_A) && snap.active_chat == Some(FRIEND_CHAT)
    }));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].draft.as_deref(),
        Some("Draft from Account A")
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .transcribe_translate
            .preferences
            .target_lang,
        "de"
    );

    // Restart preserves both accounts and active account A's isolated state.
    app.client = TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == FRIEND_CHAT)));
    assert_eq!(app.client.snapshot_ref().accounts.accounts.len(), 2);
    assert_eq!(
        app.client.snapshot_ref().accounts.active_account,
        Some(ACCOUNT_A)
    );
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].draft.as_deref(),
        Some("Draft from Account A")
    );

    let link_b = NotificationLink::for_accounts(
        &format!(
            "crangram://notification/production/{}/user/{FRIEND}/5",
            ACCOUNT_B.user_id
        ),
        &app.client.snapshot_ref().accounts.accounts,
    )
    .expect("notification from the other signed-in account");
    let confirmed = |from| ClientCommand::SwitchForNotificationAction {
        from,
        link: link_b,
        action: NotificationQuickAction::InlineReply("From account B".into()),
    };
    // A stale review cannot move the user to another account.
    app.client.dispatch(confirmed(ACCOUNT_C));
    assert_eq!(
        app.client.snapshot_ref().accounts.active_account,
        Some(ACCOUNT_A)
    );
    assert_eq!(send_msg_hits.load(Ordering::Acquire), 0);
    active_server_uid.store(ACCOUNT_B.user_id, Ordering::Release);
    app.client.dispatch(confirmed(ACCOUNT_A));
    assert_eq!(
        app.client.snapshot_ref().accounts.active_account,
        Some(ACCOUNT_B)
    );
    assert_eq!(send_msg_hits.load(Ordering::Acquire), 0);
    assert!(app.tick_until(|_| send_msg_hits.load(Ordering::Acquire) == 1));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].draft.as_deref(),
        Some("Draft from Account B")
    );
    app.client.dispatch(confirmed(ACCOUNT_A));
    active_server_uid.store(ME, Ordering::Release);
    app.client.dispatch(ClientCommand::SwitchAccount(ACCOUNT_A));
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == FRIEND_CHAT)));
    assert_eq!(send_msg_hits.load(Ordering::Acquire), 1);

    // Independent sign-out of inactive Account B keeps Account A untouched and wipes only B's blobs.
    app.client
        .dispatch(ClientCommand::SignOutAccount(ACCOUNT_B));
    app.client.dispatch(confirmed(ACCOUNT_A));
    app.client.tick();
    assert_eq!(send_msg_hits.load(Ordering::Acquire), 1);
    {
        let snap = app.client.snapshot_ref();
        assert_eq!(snap.accounts.accounts.len(), 1);
        assert_eq!(snap.accounts.active_account, Some(ACCOUNT_A));
        assert_eq!(
            snap.dialogs[0].draft.as_deref(),
            Some("Draft from Account A")
        );
        assert!(
            NotificationLink::for_accounts(
                &format!(
                    "crangram://notification/production/{}/user/{FRIEND}/5",
                    ACCOUNT_B.user_id
                ),
                &snap.accounts.accounts,
            )
            .is_none(),
            "signed-out Account B notifications must be rejected"
        );
    }
    assert!(
        load_account_session(ACCOUNT_B)
            .expect("read B session")
            .is_none(),
        "Account B session blob must be removed on sign-out"
    );

    // Re-add Account B, then sign out active Account B via LogOut -> automatically switches to Account A!
    active_server_uid.store(ACCOUNT_B.user_id, Ordering::Release);
    add_and_activate_account_b(&mut app);
    active_server_uid.store(ME, Ordering::Release);
    app.client.dispatch(ClientCommand::LogOut);
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        matches!(snap.auth, AuthStage::Authorized)
            && snap.accounts.active_account == Some(ACCOUNT_A)
            && snap.accounts.accounts.len() == 1
            && snap.dialogs.iter().any(|d| d.id == FRIEND_CHAT)
    }));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].draft.as_deref(),
        Some("Draft from Account A")
    );

    // Signing out the final remaining account transitions cleanly to EnterPhone and clears A's drafts.
    app.client.dispatch(ClientCommand::LogOut);
    assert!(app.tick_until(|c| matches!(c.snapshot_ref().auth, AuthStage::EnterPhone { .. })));
    assert!(app.client.snapshot_ref().accounts.accounts.is_empty());
    assert!(
        load_account_session(ACCOUNT_A)
            .expect("read A session")
            .is_none()
    );
    assert!(load_drafts().expect("drafts empty").is_empty());
}

#[test]
fn legacy_single_account_blobs_migrate_and_free_tier_caps_at_three_accounts() {
    let _app = SignedIn::new(|_| Reply::Silence);

    // Simulate a legacy single-account install before accounts_index existed.
    let store = blob_store();
    let _ = store.remove(STORE_NAMESPACE, "accounts_index");
    let _ = store.remove(
        STORE_NAMESPACE,
        &format!("drafts_{}", ACCOUNT_A.storage_suffix()),
    );
    let mut legacy_drafts = std::collections::HashMap::new();
    legacy_drafts.insert(FRIEND_CHAT.stable_key(), "Legacy draft".to_owned());
    let saved_a = load_account_session(ACCOUNT_A)
        .expect("read A")
        .expect("A exists");
    let _ = store.remove(STORE_NAMESPACE, "session");
    save_drafts(&legacy_drafts).expect("write legacy drafts");
    assert!(
        store
            .read(STORE_NAMESPACE, DRAFTS_KEY)
            .expect("read legacy")
            .is_some()
    );
    save_session(&saved_a).expect("restore A session");

    // Booting TelegramClient migrates legacy drafts into Account A and removes unscoped key.
    let mut client = TelegramClient::new();
    assert!(
        store
            .read(STORE_NAMESPACE, DRAFTS_KEY)
            .expect("legacy removed")
            .is_none(),
        "legacy unscoped drafts must be removed after migration so later accounts never inherit them"
    );
    assert_eq!(
        load_drafts()
            .expect("A drafts")
            .get(&FRIEND_CHAT.stable_key())
            .map(String::as_str),
        Some("Legacy draft")
    );

    // Register accounts B and C directly in storage to hit MAX_FREE_ACCOUNTS (3).
    for acct in [ACCOUNT_B, ACCOUNT_C] {
        let mut rec = saved_a.clone();
        rec.user_id = Some(acct.user_id);
        rec.home_dc = DcId(2);
        save_account_session(acct, &rec).expect("save extra session");
        save_session(&rec).expect("activate extra session");
        client = TelegramClient::new();
    }
    assert_eq!(client.snapshot_ref().accounts.accounts.len(), 3);
    assert!(!client.snapshot_ref().accounts.can_add_account());

    // Attempting to add a 4th account on the free tier must be rejected without dropping auth.
    client.dispatch(ClientCommand::StartAddAccount);
    client.tick();
    assert!(matches!(client.snapshot_ref().auth, AuthStage::Authorized));
    assert!(
        client
            .snapshot_ref()
            .accounts
            .error
            .as_deref()
            .is_some_and(|msg| msg.contains('3')),
        "expected free 3-account limit error"
    );
}
