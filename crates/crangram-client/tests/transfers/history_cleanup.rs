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
        Vec::<(bool, bool, Option<i32>, Option<i32>)>::new(),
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
    for &(just_clear, revoke, min_date, max_date) in &recorded {
        assert!(just_clear);
        assert!(revoke);
        assert_eq!(min_date, Some(20_001 * 86_400 - 1));
        assert_eq!(max_date, Some(20_003 * 86_400));
    }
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
    // and Everyone audience must clamp to for_everyone=false.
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
