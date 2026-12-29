//! Synchronized recently contacted & frequent peers (`D10`) through public client commands
//! against an in-memory MTProto data center.

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, TopPeerCategoryKind};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::contacts::{GetTopPeers, ResetTopPeerRating, ToggleTopPeers},
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, first_name: &str, username: &str, access_hash: i64) -> enums::User {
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
        first_name: Some(first_name.into()),
        last_name: None,
        username: Some(username.into()),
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

fn sample_top_peers_reply() -> Vec<u8> {
    enums::contacts::TopPeers::TopPeers(types::contacts::TopPeers {
        categories: vec![
            types::TopPeerCategoryPeers {
                category: enums::TopPeerCategory::Correspondents(
                    types::TopPeerCategoryCorrespondents,
                ),
                count: 2,
                peers: vec![
                    types::TopPeer {
                        peer: enums::Peer::User(types::PeerUser { user_id: 10 }),
                        rating: 4.5,
                    },
                    types::TopPeer {
                        peer: enums::Peer::User(types::PeerUser { user_id: 20 }),
                        rating: 9.2,
                    },
                ],
            },
            types::TopPeerCategoryPeers {
                category: enums::TopPeerCategory::BotsPm(types::TopPeerCategoryBotsPm),
                count: 2,
                peers: vec![
                    // Duplicate peer with lower rating must not overwrite higher correspondent score.
                    types::TopPeer {
                        peer: enums::Peer::User(types::PeerUser { user_id: 20 }),
                        rating: 1.0,
                    },
                    types::TopPeer {
                        peer: enums::Peer::User(types::PeerUser { user_id: 30 }),
                        rating: 6.8,
                    },
                ],
            },
        ],
        chats: vec![],
        users: vec![
            sample_user(10, "Alice", "alice", 1001),
            sample_user(20, "Bob", "bob", 2002),
            sample_user(30, "HelperBot", "helperbot", 3003),
        ],
    })
    .to_bytes()
}

#[test]
fn top_peers_load_single_remove_clear_all_partial_rollback_and_opt_out_toggle() {
    let get_calls = Arc::new(Mutex::new(0usize));
    let reset_calls = Arc::new(Mutex::new(Vec::<i64>::new()));
    let toggle_calls = Arc::new(Mutex::new(Vec::<bool>::new()));
    let fail_reset_for = Arc::new(Mutex::new(Some(30i64)));
    let fail_next_toggle = Arc::new(Mutex::new(true));

    let get_dc = Arc::clone(&get_calls);
    let reset_dc = Arc::clone(&reset_calls);
    let toggle_dc = Arc::clone(&toggle_calls);
    let fail_reset_dc = Arc::clone(&fail_reset_for);
    let fail_toggle_dc = Arc::clone(&fail_next_toggle);

    let mut app = SignedIn::new(move |data| {
        if GetTopPeers::from_bytes(data).is_ok() {
            *lock(&get_dc) += 1;
            return Reply::Result(sample_top_peers_reply());
        }
        if let Ok(req) = ResetTopPeerRating::from_bytes(data) {
            let uid = match req.peer {
                enums::InputPeer::User(u) => u.user_id,
                _ => 0,
            };
            lock(&reset_dc).push(uid);
            let mut fail_target = lock(&fail_reset_dc);
            if *fail_target == Some(uid) {
                *fail_target = None;
                return Reply::Error(400, "PEER_ID_INVALID".into());
            }
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = ToggleTopPeers::from_bytes(data) {
            lock(&toggle_dc).push(req.enabled);
            let mut should_fail = lock(&fail_toggle_dc);
            if *should_fail {
                *should_fail = false;
                return Reply::Error(500, "RPC_CALL_FAIL".into());
            }
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    // 1. Initial sync loads & sorts deduplicated top peers descending by rating: Bob (9.2), HelperBot (6.8), Alice (4.5).
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.peers.is_empty()));
    let ids: Vec<ChatId> = app
        .client
        .snapshot_ref()
        .top_peers
        .peers
        .iter()
        .map(|p| p.chat_id)
        .collect();
    assert_eq!(
        ids,
        vec![ChatId::User(20), ChatId::User(30), ChatId::User(10)]
    );
    assert_eq!(
        app.client.snapshot_ref().top_peers.peers[0].category,
        TopPeerCategoryKind::Correspondents
    );

    // 2. Single remove fails for HelperBot (30) -> rolls back & exposes error.
    app.client.dispatch(ClientCommand::RemoveTopPeer {
        chat: ChatId::User(30),
        category: TopPeerCategoryKind::BotsPm,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.busy));
    assert_eq!(app.client.snapshot_ref().top_peers.peers.len(), 3);
    assert!(app.client.snapshot_ref().top_peers.error.is_some());

    // 3. Single remove succeeds for Bob (20).
    app.client.dispatch(ClientCommand::RemoveTopPeer {
        chat: ChatId::User(20),
        category: TopPeerCategoryKind::Correspondents,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.busy));
    let remaining: Vec<ChatId> = app
        .client
        .snapshot_ref()
        .top_peers
        .peers
        .iter()
        .map(|p| p.chat_id)
        .collect();
    assert_eq!(remaining, vec![ChatId::User(30), ChatId::User(10)]);

    // 4. Clear all resets remaining peers; set failure on Alice (10) to prove partial rollback.
    *lock(&fail_reset_for) = Some(10);
    app.client.dispatch(ClientCommand::ClearAllTopPeers);
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.busy));
    let after_partial: Vec<ChatId> = app
        .client
        .snapshot_ref()
        .top_peers
        .peers
        .iter()
        .map(|p| p.chat_id)
        .collect();
    assert_eq!(after_partial, vec![ChatId::User(10)]);
    assert!(app.client.snapshot_ref().top_peers.error.is_some());

    // 5. Toggle opt-out fails once -> restores enabled=true & Alice (10).
    app.client
        .dispatch(ClientCommand::SetTopPeersEnabled(false));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.busy));
    assert!(app.client.snapshot_ref().top_peers.enabled);
    assert_eq!(app.client.snapshot_ref().top_peers.peers.len(), 1);
    assert!(app.client.snapshot_ref().top_peers.error.is_some());

    // 6. Toggle opt-out succeeds -> enabled=false & peers cleared.
    app.client
        .dispatch(ClientCommand::SetTopPeersEnabled(false));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.busy));
    assert!(!app.client.snapshot_ref().top_peers.enabled);
    assert!(app.client.snapshot_ref().top_peers.peers.is_empty());

    // 7. Re-enabling dispatches ToggleTopPeers(true) and refetches contacts.getTopPeers.
    let before_refetch = *lock(&get_calls);
    app.client.dispatch(ClientCommand::SetTopPeersEnabled(true));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().top_peers;
        s.enabled && !s.busy && !s.loading && s.peers.len() == 3
    }));
    assert!(*lock(&get_calls) > before_refetch);
    assert_eq!(*lock(&toggle_calls), vec![false, false, true]);
}

#[test]
fn top_peers_disabled_response_marks_account_opted_out() {
    let mut app = SignedIn::new(move |data| {
        if GetTopPeers::from_bytes(data).is_ok() {
            return Reply::Result(
                enums::contacts::TopPeers::Disabled(types::contacts::TopPeersDisabled).to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.enabled));
    assert!(app.client.snapshot_ref().top_peers.peers.is_empty());
    assert!(app.client.snapshot_ref().top_peers.error.is_none());
}
