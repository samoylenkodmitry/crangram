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
    ranking_with(sample_user(20, "Bob", "bob", 2002))
}

fn ranking_with(first: enums::User) -> Vec<u8> {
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
                    // Duplicate peer with lower rating must remain tracked for rating resets.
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
            first,
            sample_user(30, "HelperBot", "helperbot", 3003),
        ],
    })
    .to_bytes()
}

#[test]
fn top_peers_load_single_remove_exact_categories_rollback_and_opt_out_refresh_guard() {
    let get_calls = Arc::new(Mutex::new(0usize));
    let reset_calls = Arc::new(Mutex::new(Vec::<(i64, TopPeerCategoryKind)>::new()));
    let toggle_calls = Arc::new(Mutex::new(Vec::<bool>::new()));
    let fail_reset_for = Arc::new(Mutex::new(Some((30i64, TopPeerCategoryKind::BotsPm))));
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
            let cat = TopPeerCategoryKind::from_tl(&req.category)
                .unwrap_or(TopPeerCategoryKind::Correspondents);
            lock(&reset_dc).push((uid, cat));
            let mut fail_target = lock(&fail_reset_dc);
            if *fail_target == Some((uid, cat)) {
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

    // 2. Single remove fails for HelperBot (30, BotsPm) -> rolls back & exposes error.
    app.client.dispatch(ClientCommand::RemoveTopPeer {
        chat: ChatId::User(30),
        category: TopPeerCategoryKind::BotsPm,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.busy));
    assert_eq!(app.client.snapshot_ref().top_peers.peers.len(), 3);
    assert!(app.client.snapshot_ref().top_peers.error.is_some());

    // 3. Single remove for Bob (20) resets BOTH Correspondents and BotsPm using each exact category.
    lock(&reset_calls).clear();
    app.client.dispatch(ClientCommand::RemoveTopPeer {
        chat: ChatId::User(20),
        category: TopPeerCategoryKind::Correspondents,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.busy));
    assert_eq!(
        *lock(&reset_calls),
        vec![
            (20, TopPeerCategoryKind::Correspondents),
            (20, TopPeerCategoryKind::BotsPm),
        ],
        "removing a peer present in multiple categories must reset every category membership"
    );
    let remaining: Vec<ChatId> = app
        .client
        .snapshot_ref()
        .top_peers
        .peers
        .iter()
        .map(|p| p.chat_id)
        .collect();
    assert_eq!(remaining, vec![ChatId::User(30), ChatId::User(10)]);

    // 4. Clear all resets remaining peers; set failure on Alice (10, Correspondents) to prove partial rollback.
    *lock(&fail_reset_for) = Some((10, TopPeerCategoryKind::Correspondents));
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

    // 7. Refresh after opt-out MUST NOT restore hidden results or send GetTopPeers.
    let gets_while_opted_out = *lock(&get_calls);
    app.client.dispatch(ClientCommand::RefreshTopPeers);
    app.client.tick();
    for _ in 0..5 {
        app.client.tick();
    }
    assert!(!app.client.snapshot_ref().top_peers.enabled);
    assert!(app.client.snapshot_ref().top_peers.peers.is_empty());
    assert_eq!(
        *lock(&get_calls),
        gets_while_opted_out,
        "refresh while opted out must not fetch or restore hidden top peers"
    );

    // 8. Re-enabling dispatches ToggleTopPeers(true) and refetches contacts.getTopPeers.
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
fn top_peers_paginates_past_first_page_and_clear_all_resets_every_category_membership() {
    let get_requests = Arc::new(Mutex::new(Vec::<(i32, bool, bool)>::new()));
    let reset_calls = Arc::new(Mutex::new(Vec::<(i64, TopPeerCategoryKind)>::new()));

    let get_dc = Arc::clone(&get_requests);
    let reset_dc = Arc::clone(&reset_calls);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetTopPeers::from_bytes(data) {
            lock(&get_dc).push((req.offset, req.correspondents, req.bots_pm));
            if req.offset == 0 {
                let mut correspondents = Vec::new();
                let mut users = Vec::new();
                for idx in 1..=20i64 {
                    correspondents.push(types::TopPeer {
                        peer: enums::Peer::User(types::PeerUser { user_id: idx }),
                        rating: 100.0 - idx as f64,
                    });
                    users.push(sample_user(
                        idx,
                        &format!("User{idx}"),
                        &format!("user{idx}"),
                        10_000 + idx,
                    ));
                }
                users.push(sample_user(30, "HelperBot", "helperbot", 30_000));
                return Reply::Result(
                    enums::contacts::TopPeers::TopPeers(types::contacts::TopPeers {
                        categories: vec![
                            types::TopPeerCategoryPeers {
                                category: enums::TopPeerCategory::Correspondents(
                                    types::TopPeerCategoryCorrespondents,
                                ),
                                count: 22,
                                peers: correspondents,
                            },
                            types::TopPeerCategoryPeers {
                                category: enums::TopPeerCategory::BotsPm(
                                    types::TopPeerCategoryBotsPm,
                                ),
                                count: 2,
                                peers: vec![
                                    // Peer 20 is in both Correspondents and BotsPm.
                                    types::TopPeer {
                                        peer: enums::Peer::User(types::PeerUser { user_id: 20 }),
                                        rating: 1.5,
                                    },
                                    types::TopPeer {
                                        peer: enums::Peer::User(types::PeerUser { user_id: 30 }),
                                        rating: 50.5,
                                    },
                                ],
                            },
                        ],
                        chats: vec![],
                        users,
                    })
                    .to_bytes(),
                );
            }
            // Second page at offset 20 returns the remaining 2 Correspondents (21 and 22).
            let reply = enums::contacts::TopPeers::TopPeers(types::contacts::TopPeers {
                categories: vec![types::TopPeerCategoryPeers {
                    category: enums::TopPeerCategory::Correspondents(
                        types::TopPeerCategoryCorrespondents,
                    ),
                    count: 22,
                    peers: vec![
                        types::TopPeer {
                            peer: enums::Peer::User(types::PeerUser { user_id: 21 }),
                            rating: 9.0,
                        },
                        types::TopPeer {
                            peer: enums::Peer::User(types::PeerUser { user_id: 22 }),
                            rating: 8.0,
                        },
                    ],
                }],
                chats: vec![],
                users: vec![
                    sample_user(21, "User21", "user21", 10_021),
                    sample_user(22, "User22", "user22", 10_022),
                ],
            })
            .to_bytes();
            return Reply::Result(reply);
        }
        if let Ok(req) = ResetTopPeerRating::from_bytes(data) {
            let uid = match req.peer {
                enums::InputPeer::User(u) => u.user_id,
                _ => 0,
            };
            let cat = TopPeerCategoryKind::from_tl(&req.category)
                .unwrap_or(TopPeerCategoryKind::Correspondents);
            lock(&reset_dc).push((uid, cat));
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    // Wait for BOTH pages to finish loading: 22 Correspondents + HelperBot (30) = 23 unique display peers.
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().top_peers;
        !s.loading && s.peers.len() == 23
    }));
    let reqs = lock(&get_requests).clone();
    assert_eq!(
        reqs,
        vec![(0, true, true), (20, true, false)],
        "second page must request offset=20 only for categories with count > loaded"
    );

    // Clear All must reset ALL 24 (peer, category) memberships — including BOTH categories for peer 20 AND page-2 peers 21, 22!
    app.client.dispatch(ClientCommand::ClearAllTopPeers);
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().top_peers;
        !s.busy && s.peers.is_empty()
    }));
    let resets = lock(&reset_calls).clone();
    assert_eq!(
        resets.len(),
        24,
        "clear all must reset all 22 Correspondents + 2 BotsPm memberships"
    );
    assert!(resets.contains(&(20, TopPeerCategoryKind::Correspondents)));
    assert!(resets.contains(&(20, TopPeerCategoryKind::BotsPm)));
    assert!(resets.contains(&(21, TopPeerCategoryKind::Correspondents)));
    assert!(resets.contains(&(22, TopPeerCategoryKind::Correspondents)));
    assert!(resets.contains(&(30, TopPeerCategoryKind::BotsPm)));
}

#[test]
fn top_peers_disabled_response_marks_account_opted_out_and_ignores_refresh() {
    let get_calls = Arc::new(Mutex::new(0usize));
    let get_dc = Arc::clone(&get_calls);

    let mut app = SignedIn::new(move |data| {
        if GetTopPeers::from_bytes(data).is_ok() {
            *lock(&get_dc) += 1;
            return Reply::Result(
                enums::contacts::TopPeers::Disabled(types::contacts::TopPeersDisabled).to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.enabled));
    assert!(app.client.snapshot_ref().top_peers.peers.is_empty());
    assert!(app.client.snapshot_ref().top_peers.error.is_none());

    let before_refresh = *lock(&get_calls);
    app.client.dispatch(ClientCommand::RefreshTopPeers);
    app.client.tick();
    for _ in 0..5 {
        app.client.tick();
    }
    assert!(!app.client.snapshot_ref().top_peers.enabled);
    assert!(app.client.snapshot_ref().top_peers.peers.is_empty());
    assert_eq!(*lock(&get_calls), before_refresh);
}

fn frequent_with_avatar(query: &[u8]) -> Reply {
    if GetTopPeers::from_bytes(query).is_ok() {
        let mut peer = sample_user(20, "Bob", "bob", 2002);
        let enums::User::User(user) = &mut peer else {
            panic!("missing user");
        };
        user.photo = Some(enums::UserProfilePhoto::UserProfilePhoto(
            types::UserProfilePhoto {
                has_video: false,
                personal: false,
                photo_id: 702,
                stripped_thumb: None,
                dc_id: 2,
            },
        ));
        return Reply::Result(ranking_with(peer));
    }
    if let Ok(req) = crangram_tl::api::functions::upload::GetFile::from_bytes(query)
        && let enums::InputFileLocation::InputPeerPhotoFileLocation(location) = req.location
    {
        assert_eq!(location.photo_id, 702);
        assert!(!location.big);
        return super::support::file(b"sample avatar".to_vec());
    }
    Reply::Silence
}

#[test]
fn visible_suggestions_load_the_small_photo_once_without_opening_a_chat() {
    let requests = Arc::new(Mutex::new(0));
    let seen = Arc::clone(&requests);
    let mut app = SignedIn::new(move |query| {
        if crangram_tl::api::functions::upload::GetFile::from_bytes(query).is_ok() {
            *lock(&seen) += 1;
        }
        frequent_with_avatar(query)
    });
    let chat = ChatId::User(20);
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.peers.is_empty()));
    // The fixture opens its initial chat before the first snapshot is published.
    app.client.dispatch(ClientCommand::OpenChat(None));
    assert_eq!(*lock(&requests), 0);
    app.client.dispatch(ClientCommand::LoadTopPeerAvatar(chat));
    app.client.dispatch(ClientCommand::LoadTopPeerAvatar(chat));
    assert!(app.tick_until(|c| c.snapshot_ref().top_peers.peers[0].avatar_bytes.is_some()));
    app.client.dispatch(ClientCommand::RefreshTopPeers);
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.loading));
    let state = app.client.snapshot_ref();
    assert_eq!(
        state.top_peers.peers[0].avatar_bytes.as_deref(),
        Some(b"sample avatar".as_slice())
    );
    assert!(state.recent_searches.is_empty());
    assert_eq!(state.active_chat, None);
    assert_eq!(*lock(&requests), 1);
}

#[test]
fn a_late_photo_reaches_frequent_and_recent_before_the_dialog_arrives() {
    let mut app = SignedIn::new(frequent_with_avatar);
    let chat = ChatId::User(20);
    assert!(app.tick_until(|c| !c.snapshot_ref().top_peers.peers.is_empty()));
    app.client.dispatch(ClientCommand::OpenSearchChat(chat));
    assert!(app.tick_until(|c| c.snapshot_ref().data_usage.usage.photos.bytes_received > 0));
    let state = app.client.snapshot_ref();
    assert!(!state.dialogs.iter().any(|row| row.id == chat));
    assert_eq!(state.top_peers.peers[0].chat_id, chat);
    assert_eq!(
        state.top_peers.peers[0].avatar_bytes.as_deref(),
        Some(b"sample avatar".as_slice())
    );
    assert_eq!(
        state.recent_searches[0].avatar_bytes.as_deref(),
        Some(b"sample avatar".as_slice())
    );
}

#[test]
fn search_opens_a_frequent_peer_before_its_dialog_arrives() {
    let mut app = SignedIn::new(|data| {
        if GetTopPeers::from_bytes(data).is_ok() {
            return Reply::Result(sample_top_peers_reply());
        }
        Reply::Silence
    });
    let chat = ChatId::User(20);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .top_peers
            .peers
            .iter()
            .any(|p| p.chat_id == chat)
    }));
    assert!(
        !app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .any(|d| d.id == chat)
    );
    app.client.dispatch(ClientCommand::OpenSearchChat(chat));
    assert!(app.tick_until(|c| c.snapshot_ref().active_chat == Some(chat)));
    let recent = &app.client.snapshot_ref().recent_searches;
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].id, chat);
    assert_eq!(recent[0].title, "Bob");
    app.client.dispatch(ClientCommand::ForgetRecentSearch(chat));
    assert!(app.tick_until(|c| c.snapshot_ref().recent_searches.is_empty()));
    assert!(
        app.client
            .snapshot_ref()
            .top_peers
            .peers
            .iter()
            .any(|p| p.chat_id == chat)
    );
}
