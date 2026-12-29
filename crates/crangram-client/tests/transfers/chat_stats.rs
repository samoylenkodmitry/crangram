//! Channel and supergroup statistics, async graph loading, and paginated public post forwards (`G10`)
//! exercised through public client commands and an in-memory Telegram DC.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ChatId, ChatStatsPayload, ClientCommand, StatsGraphSlot, StatsGraphState,
    parse_stats_graph_json,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::GetDialogs,
            stats::{
                GetBroadcastStats, GetMegagroupStats, GetMessagePublicForwards, GetMessageStats,
                LoadAsyncGraph,
            },
        },
        types,
    },
};

use super::support::{Reply, SignedIn};

fn sample_channel(
    id: i64,
    access_hash: i64,
    title: &str,
    username: Option<&str>,
    broadcast: bool,
) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: true,
        left: false,
        broadcast,
        verified: false,
        megagroup: !broadcast,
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
        access_hash: Some(access_hash),
        title: title.into(),
        username: username.map(str::to_owned),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(2_400),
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

fn sample_user(id: i64, first: &str, last: Option<&str>) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: false,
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
        access_hash: Some(id * 10),
        first_name: Some(first.into()),
        last_name: last.map(str::to_owned),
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

fn channel_dialog(channel_id: i64, top_message: i32) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: enums::Peer::Channel(types::PeerChannel { channel_id }),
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
        pts: Some(1),
        draft: None,
        folder_id: None,
        ttl_period: None,
    }))
}

fn ready_graph(json: &str) -> enums::StatsGraph {
    enums::StatsGraph::StatsGraph(types::StatsGraph {
        json: types::DataJson {
            data: json.to_owned(),
        },
        zoom_token: Some("zoom_tok".to_owned()),
    })
}

fn async_graph(token: &str) -> enums::StatsGraph {
    enums::StatsGraph::Async(types::StatsGraphAsync {
        token: token.to_owned(),
    })
}

fn err_graph(reason: &str) -> enums::StatsGraph {
    enums::StatsGraph::Error(types::StatsGraphError {
        error: reason.to_owned(),
    })
}

fn pair(current: f64, previous: f64) -> types::StatsAbsValueAndPrev {
    types::StatsAbsValueAndPrev { current, previous }
}

fn forward_message(
    channel_id: i64,
    msg_id: i32,
    date: i32,
    views: i32,
    text: &str,
) -> enums::PublicForward {
    enums::PublicForward::Message(types::PublicForwardMessage {
        message: enums::Message::Message(Box::new(types::Message {
            out: false,
            mentioned: false,
            media_unread: false,
            silent: false,
            post: true,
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
            id: msg_id,
            from_id: None,
            from_boosts_applied: None,
            from_rank: None,
            peer_id: enums::Peer::Channel(types::PeerChannel { channel_id }),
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
            views: Some(views),
            forwards: Some(4),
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
        })),
    })
}

#[test]
fn broadcast_stats_decodes_metrics_async_graphs_and_paginated_public_forwards() {
    let channel_id = 7701;
    let chat = ChatId::Channel(channel_id);

    let parsed = parse_stats_graph_json(
        r#"{"columns":[["x",100,200],["y0",12,48],["y1",3,9]],"names":{"y0":"Views","y1":"Shares"}}"#,
    );
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].label, "Views");
    assert_eq!(parsed[0].values, vec![12.0, 48.0]);
    assert_eq!(parsed[1].label, "Shares");
    assert_eq!(parsed[1].values, vec![3.0, 9.0]);

    let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
        dialogs: vec![channel_dialog(channel_id, 401)],
        messages: vec![],
        topics: None,
        chats: vec![sample_channel(
            channel_id,
            88_123,
            "Daily Engineering",
            Some("daily_eng"),
            true,
        )],
        users: vec![],
    }));

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(dialogs.to_bytes());
        }
        if let Ok(req) = GetBroadcastStats::from_bytes(data) {
            assert!(matches!(
                req.channel,
                enums::InputChannel::InputChannel(c)
                    if c.channel_id == channel_id && c.access_hash == 88_123
            ));
            let stats = types::stats::BroadcastStats {
                period: types::StatsDateRangeDays {
                    min_date: 1_700_000_000,
                    max_date: 1_700_604_800,
                },
                followers: pair(1_500.0, 1_200.0),
                views_per_post: pair(820.0, 700.0),
                shares_per_post: pair(45.0, 30.0),
                reactions_per_post: pair(60.0, 50.0),
                views_per_story: pair(100.0, 80.0),
                shares_per_story: pair(5.0, 4.0),
                reactions_per_story: pair(12.0, 10.0),
                enabled_notifications: types::StatsPercentValue {
                    part: 1_080.0,
                    total: 1_500.0,
                },
                growth_graph: ready_graph(
                    r#"{"columns":[["x",1,2,3],["y0",1200,1350,1500]],"names":{"y0":"Total"}}"#,
                ),
                followers_graph: async_graph("tok_followers_async"),
                mute_graph: err_graph("Not enough data"),
                top_hours_graph: async_graph("tok_top_hours"),
                interactions_graph: err_graph("Empty"),
                iv_interactions_graph: err_graph("Empty"),
                views_by_source_graph: err_graph("Empty"),
                new_followers_by_source_graph: err_graph("Empty"),
                languages_graph: err_graph("Empty"),
                reactions_by_emotion_graph: err_graph("Empty"),
                story_interactions_graph: err_graph("Empty"),
                story_reactions_by_emotion_graph: err_graph("Empty"),
                recent_posts_interactions: vec![enums::PostInteractionCounters::Message(Box::new(
                    types::PostInteractionCountersMessage {
                        msg_id: 401,
                        views: 940,
                        forwards: 18,
                        reactions: 55,
                    },
                ))],
            };
            return Reply::Result(stats.to_bytes());
        }
        if let Ok(req) = LoadAsyncGraph::from_bytes(data) {
            assert_eq!(req.token, "tok_top_hours");
            return Reply::Result(
                ready_graph(
                    r#"{"columns":[["x",0,6,12],["y0",10,95,210]],"names":{"y0":"Hourly"}}"#,
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = GetMessageStats::from_bytes(data) {
            assert_eq!(req.msg_id, 401);
            let resp = types::stats::MessageStats {
                views_graph: ready_graph(
                    r#"{"columns":[["x",1,2],["y0",320,940]],"names":{"y0":"Views"}}"#,
                ),
                reactions_by_emotion_graph: err_graph("No emotion split"),
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = GetMessagePublicForwards::from_bytes(data) {
            assert_eq!(req.msg_id, 401);
            let resp = if req.offset.is_empty() {
                types::stats::PublicForwards {
                    count: 2,
                    forwards: vec![forward_message(
                        9001,
                        12,
                        1_700_500_000,
                        420,
                        "First repost snippet",
                    )],
                    next_offset: Some("page2_cursor".to_owned()),
                    chats: vec![sample_channel(
                        9001,
                        1,
                        "Rust Digest",
                        Some("rust_digest"),
                        true,
                    )],
                    users: vec![],
                }
            } else {
                assert_eq!(req.offset, "page2_cursor");
                types::stats::PublicForwards {
                    count: 2,
                    forwards: vec![
                        forward_message(9001, 12, 1_700_500_000, 420, "First repost snippet"),
                        forward_message(9002, 55, 1_700_500_500, 810, "Second repost snippet"),
                    ],
                    next_offset: None,
                    chats: vec![
                        sample_channel(9001, 1, "Rust Digest", Some("rust_digest"), true),
                        sample_channel(9002, 2, "Systems Weekly", Some("sys_weekly"), true),
                    ],
                    users: vec![],
                }
            };
            return Reply::Result(resp.to_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));

    // 1. Open broadcast channel statistics.
    app.client.dispatch(ClientCommand::OpenChatStats { chat });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_stats;
        !s.loading && s.payload.is_some()
    }));

    {
        let stats = &app.client.snapshot_ref().chat_stats;
        assert!(stats.open);
        assert_eq!(stats.title, "Daily Engineering");
        let Some(ChatStatsPayload::Broadcast(b)) = &stats.payload else {
            panic!("expected broadcast stats payload");
        };
        assert!((b.followers.current - 1_500.0).abs() < 0.01);
        assert!((b.followers.delta - 300.0).abs() < 0.01);
        assert!((b.enabled_notifications.percent - 72.0).abs() < 0.1);
        assert_eq!(b.recent_posts.len(), 1);
        assert_eq!(b.recent_posts[0].message_id, 401);
        assert!(matches!(
            &b.graphs[0].state,
            StatsGraphState::Ready { series, .. }
                if series.len() == 1 && series[0].values == vec![1200.0, 1350.0, 1500.0]
        ));
    }

    // 2. Resolve deferred TopHours async graph.
    app.client.dispatch(ClientCommand::LoadStatsAsyncGraph {
        slot: StatsGraphSlot::TopHours,
        token: "tok_top_hours".to_owned(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        matches!(
            &c.snapshot_ref().chat_stats.payload,
            Some(ChatStatsPayload::Broadcast(b))
                if b.graphs.iter().any(|g| {
                    g.slot == StatsGraphSlot::TopHours
                        && matches!(g.state, StatsGraphState::Ready { .. })
                })
        )
    }));

    // 3. Open post statistics + public forwards page 1.
    app.client.dispatch(ClientCommand::OpenMessageStats {
        chat,
        message_id: 401,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_stats
            .message_stats
            .as_ref()
            .is_some_and(|m| !m.loading && m.public_forwards.len() == 1)
    }));
    {
        let msg = app
            .client
            .snapshot_ref()
            .chat_stats
            .message_stats
            .as_ref()
            .expect("message stats");
        assert_eq!(msg.public_forwards_total, 2);
        assert_eq!(msg.next_offset.as_deref(), Some("page2_cursor"));
        assert_eq!(msg.public_forwards[0].channel_title, "Rust Digest");
        assert_eq!(
            msg.public_forwards[0].channel_username.as_deref(),
            Some("rust_digest")
        );
    }

    // 4. Paginate public forwards page 2 and verify dedup.
    app.client.dispatch(ClientCommand::LoadMorePublicForwards {
        chat,
        message_id: 401,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .chat_stats
            .message_stats
            .as_ref()
            .is_some_and(|m| !m.loading_more_forwards && m.next_offset.is_none())
    }));
    {
        let msg2 = app
            .client
            .snapshot_ref()
            .chat_stats
            .message_stats
            .as_ref()
            .expect("message stats page 2");
        assert_eq!(msg2.public_forwards.len(), 2);
        assert_eq!(msg2.public_forwards[1].channel_title, "Systems Weekly");
    }

    // 5. Close post drill-down (keeps overview open), then close modal.
    app.client.dispatch(ClientCommand::CloseMessageStats);
    app.client.tick();
    assert!(app.client.snapshot_ref().chat_stats.message_stats.is_none());
    assert!(app.client.snapshot_ref().chat_stats.open);
    assert!(app.client.snapshot_ref().chat_stats.payload.is_some());

    app.client.dispatch(ClientCommand::CloseChatStats);
    app.client.tick();
    assert!(!app.client.snapshot_ref().chat_stats.open);
    assert!(app.client.snapshot_ref().chat_stats.payload.is_none());
}

#[test]
fn megagroup_stats_leaderboards_admin_errors_and_non_channel_rejection() {
    let group_id = 8801;
    let denied_id = 8802;
    let group_chat = ChatId::Channel(group_id);
    let denied_chat = ChatId::Channel(denied_id);
    let stats_rpc_count = Arc::new(AtomicUsize::new(0));
    let rpc_counter = Arc::clone(&stats_rpc_count);

    let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
        dialogs: vec![channel_dialog(group_id, 10), channel_dialog(denied_id, 11)],
        messages: vec![],
        topics: None,
        chats: vec![
            sample_channel(group_id, 555, "Rust Supergroup", None, false),
            sample_channel(denied_id, 666, "Restricted Broadcast", None, true),
        ],
        users: vec![],
    }));

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(dialogs.to_bytes());
        }
        if GetMegagroupStats::from_bytes(data).is_ok() {
            rpc_counter.fetch_add(1, Ordering::SeqCst);
            let stats = types::stats::MegagroupStats {
                period: types::StatsDateRangeDays {
                    min_date: 1_700_000_000,
                    max_date: 1_700_604_800,
                },
                members: pair(620.0, 580.0),
                messages: pair(4_200.0, 3_900.0),
                viewers: pair(410.0, 400.0),
                posters: pair(95.0, 88.0),
                growth_graph: ready_graph(
                    r#"{"columns":[["x",1,2],["y0",580,620]],"names":{"y0":"Members"}}"#,
                ),
                members_graph: err_graph("Empty"),
                new_members_by_source_graph: err_graph("Empty"),
                languages_graph: err_graph("Empty"),
                messages_graph: err_graph("Empty"),
                actions_graph: err_graph("Empty"),
                top_hours_graph: err_graph("Empty"),
                weekdays_graph: err_graph("Empty"),
                top_posters: vec![types::StatsGroupTopPoster {
                    user_id: 101,
                    messages: 240,
                    avg_chars: 64,
                }],
                top_admins: vec![types::StatsGroupTopAdmin {
                    user_id: 102,
                    deleted: 15,
                    kicked: 2,
                    banned: 1,
                }],
                top_inviters: vec![types::StatsGroupTopInviter {
                    user_id: 103,
                    invitations: 19,
                }],
                users: vec![
                    sample_user(101, "Alice", Some("Core")),
                    sample_user(102, "Bob", Some("Mod")),
                    sample_user(103, "Carol", None),
                ],
            };
            return Reply::Result(stats.to_bytes());
        }
        if GetBroadcastStats::from_bytes(data).is_ok() {
            rpc_counter.fetch_add(1, Ordering::SeqCst);
            return Reply::Error(400, "CHAT_ADMIN_REQUIRED".to_owned());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() == 2));

    // 1. Non-channel chat is rejected immediately without any RPC.
    app.client.dispatch(ClientCommand::OpenChatStats {
        chat: ChatId::User(42),
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().chat_stats.open);
    assert!(app.client.snapshot_ref().chat_stats.error.is_some());
    assert_eq!(stats_rpc_count.load(Ordering::SeqCst), 0);

    // 2. Supergroup statistics decode KPIs and leaderboards with resolved user names.
    app.client
        .dispatch(ClientCommand::OpenChatStats { chat: group_chat });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_stats;
        !s.loading && s.payload.is_some()
    }));
    {
        let Some(ChatStatsPayload::Megagroup(m)) = &app.client.snapshot_ref().chat_stats.payload
        else {
            panic!("expected megagroup stats payload");
        };
        assert!((m.members.current - 620.0).abs() < 0.01);
        assert_eq!(m.top_posters[0].display_name, "Alice Core");
        assert_eq!(m.top_posters[0].messages, 240);
        assert_eq!(m.top_admins[0].display_name, "Bob Mod");
        assert_eq!(m.top_admins[0].deleted, 15);
        assert_eq!(m.top_inviters[0].display_name, "Carol");
        assert_eq!(m.top_inviters[0].invitations, 19);
    }

    // 3. CHAT_ADMIN_REQUIRED surfaces an honest administrator error message.
    app.client
        .dispatch(ClientCommand::OpenChatStats { chat: denied_chat });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_stats;
        !s.loading && s.error.is_some()
    }));
    let err = app
        .client
        .snapshot_ref()
        .chat_stats
        .error
        .as_deref()
        .expect("admin required error");
    assert!(err.contains("Administrator"), "unexpected error: {err}");
}
