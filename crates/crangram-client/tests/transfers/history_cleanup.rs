//! Exercises permission-aware chat history deletion (date ranges, pagination, revoke/for_everyone)
//! and per-chat + account-wide automatic deletion timers (`M15`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, HistoryDay, HistoryDeleteAudience, HistoryDeleteRequest,
    HistoryDeleteScope, SearchDates,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn};

fn message_on_day(peer: enums::Peer, id: i32, day: i64, text: &str) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: true,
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
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: 5 })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: peer,
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: (day * 86_400 + 3_600) as i32,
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

fn channel_chat(id: i64, title: &str, admin_delete: bool) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: false,
        left: false,
        broadcast: true,
        verified: false,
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
        access_hash: Some(id * 37),
        title: title.to_owned(),
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: admin_delete.then_some(types::ChatAdminRights {
            change_info: false,
            post_messages: true,
            edit_messages: false,
            delete_messages: true,
            ban_users: false,
            invite_users: false,
            pin_messages: false,
            add_admins: false,
            anonymous: false,
            manage_call: false,
            other: false,
            manage_topics: false,
            post_stories: false,
            edit_stories: false,
            delete_stories: false,
            manage_direct_messages: false,
            manage_ranks: false,
            manage_linked_peers: false,
            manage_welcome_messages: false,
        }),
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(100),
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

#[test]
fn delete_history_date_range_paginates_revokes_and_preserves_messages_on_error() {
    let requests = Arc::new(Mutex::new(
        Vec::<(bool, bool, i32, Option<i32>, Option<i32>)>::new(),
    ));
    let fail_once = Arc::new(Mutex::new(true));
    let reqs_dc = Arc::clone(&requests);
    let fail_dc = Arc::clone(&fail_once);
    let page_num = Arc::new(Mutex::new(0u32));
    let page_dc = Arc::clone(&page_num);

    let peer = enums::Peer::User(types::PeerUser { user_id: 77 });
    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![
                        message_on_day(peer.clone(), 30, 20_003, "After range"),
                        message_on_day(peer.clone(), 20, 20_001, "Inside range"),
                        message_on_day(peer.clone(), 10, 20_000, "Before range"),
                    ],
                    topics: Vec::new(),
                    chats: Vec::new(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::DeleteHistory::from_bytes(body) {
            reqs_dc.lock().expect("lock").push((
                req.just_clear,
                req.revoke,
                req.max_id,
                req.min_date,
                req.max_date,
            ));
            let mut fail = fail_dc.lock().expect("lock");
            if *fail {
                *fail = false;
                return Reply::Error(400, "HISTORY_DELETE_RETRY".to_owned());
            }
            let mut p = page_dc.lock().expect("lock");
            *p += 1;
            let offset = if *p == 1 { 1 } else { 0 };
            return Reply::Result(
                types::messages::AffectedHistory {
                    pts: 10 + *p as i32,
                    pts_count: 1,
                    offset,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_messages.len() == 3));

    let from = HistoryDay::from_unix_days(20_001).expect("from");
    let through = HistoryDay::from_unix_days(20_002).expect("through");
    let range = SearchDates {
        from: Some(from),
        through: Some(through),
    };

    // Invalid inverted range sends zero RPCs.
    app.client
        .dispatch(ClientCommand::DeleteChatHistory(HistoryDeleteRequest {
            chat: CHAT,
            scope: HistoryDeleteScope::DateRange(SearchDates {
                from: Some(through),
                through: Some(from),
            }),
            audience: HistoryDeleteAudience::Everyone,
        }));
    app.client.tick();
    assert!(requests.lock().expect("lock").is_empty());

    // First attempt errors -> local messages stay intact.
    let req = HistoryDeleteRequest {
        chat: CHAT,
        scope: HistoryDeleteScope::DateRange(range),
        audience: HistoryDeleteAudience::Everyone,
    };
    app.client.dispatch(ClientCommand::DeleteChatHistory(req));
    assert!(app.tick_until(|c| c.snapshot().status_banner.is_some()));
    assert_eq!(app.client.snapshot().active_messages.len(), 3);

    // Retry paginates across offset=1 -> offset=0 and prunes ONLY the in-range message.
    app.client.dispatch(ClientCommand::DeleteChatHistory(req));
    assert!(app.tick_until(|c| c.snapshot().active_messages.len() == 2));

    let remaining: Vec<i64> = app
        .client
        .snapshot()
        .active_messages
        .iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(remaining, vec![10, 30]);

    let recorded = requests.lock().expect("lock").clone();
    assert_eq!(recorded.len(), 3);
    for &(just_clear, revoke, max_id, min_date, max_date) in &recorded {
        assert!(just_clear);
        assert!(revoke);
        assert_eq!(max_id, 30);
        assert_eq!(min_date, Some(20_001 * 86_400 - 1));
        assert_eq!(max_date, Some(20_003 * 86_400));
    }
}

#[test]
fn basic_group_disables_and_rejects_date_range_deletion() {
    const GROUP_ID: i64 = 707;
    let group_chat = ChatId::Group(GROUP_ID);
    let delete_rpcs = Arc::new(Mutex::new(0u32));
    let del_dc = Arc::clone(&delete_rpcs);
    let chats = vec![enums::Chat::Chat(Box::new(types::Chat {
        creator: true,
        left: false,
        deactivated: false,
        call_active: false,
        call_not_empty: false,
        noforwards: false,
        id: GROUP_ID,
        title: "Legacy Group".to_owned(),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        participants_count: 3,
        date: 1_700_000_000,
        version: 1,
        migrated_to: None,
        admin_rights: None,
        default_banned_rights: None,
    }))];

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetHistory::from_bytes(body) {
            if matches!(req.peer, enums::InputPeer::Chat(_)) {
                return Reply::Result(
                    types::messages::Messages {
                        messages: vec![message_on_day(
                            enums::Peer::Chat(types::PeerChat { chat_id: GROUP_ID }),
                            5,
                            20_005,
                            "Group msg",
                        )],
                        topics: Vec::new(),
                        chats: chats.clone(),
                        users: Vec::new(),
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::Messages {
                    messages: Vec::new(),
                    topics: Vec::new(),
                    chats: chats.clone(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if functions::messages::DeleteHistory::from_bytes(body).is_ok() {
            *del_dc.lock().expect("lock") += 1;
            return Reply::Result(
                types::messages::AffectedHistory {
                    pts: 2,
                    pts_count: 1,
                    offset: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_chat == Some(CHAT)));
    app.client
        .dispatch(ClientCommand::OpenChat(Some(group_chat)));
    assert!(app.tick_until(|c| {
        c.snapshot().active_chat == Some(group_chat) && c.snapshot().active_messages.len() == 1
    }));
    app.client.dispatch(ClientCommand::OpenChatInfo(group_chat));
    app.client.tick();
    let caps = app
        .client
        .snapshot()
        .chat_info
        .expect("group info")
        .history_cleanup;
    assert!(!caps.can_delete_date_range);

    app.client
        .dispatch(ClientCommand::DeleteChatHistory(HistoryDeleteRequest {
            chat: group_chat,
            scope: HistoryDeleteScope::DateRange(SearchDates {
                from: HistoryDay::from_unix_days(20_005),
                through: HistoryDay::from_unix_days(20_005),
            }),
            audience: HistoryDeleteAudience::SelfOnly,
        }));
    app.client.tick();
    assert_eq!(*delete_rpcs.lock().expect("lock"), 0);
    assert_eq!(app.client.snapshot().active_messages.len(), 1);
}

#[test]
fn channel_history_delete_and_ttl_respect_permissions_and_live_updates() {
    const MEMBER_CH: i64 = 901;
    const ADMIN_CH: i64 = 902;
    let member_chat = ChatId::Channel(MEMBER_CH);
    let admin_chat = ChatId::Channel(ADMIN_CH);

    let channel_deletes = Arc::new(Mutex::new(Vec::<(i64, bool)>::new()));
    let ttl_sets = Arc::new(Mutex::new(Vec::<(i64, i32)>::new()));
    let del_dc = Arc::clone(&channel_deletes);
    let ttl_dc = Arc::clone(&ttl_sets);

    let chats = vec![
        channel_chat(MEMBER_CH, "ReadOnlyNews", false),
        channel_chat(ADMIN_CH, "OwnedNews", true),
    ];

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetHistory::from_bytes(body) {
            let cid = match req.peer {
                enums::InputPeer::Channel(ch) => Some(ch.channel_id),
                _ => None,
            };
            if let Some(cid) = cid {
                return Reply::Result(
                    types::messages::ChannelMessages {
                        inexact: false,
                        pts: 1,
                        count: 1,
                        offset_id_offset: None,
                        messages: vec![message_on_day(
                            enums::Peer::Channel(types::PeerChannel { channel_id: cid }),
                            5,
                            20_005,
                            "Post",
                        )],
                        topics: Vec::new(),
                        chats: chats.clone(),
                        users: Vec::new(),
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::Messages {
                    messages: Vec::new(),
                    topics: Vec::new(),
                    chats: chats.clone(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::channels::DeleteHistory::from_bytes(body) {
            let cid = match req.channel {
                enums::InputChannel::InputChannel(ch) => ch.channel_id,
                _ => 0,
            };
            del_dc.lock().expect("lock").push((cid, req.for_everyone));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: Vec::new(),
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_700_000_200,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::SetHistoryTtl::from_bytes(body) {
            let cid = match req.peer {
                enums::InputPeer::Channel(ch) => ch.channel_id,
                _ => 0,
            };
            ttl_dc.lock().expect("lock").push((cid, req.period));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::PeerHistoryTtl(types::UpdatePeerHistoryTtl {
                        peer: enums::Peer::Channel(types::PeerChannel { channel_id: cid }),
                        ttl_period: (req.period > 0).then_some(req.period),
                    })],
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_700_000_300,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_chat == Some(CHAT)));

    // Open non-admin channel: date-range delete & TTL update must send zero RPCs,
    // A stale Everyone request must not erase the member's own history either.
    app.client
        .dispatch(ClientCommand::OpenChat(Some(member_chat)));
    assert!(app.tick_until(|c| {
        c.snapshot().active_chat == Some(member_chat) && c.snapshot().active_messages.len() == 1
    }));
    app.client
        .dispatch(ClientCommand::OpenChatInfo(member_chat));
    app.client.tick();
    let member_caps = app
        .client
        .snapshot()
        .chat_info
        .expect("member info")
        .history_cleanup;
    assert!(!member_caps.can_revoke_for_everyone);
    assert!(!member_caps.can_delete_date_range);
    assert!(!member_caps.can_set_auto_delete);

    app.client
        .dispatch(ClientCommand::DeleteChatHistory(HistoryDeleteRequest {
            chat: member_chat,
            scope: HistoryDeleteScope::DateRange(SearchDates {
                from: HistoryDay::from_unix_days(20_005),
                through: HistoryDay::from_unix_days(20_005),
            }),
            audience: HistoryDeleteAudience::SelfOnly,
        }));
    app.client.dispatch(ClientCommand::SetChatHistoryTtl {
        chat: member_chat,
        period: 86_400,
    });
    app.client.tick();
    assert!(channel_deletes.lock().expect("lock").is_empty());
    assert!(ttl_sets.lock().expect("lock").is_empty());

    app.client
        .dispatch(ClientCommand::DeleteChatHistory(HistoryDeleteRequest {
            chat: member_chat,
            scope: HistoryDeleteScope::All,
            audience: HistoryDeleteAudience::Everyone,
        }));
    app.client.tick();
    assert!(channel_deletes.lock().expect("lock").is_empty());
    assert_eq!(app.client.snapshot_ref().active_messages.len(), 1);
    app.client
        .dispatch(ClientCommand::ClearChatHistory(member_chat));
    assert!(app.tick_until(|c| c.snapshot().active_messages.is_empty()));
    assert_eq!(
        *channel_deletes.lock().expect("lock"),
        vec![(MEMBER_CH, false)]
    );

    // Admin channel allows for_everyone=true and SetChatHistoryTtl.
    app.client
        .dispatch(ClientCommand::OpenChat(Some(admin_chat)));
    assert!(app.tick_until(|c| {
        c.snapshot().active_chat == Some(admin_chat) && c.snapshot().active_messages.len() == 1
    }));
    app.client.dispatch(ClientCommand::OpenChatInfo(admin_chat));
    app.client.tick();
    let admin_caps = app
        .client
        .snapshot()
        .chat_info
        .expect("admin info")
        .history_cleanup;
    assert!(admin_caps.can_revoke_for_everyone);
    assert!(!admin_caps.can_delete_date_range);
    assert!(admin_caps.can_set_auto_delete);

    app.client.dispatch(ClientCommand::SetChatHistoryTtl {
        chat: admin_chat,
        period: 604_800,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .chat_info
            .as_ref()
            .is_some_and(|i| i.history_cleanup.auto_delete_ttl == 604_800)
    }));
    assert_eq!(*ttl_sets.lock().expect("lock"), vec![(ADMIN_CH, 604_800)]);

    app.client
        .dispatch(ClientCommand::DeleteChatHistory(HistoryDeleteRequest {
            chat: admin_chat,
            scope: HistoryDeleteScope::All,
            audience: HistoryDeleteAudience::Everyone,
        }));
    assert!(app.tick_until(|c| c.snapshot().active_messages.is_empty()));
    assert_eq!(
        *channel_deletes.lock().expect("lock"),
        vec![(MEMBER_CH, false), (ADMIN_CH, true)]
    );
}

#[test]
fn default_history_ttl_loads_saves_and_keeps_previous_period_on_error() {
    let fail_save = Arc::new(Mutex::new(true));
    let fail_dc = Arc::clone(&fail_save);
    let saved_periods = Arc::new(Mutex::new(Vec::<i32>::new()));
    let saved_dc = Arc::clone(&saved_periods);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetDefaultHistoryTtl::from_bytes(body).is_ok() {
            return Reply::Result(types::DefaultHistoryTtl { period: 86_400 }.to_bytes());
        }
        if let Ok(req) = functions::messages::SetDefaultHistoryTtl::from_bytes(body) {
            saved_dc.lock().expect("lock").push(req.period);
            let mut fail = fail_dc.lock().expect("lock");
            if *fail {
                *fail = false;
                return Reply::Error(400, "TTL_PERIOD_INVALID".to_owned());
            }
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    app.client.dispatch(ClientCommand::LoadDefaultHistoryTtl);
    assert!(app.tick_until(|c| c.snapshot().default_history_ttl.loaded));
    assert_eq!(app.client.snapshot().default_history_ttl.period, 86_400);

    // Failed save retains previous period and surfaces error.
    app.client
        .dispatch(ClientCommand::SetDefaultHistoryTtl(604_800));
    assert!(app.tick_until(|c| {
        let s = c.snapshot().default_history_ttl;
        !s.loading && s.error.is_some()
    }));
    assert_eq!(app.client.snapshot().default_history_ttl.period, 86_400);

    // Successful save updates period and clears error.
    app.client
        .dispatch(ClientCommand::SetDefaultHistoryTtl(604_800));
    assert!(app.tick_until(|c| {
        let s = c.snapshot().default_history_ttl;
        !s.loading && s.error.is_none() && s.period == 604_800
    }));
    assert_eq!(*saved_periods.lock().expect("lock"), vec![604_800, 604_800]);
}

#[test]
fn channel_delete_rejects_malformed_reply_and_preserves_messages_above_max_id() {
    const CH: i64 = 955;
    let ch = ChatId::Channel(CH);
    let chats = vec![channel_chat(CH, "Ops", true)];
    let attempt = Arc::new(Mutex::new(0u32));
    let attempt_dc = Arc::clone(&attempt);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetHistory::from_bytes(body) {
            if matches!(req.peer, enums::InputPeer::Channel(_)) {
                return Reply::Result(
                    types::messages::ChannelMessages {
                        inexact: false,
                        pts: 1,
                        count: 1,
                        offset_id_offset: None,
                        messages: vec![message_on_day(
                            enums::Peer::Channel(types::PeerChannel { channel_id: CH }),
                            5,
                            20_005,
                            "Old post",
                        )],
                        topics: Vec::new(),
                        chats: chats.clone(),
                        users: Vec::new(),
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::Messages {
                    messages: Vec::new(),
                    topics: Vec::new(),
                    chats: chats.clone(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if functions::channels::DeleteHistory::from_bytes(body).is_ok() {
            let mut n = attempt_dc.lock().expect("lock");
            *n += 1;
            if *n == 1 {
                return Reply::Result(true.to_bytes());
            }
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::NewChannelMessage(
                        types::UpdateNewChannelMessage {
                            message: message_on_day(
                                enums::Peer::Channel(types::PeerChannel { channel_id: CH }),
                                9,
                                20_005,
                                "Concurrent newer post",
                            ),
                            pts: 2,
                            pts_count: 1,
                        },
                    )],
                    users: Vec::new(),
                    chats: chats.clone(),
                    date: 1_700_000_500,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_chat == Some(CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(Some(ch)));
    assert!(app.tick_until(|c| {
        c.snapshot().active_chat == Some(ch) && c.snapshot().active_messages.len() == 1
    }));

    // Attempt 1 returns malformed bytes -> local message 5 MUST NOT be pruned.
    app.client.dispatch(ClientCommand::ClearChatHistory(ch));
    assert!(app.tick_until(|c| c.snapshot().status_banner.is_some()));
    assert_eq!(
        app.client
            .snapshot()
            .active_messages
            .iter()
            .map(|m| m.id)
            .collect::<Vec<_>>(),
        vec![5]
    );

    // Attempt 2 confirms deletion up to max_id=5 while delivering newer message 9 -> 5 pruned, 9 kept.
    app.client.dispatch(ClientCommand::ClearChatHistory(ch));
    assert!(app.tick_until(|c| {
        c.snapshot()
            .active_messages
            .iter()
            .map(|m| m.id)
            .collect::<Vec<_>>()
            == vec![9]
    }));
}

#[test]
fn messages_delete_incomplete_pagination_keeps_messages_and_reports_incomplete() {
    let peer = enums::Peer::User(types::PeerUser { user_id: 77 });
    let pages = Arc::new(Mutex::new(0u32));
    let pages_dc = Arc::clone(&pages);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![message_on_day(peer.clone(), 12, 20_002, "Still here")],
                    topics: Vec::new(),
                    chats: Vec::new(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if functions::messages::DeleteHistory::from_bytes(body).is_ok() {
            let mut count = pages_dc.lock().expect("lock");
            *count += 1;
            return Reply::Result(
                types::messages::AffectedHistory {
                    pts: 10 + *count as i32,
                    pts_count: 1,
                    offset: 1,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_messages.len() == 1));
    app.client.dispatch(ClientCommand::ClearChatHistory(CHAT));
    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("incomplete"))
    }));
    assert_eq!(*pages.lock().expect("lock"), 32);
    assert_eq!(app.client.snapshot().active_messages.len(), 1);
}

#[test]
fn secret_chat_self_only_clear_sends_no_flush_and_everyone_waits_for_delivery() {
    const SECRET_ID: i32 = 4242;
    const DH_PRIME: [u8; 256] = [
        0xC7, 0x1C, 0xAE, 0xB9, 0xC6, 0xB1, 0xC9, 0x04, 0x8E, 0x6C, 0x52, 0x2F, 0x70, 0xF1, 0x3F,
        0x73, 0x98, 0x0D, 0x40, 0x23, 0x8E, 0x3E, 0x21, 0xC1, 0x49, 0x34, 0xD0, 0x37, 0x56, 0x3D,
        0x93, 0x0F, 0x48, 0x19, 0x8A, 0x0A, 0xA7, 0xC1, 0x40, 0x58, 0x22, 0x94, 0x93, 0xD2, 0x25,
        0x30, 0xF4, 0xDB, 0xFA, 0x33, 0x6F, 0x6E, 0x0A, 0xC9, 0x25, 0x13, 0x95, 0x43, 0xAE, 0xD4,
        0x4C, 0xCE, 0x7C, 0x37, 0x20, 0xFD, 0x51, 0xF6, 0x94, 0x58, 0x70, 0x5A, 0xC6, 0x8C, 0xD4,
        0xFE, 0x6B, 0x6B, 0x13, 0xAB, 0xDC, 0x97, 0x46, 0x51, 0x29, 0x69, 0x32, 0x84, 0x54, 0xF1,
        0x8F, 0xAF, 0x8C, 0x59, 0x5F, 0x64, 0x24, 0x77, 0xFE, 0x96, 0xBB, 0x2A, 0x94, 0x1D, 0x5B,
        0xCD, 0x1D, 0x4A, 0xC8, 0xCC, 0x49, 0x88, 0x07, 0x08, 0xFA, 0x9B, 0x37, 0x8E, 0x3C, 0x4F,
        0x3A, 0x90, 0x60, 0xBE, 0xE6, 0x7C, 0xF9, 0xA4, 0xA4, 0xA6, 0x95, 0x81, 0x10, 0x51, 0x90,
        0x7E, 0x16, 0x27, 0x53, 0xB5, 0x6B, 0x0F, 0x6B, 0x41, 0x0D, 0xBA, 0x74, 0xD8, 0xA8, 0x4B,
        0x2A, 0x14, 0xB3, 0x14, 0x4E, 0x0E, 0xF1, 0x28, 0x47, 0x54, 0xFD, 0x17, 0xED, 0x95, 0x0D,
        0x59, 0x65, 0xB4, 0xB9, 0xDD, 0x46, 0x58, 0x2D, 0xB1, 0x17, 0x8D, 0x16, 0x9C, 0x6B, 0xC4,
        0x65, 0xB0, 0xD6, 0xFF, 0x9C, 0xA3, 0x92, 0x8F, 0xEF, 0x5B, 0x9A, 0xE4, 0xE4, 0x18, 0xFC,
        0x15, 0xE8, 0x3E, 0xBE, 0xA0, 0xF8, 0x7F, 0xA9, 0xFF, 0x5E, 0xED, 0x70, 0x05, 0x0D, 0xED,
        0x28, 0x49, 0xF4, 0x7B, 0xF9, 0x59, 0xD9, 0x56, 0x85, 0x0C, 0xE9, 0x29, 0x85, 0x1F, 0x0D,
        0x81, 0x15, 0xF6, 0x35, 0xB1, 0x05, 0xEE, 0x2E, 0x4E, 0x15, 0xD0, 0x4B, 0x24, 0x54, 0xBF,
        0x6F, 0x4F, 0xAD, 0xF0, 0x34, 0xB1, 0x04, 0x03, 0x11, 0x9C, 0xD8, 0xE3, 0xB9, 0x2F, 0xCC,
        0x5B,
    ];

    let secret_chat = ChatId::Secret(SECRET_ID);
    let notify_seen = Arc::new(Mutex::new(false));
    let notify_dc = Arc::clone(&notify_seen);
    let ready_to_count = Arc::new(Mutex::new(false));
    let ready_dc = Arc::clone(&ready_to_count);
    let flush_rpcs = Arc::new(Mutex::new(0u32));
    let flush_dc = Arc::clone(&flush_rpcs);
    let fail_flush = Arc::new(Mutex::new(true));
    let fail_dc = Arc::clone(&fail_flush);
    let peer_accept = Arc::new(Mutex::new(None::<(Vec<u8>, i64)>));
    let peer_dc = Arc::clone(&peer_accept);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetDhConfig::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::DhConfig::DhConfig(Box::new(types::messages::DhConfig {
                    g: 3,
                    p: DH_PRIME.to_vec(),
                    version: 1,
                    random: vec![0x33; 256],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::RequestEncryption::from_bytes(body) {
            let dh = crangram_secret::DhConfig { g: 3, p: &DH_PRIME };
            let priv_b = [0x22u8; 256];
            let (_, g_b, fp) = crangram_secret::SecretChat::accept_incoming(
                crangram_secret::SecretChatId(SECRET_ID),
                9999,
                5,
                dh,
                &req.g_a,
                &priv_b,
                1_700_000_000,
            )
            .expect("incoming secret chat");
            *peer_dc.lock().expect("lock") = Some((g_b, fp));
            return Reply::Result(
                enums::EncryptedChat::Waiting(Box::new(types::EncryptedChatWaiting {
                    id: SECRET_ID,
                    access_hash: 9999,
                    date: 1_700_000_000,
                    admin_id: 5,
                    participant_id: 77,
                }))
                .to_bytes(),
            );
        }
        if functions::messages::SendMessage::from_bytes(body).is_ok()
            && let Some((g_b, fp)) = peer_dc.lock().expect("lock").take()
        {
            return Reply::Update(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::Encryption(types::UpdateEncryption {
                        chat: enums::EncryptedChat::EncryptedChat(Box::new(types::EncryptedChat {
                            id: SECRET_ID,
                            access_hash: 9999,
                            date: 1_700_000_001,
                            admin_id: 5,
                            participant_id: 77,
                            g_a_or_b: g_b,
                            key_fingerprint: fp,
                        })),
                        date: 1_700_000_001,
                    })],
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_700_000_001,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        if functions::messages::SendEncrypted::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::SentEncryptedMessage::SentEncryptedMessage(
                    types::messages::SentEncryptedMessage {
                        date: 1_700_000_100,
                    },
                )
                .to_bytes(),
            );
        }
        if functions::messages::SendEncryptedService::from_bytes(body).is_ok() {
            if *ready_dc.lock().expect("lock") {
                *flush_dc.lock().expect("lock") += 1;
                let mut fail = fail_dc.lock().expect("lock");
                if *fail {
                    *fail = false;
                    return Reply::Error(400, "ENCRYPTION_DECLINED".to_owned());
                }
            } else {
                *notify_dc.lock().expect("lock") = true;
            }
            return Reply::Result(
                enums::messages::SentEncryptedMessage::SentEncryptedMessage(
                    types::messages::SentEncryptedMessage {
                        date: 1_700_000_200,
                    },
                )
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    // Establish an active secret chat through the public StartSecretChat handshake.
    app.client.dispatch(ClientCommand::StartSecretChat {
        user_id: 77,
        access_hash: 0,
    });
    assert!(app.tick_until(|c| {
        peer_accept.lock().expect("lock").is_some() && c.snapshot().active_chat == Some(secret_chat)
    }));
    app.client
        .dispatch(ClientCommand::OpenChatInfo(secret_chat));
    app.client.dispatch(ClientCommand::SendText {
        chat: CHAT,
        text: "activate secret".to_owned(),
        entities: Vec::new(),
        reply_to_id: None,
        preview: crangram_client::LinkPreview::Automatic,
        quote: None,
        delivery_mode: crangram_client::SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|c| {
        *notify_seen.lock().expect("lock")
            && c.snapshot()
                .chat_info
                .as_ref()
                .is_some_and(|i| i.chat == secret_chat && i.history_cleanup.can_revoke_for_everyone)
    }));
    *ready_to_count.lock().expect("lock") = true;

    app.client
        .dispatch(ClientCommand::OpenChat(Some(secret_chat)));
    app.client.dispatch(ClientCommand::SendText {
        chat: secret_chat,
        text: "Local only check".to_owned(),
        entities: Vec::new(),
        reply_to_id: None,
        preview: crangram_client::LinkPreview::Automatic,
        quote: None,
        delivery_mode: crangram_client::SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|c| {
        c.snapshot().active_chat == Some(secret_chat) && !c.snapshot().active_messages.is_empty()
    }));

    // 1. SelfOnly clear clears local messages and sends ZERO SendEncryptedService RPCs.
    app.client
        .dispatch(ClientCommand::ClearChatHistory(secret_chat));
    assert!(app.tick_until(|c| c.snapshot().active_messages.is_empty()));
    assert_eq!(*flush_rpcs.lock().expect("lock"), 0);

    // 2. DateRange + Everyone on a secret chat is rejected cleanly with zero flush RPCs.
    app.client.dispatch(ClientCommand::SendText {
        chat: secret_chat,
        text: "Peer flush check".to_owned(),
        entities: Vec::new(),
        reply_to_id: None,
        preview: crangram_client::LinkPreview::Automatic,
        quote: None,
        delivery_mode: crangram_client::SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|c| c.snapshot().active_messages.len() == 1));
    app.client
        .dispatch(ClientCommand::DeleteChatHistory(HistoryDeleteRequest {
            chat: secret_chat,
            scope: HistoryDeleteScope::DateRange(SearchDates {
                from: HistoryDay::from_unix_days(20_005),
                through: HistoryDay::from_unix_days(20_005),
            }),
            audience: HistoryDeleteAudience::Everyone,
        }));
    app.client.tick();
    assert_eq!(*flush_rpcs.lock().expect("lock"), 0);
    assert_eq!(app.client.snapshot().active_messages.len(), 1);

    // 3. Everyone flush waits for confirmed SendEncryptedService delivery:
    //    RPC error keeps local message intact; confirmed delivery prunes ONLY snapshot IDs
    //    and preserves concurrent messages regardless of non-monotonic random IDs.
    let everyone_req = HistoryDeleteRequest {
        chat: secret_chat,
        scope: HistoryDeleteScope::All,
        audience: HistoryDeleteAudience::Everyone,
    };
    app.client
        .dispatch(ClientCommand::DeleteChatHistory(everyone_req));
    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("Failed to clear history"))
    }));
    assert_eq!(*flush_rpcs.lock().expect("lock"), 1);
    assert_eq!(app.client.snapshot().active_messages.len(), 1);

    app.client
        .dispatch(ClientCommand::DeleteChatHistory(everyone_req));
    app.client.dispatch(ClientCommand::SendText {
        chat: secret_chat,
        text: "Concurrent newer secret".to_owned(),
        entities: Vec::new(),
        reply_to_id: None,
        preview: crangram_client::LinkPreview::Automatic,
        quote: None,
        delivery_mode: crangram_client::SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("both sides"))
    }));
    assert_eq!(*flush_rpcs.lock().expect("lock"), 2);
    let kept: Vec<String> = app
        .client
        .snapshot()
        .active_messages
        .iter()
        .map(|m| m.text.clone())
        .collect();
    assert_eq!(kept, vec!["Concurrent newer secret".to_owned()]);
}
