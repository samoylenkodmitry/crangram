//! Headless UI tests for channel & supergroup statistics and post public forwards (`G10`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    BroadcastStatsSummary, ChatId, ChatInfoView, ChatStatsPayload, ChatStatsState, ClientCommand,
    MegagroupStatsSummary, MessageStatsSummary, PostInteractionRow, PublicForwardEntry,
    SharedMediaTab, StatsDateRange, StatsGraphCard, StatsGraphSeries, StatsGraphSlot,
    StatsGraphState, StatsMetricValue, StatsPercentMetric, TopGroupAdmin, TopGroupInviter,
    TopGroupPoster,
};
use support::{conversation, render};

fn channel_info(chat: ChatId) -> ChatInfoView {
    ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat,
        title: "Daily Engineering".into(),
        username: Some("daily_eng".into()),
        phone: None,
        bio: String::new(),
        member_count: Some(1_500),
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel: true,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        avatar_bytes: None,
        avatar_color: 2,
    }
}

fn check_revenue_views(base: &crangram_client::AppSnapshot) {
    use crangram_client::{
        ChannelBalances, ChannelRevenue as Revenue, RevenueAmount, RevenueUnit, StarAmount,
    };
    let ready = Revenue::Ready(ChannelBalances {
        overall: RevenueAmount::Stars(StarAmount::from_parts(250, 0).expect("total")),
        available: RevenueAmount::Stars(StarAmount::from_parts(1, 0).expect("available")),
        current: RevenueAmount::Stars(StarAmount::from_parts(12, 250_000_000).expect("current")),
        withdrawal_enabled: false,
        next_withdrawal_at: None,
    });
    for state in [
        Revenue::Hidden,
        Revenue::Loading(RevenueUnit::Stars),
        Revenue::Failed(RevenueUnit::Stars),
        ready,
    ] {
        let mut snapshot = base.clone();
        let Some(ChatStatsPayload::Broadcast(summary)) = &mut snapshot.chat_stats.payload else {
            panic!("broadcast")
        };
        summary.revenue = state.into();
        let commands = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&commands);
        let mut robot = render(snapshot, move |cmd| record.borrow_mut().push(cmd));
        robot.set_viewport(320, 568);
        robot.wait_for_motion();
        for tag in ["chat-stats-close", "chat-stats-refresh", "stats-revenue"] {
            if let Some(bounds) = robot.find_by_tag(tag).bounds() {
                assert!(
                    bounds.x >= 0. && bounds.x + bounds.width <= 320.,
                    "{tag} {bounds:?}"
                );
            }
        }
        assert_eq!(
            robot.find_by_tag("stats-revenue").exists(),
            matches!(state, Revenue::Failed(_) | Revenue::Ready(_))
        );
        assert_eq!(
            robot.find_by_tag("stats-revenue-loading").exists(),
            state == Revenue::Loading(RevenueUnit::Stars)
        );
        assert_eq!(
            robot.find_by_tag("stats-revenue-error").exists(),
            state == Revenue::Failed(RevenueUnit::Stars)
        );
        if state == ready {
            robot
                .find_by_text("Total earned · 250 Stars")
                .assert_exists();
            robot
                .find_by_text("Current balance · 12.25 Stars")
                .assert_exists();
            robot.find_by_text("Available · 1 Star").assert_exists();
            robot
                .find_by_text("Withdrawals unavailable")
                .assert_exists();
            assert!(robot.find_by_tag("stats-revenue-switch").click());
            robot.wait_for_motion();
            assert!(commands.borrow().iter().any(|cmd| matches!(
                cmd, ClientCommand::LoadChannelRevenue(chat, RevenueUnit::Ton)
                    if Some(*chat) == base.chat_stats.chat
            )));
        }
    }
}

#[test]
fn chat_info_opens_statistics_and_broadcast_modal_dispatches_async_graph_and_post_stats() {
    let channel = ChatId::Channel(7701);

    // 1. Clicking "Statistics" in Chat Info dispatches OpenChatStats.
    let mut info_snap = conversation();
    info_snap.chat_info = Some(channel_info(channel));
    let info_cmds = Rc::new(RefCell::new(Vec::new()));
    let info_sink = Rc::clone(&info_cmds);
    let mut robot = render(info_snap, move |cmd| info_sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("chat-info-manage").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("chat-info-stats-btn").click());
    robot.wait_for_motion();
    assert!(info_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenChatStats { chat } if *chat == channel
    )));
    drop(robot);

    // 2. Broadcast statistics modal renders KPIs, notifications bar, ready + async graphs, and recent posts.
    let mut snap = conversation();
    snap.chat_stats = ChatStatsState {
        open: true,
        chat: Some(channel),
        title: "Daily Engineering".into(),
        loading: false,
        error: None,
        payload: Some(ChatStatsPayload::Broadcast(BroadcastStatsSummary {
            revenue: crangram_client::ChannelRevenue::Unloaded.into(),
            period: StatsDateRange {
                min_date: 1_700_000_000,
                max_date: 1_700_604_800,
            },
            followers: StatsMetricValue::from_pair(1_500.0, 1_200.0),
            views_per_post: StatsMetricValue::from_pair(820.0, 700.0),
            shares_per_post: StatsMetricValue::from_pair(45.0, 30.0),
            reactions_per_post: StatsMetricValue::from_pair(60.0, 50.0),
            views_per_story: StatsMetricValue::default(),
            shares_per_story: StatsMetricValue::default(),
            reactions_per_story: StatsMetricValue::default(),
            enabled_notifications: StatsPercentMetric::from_ratio(1_080.0, 1_500.0),
            graphs: vec![
                StatsGraphCard {
                    slot: StatsGraphSlot::Growth,
                    title: "Growth".into(),
                    state: StatsGraphState::Ready {
                        series: vec![StatsGraphSeries {
                            key: "y0".into(),
                            label: "Total".into(),
                            values: vec![1_200.0, 1_350.0, 1_500.0],
                        }],
                        zoom_token: None,
                    },
                },
                StatsGraphCard {
                    slot: StatsGraphSlot::TopHours,
                    title: "Views by Hour".into(),
                    state: StatsGraphState::AsyncPending {
                        token: "tok_hours_42".into(),
                        loading: false,
                    },
                },
            ],
            recent_posts: vec![PostInteractionRow {
                message_id: 401,
                is_story: false,
                views: 940,
                forwards: 18,
                reactions: 55,
            }],
        })),
        message_stats: None,
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    check_revenue_views(&snap);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("chat-stats-dialog").assert_exists();
    assert!(
        !cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadChannelRevenue(..)))
    );
    assert!(robot.find_by_tag("stats-revenue").click());
    robot.wait_for_motion();
    assert!(
        cmds.borrow()
            .iter()
            .any(|cmd| matches!(cmd,ClientCommand::LoadChannelRevenue(chat,crangram_client::RevenueUnit::Stars) if *chat==channel))
    );
    robot.find_by_tag("stats-kpi-followers").assert_exists();
    robot.find_by_tag("stats-notifications-bar").assert_exists();
    robot.find_by_tag("stats-graph-0").assert_exists();

    assert!(robot.find_by_tag("stats-load-graph-1").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadStatsAsyncGraph {
            slot: StatsGraphSlot::TopHours,
            token
        } if token == "tok_hours_42"
    )));

    assert!(robot.find_by_tag("stats-post-open-401").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenMessageStats {
            chat,
            message_id: 401
        } if *chat == channel
    )));
}

#[test]
fn message_stats_public_forwards_and_megagroup_leaderboards_render_and_dispatch() {
    let channel = ChatId::Channel(7701);

    // 1. Post statistics & public forwards drill-down dispatches load-more, open forward, and back.
    let mut post_snap = conversation();
    post_snap.chat_stats = ChatStatsState {
        open: true,
        chat: Some(channel),
        title: "Daily Engineering".into(),
        loading: false,
        error: None,
        payload: None,
        message_stats: Some(MessageStatsSummary {
            message_id: 401,
            loading: false,
            error: None,
            views_graph: StatsGraphState::Ready {
                series: vec![StatsGraphSeries {
                    key: "y0".into(),
                    label: "Views".into(),
                    values: vec![320.0, 940.0],
                }],
                zoom_token: None,
            },
            reactions_graph: StatsGraphState::Unavailable("No emotion breakdown".into()),
            public_forwards_total: 2,
            public_forwards: vec![PublicForwardEntry {
                chat_id: ChatId::Channel(9001),
                channel_title: "Rust Digest".into(),
                channel_username: Some("rust_digest".into()),
                message_id: 12,
                date: 1_700_500_000,
                views: Some(420),
                forwards: Some(4),
                snippet: "First repost snippet".into(),
            }],
            next_offset: Some("page2_cursor".into()),
            loading_more_forwards: false,
        }),
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(post_snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("stats-message-panel").assert_exists();
    assert!(robot.find_by_tag("stats-forwards-more").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMorePublicForwards {
            chat,
            message_id: 401
        } if *chat == channel
    )));

    assert!(robot.find_by_tag("stats-forward-0").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenTelegramLink(url) if url == "https://t.me/rust_digest/12"
    )));

    assert!(robot.find_by_tag("stats-message-back").click());
    robot.wait_for_motion();
    assert!(
        cmds.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CloseMessageStats))
    );
    drop(robot);

    // 2. Supergroup statistics modal renders KPIs and Top Posters / Admins / Inviters leaderboards.
    let mut group_snap = conversation();
    group_snap.chat_stats = ChatStatsState {
        open: true,
        chat: Some(ChatId::Channel(8801)),
        title: "Rust Supergroup".into(),
        loading: false,
        error: None,
        payload: Some(ChatStatsPayload::Megagroup(MegagroupStatsSummary {
            period: StatsDateRange {
                min_date: 1_700_000_000,
                max_date: 1_700_604_800,
            },
            members: StatsMetricValue::from_pair(620.0, 580.0),
            messages: StatsMetricValue::from_pair(4_200.0, 3_900.0),
            viewers: StatsMetricValue::from_pair(410.0, 400.0),
            posters: StatsMetricValue::from_pair(95.0, 88.0),
            graphs: vec![],
            top_posters: vec![TopGroupPoster {
                user_id: 101,
                display_name: "Alice Core".into(),
                messages: 240,
                avg_chars: 64,
            }],
            top_admins: vec![TopGroupAdmin {
                user_id: 102,
                display_name: "Bob Mod".into(),
                deleted: 15,
                kicked: 2,
                banned: 1,
            }],
            top_inviters: vec![TopGroupInviter {
                user_id: 103,
                display_name: "Carol".into(),
                invitations: 19,
            }],
        })),
        message_stats: None,
    };

    let mut robot = render(group_snap, |_| {});
    robot.find_by_tag("stats-kpi-members").assert_exists();
    robot.find_by_tag("stats-top-poster-101").assert_exists();
    robot.find_by_tag("stats-top-admin-102").assert_exists();
    robot.find_by_tag("stats-top-inviter-103").assert_exists();
}
