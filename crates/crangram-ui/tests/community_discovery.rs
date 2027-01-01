//! Headless UI tests for similar channel recommendations, community membership, and linked
//! community navigation (`G11`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    ChannelMembershipAction, ChatId, ChatInfoView, ClientCommand, CommunityCollapseState,
    CommunityDetailView, CommunityDiscoveryState, CommunityDiscoveryTab, CommunityLinkedPeer,
    CommunitySummary, LinkedCommunityRef, RecommendedChannelSummary, SharedMediaTab,
};
use support::{conversation, render};

fn channel_info(chat: ChatId) -> ChatInfoView {
    ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat,
        title: "Rust News".into(),
        username: Some("rust_news".into()),
        phone: None,
        bio: "Daily Rust engineering news".into(),
        member_count: Some(5_200),
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel: true,
        is_member: true,
        verified: true,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        avatar_bytes: None,
        avatar_color: 3,
    }
}

#[test]
fn chat_info_dispatches_similar_channels_and_linked_community_and_similar_modal_joins_and_opens() {
    let channel = ChatId::Channel(6101);
    let comm_id = 6900;

    // 1. Chat Info shows both "Similar" action and "Linked community" row.
    let mut info_snap = conversation();
    info_snap.chat_info = Some(channel_info(channel));
    info_snap.community_discovery = CommunityDiscoveryState {
        linked_community: Some(LinkedCommunityRef {
            for_chat: channel,
            community_id: comm_id,
            title: Some("Rust Ecosystem".into()),
        }),
        ..CommunityDiscoveryState::default()
    };
    let info_cmds = Rc::new(RefCell::new(Vec::new()));
    let info_sink = Rc::clone(&info_cmds);
    let mut robot = render(info_snap, move |cmd| info_sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("chat-info-similar-btn").click());
    robot.wait_for_motion();
    assert!(info_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenSimilarChannels { channel: Some(c) } if *c == channel
    )));

    assert!(robot.find_by_tag("chat-info-linked-community").click());
    robot.wait_for_motion();
    assert!(info_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenCommunity { community_id } if *community_id == comm_id
    )));
    drop(robot);

    // 2. Similar channels modal dispatches Join, Open, Community navigation, and Communities tab.
    let mut snap = conversation();
    snap.community_discovery = CommunityDiscoveryState {
        open: true,
        active_tab: CommunityDiscoveryTab::SimilarChannels,
        source_channel: Some(channel),
        source_title: "Rust News".into(),
        recommendations_total: Some(3),
        recommendations: vec![RecommendedChannelSummary {
            channel_id: 6201,
            access_hash: 22_001,
            title: "Systems Weekly".into(),
            username: Some("systems_weekly".into()),
            subscribers_count: Some(5_200),
            verified: true,
            joined: false,
            linked_community_id: Some(comm_id),
        }],
        ..CommunityDiscoveryState::default()
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot
        .find_by_tag("community-discovery-dialog")
        .assert_exists();
    robot.find_by_tag("similar-channel-6201").assert_exists();

    assert!(robot.find_by_tag("similar-join-6201").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ToggleCommunityMembership {
            channel_id: 6201,
            action: ChannelMembershipAction::Join
        }
    )));

    assert!(robot.find_by_tag("similar-open-6201").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenTelegramLink(url) if url == "https://t.me/systems_weekly"
    )));

    assert!(robot.find_by_tag("similar-community-6900").click());
    robot.wait_for_motion();
    assert!(
        cmds.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenCommunity { community_id: 6900 }))
    );

    assert!(robot.find_by_tag("discovery-tab-communities").click());
    robot.wait_for_motion();
    assert!(
        cmds.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenJoinedCommunities))
    );
}

#[test]
fn joined_communities_and_community_detail_dispatch_collapse_membership_and_peer_navigation() {
    let comm_id = 7900;
    let summary = CommunitySummary {
        community_id: comm_id,
        access_hash: 99_777,
        title: "CranOS Hub".into(),
        creator: true,
        joined: true,
        collapsed_in_dialogs: false,
        can_manage: true,
    };

    // 1. Joined communities list dispatches Collapse and Open Community.
    let mut list_snap = conversation();
    list_snap.community_discovery = CommunityDiscoveryState {
        open: true,
        active_tab: CommunityDiscoveryTab::Communities,
        joined_communities: vec![summary.clone()],
        ..CommunityDiscoveryState::default()
    };
    let list_cmds = Rc::new(RefCell::new(Vec::new()));
    let list_sink = Rc::clone(&list_cmds);
    let mut robot = render(list_snap, move |cmd| list_sink.borrow_mut().push(cmd));

    robot.find_by_tag("joined-community-7900").assert_exists();
    assert!(robot.find_by_tag("community-collapse-7900").click());
    robot.wait_for_motion();
    assert!(list_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetCommunityCollapsed {
            community_id: 7900,
            state: CommunityCollapseState::Collapsed
        }
    )));
    assert!(robot.find_by_tag("community-open-7900").click());
    robot.wait_for_motion();
    assert!(
        list_cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenCommunity { community_id: 7900 }))
    );
    drop(robot);

    // 2. Community detail view renders linked peers and dispatches Join, Open, Leave, and Back.
    let mut detail_snap = conversation();
    detail_snap.community_discovery = CommunityDiscoveryState {
        open: true,
        active_tab: CommunityDiscoveryTab::Communities,
        joined_communities: vec![summary.clone()],
        active_community: Some(CommunityDetailView {
            community: summary,
            about: "Official CranOS ecosystem channels".into(),
            admins_count: Some(4),
            kicked_count: Some(1),
            pending_link_requests: 2,
            linked_peers: vec![CommunityLinkedPeer {
                chat_id: ChatId::Channel(7201),
                title: "CranOS Releases".into(),
                username: Some("cranos_releases".into()),
                subscribers_count: Some(1_200),
                is_broadcast: true,
                can_view_history: true,
                visible: true,
                joined: false,
            }],
            loading: false,
            error: None,
        }),
        ..CommunityDiscoveryState::default()
    };

    let detail_cmds = Rc::new(RefCell::new(Vec::new()));
    let detail_sink = Rc::clone(&detail_cmds);
    let mut robot = render(detail_snap, move |cmd| detail_sink.borrow_mut().push(cmd));

    robot.find_by_tag("community-detail-panel").assert_exists();
    robot.find_by_tag("community-detail-about").assert_exists();
    assert!(robot.find_by_tag("community-peer-join-0").click());
    robot.wait_for_motion();
    assert!(detail_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ToggleCommunityMembership {
            channel_id: 7201,
            action: ChannelMembershipAction::Join
        }
    )));

    assert!(robot.find_by_tag("community-peer-open-0").click());
    robot.wait_for_motion();
    assert!(detail_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenTelegramLink(url) if url == "https://t.me/cranos_releases"
    )));

    assert!(robot.find_by_tag("community-membership-btn").click());
    robot.wait_for_motion();
    assert!(detail_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ToggleCommunityMembership {
            channel_id: 7900,
            action: ChannelMembershipAction::Leave
        }
    )));

    assert!(robot.find_by_tag("community-detail-back").click());
    robot.wait_for_motion();
    assert!(
        detail_cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CloseCommunityDetail))
    );
}
