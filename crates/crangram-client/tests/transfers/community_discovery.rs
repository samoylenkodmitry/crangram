//! Similar channel recommendations, joined communities, community membership/collapse,
//! and linked community navigation (`G11`) exercised through public client commands.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ChannelMembershipAction, ChatId, ClientCommand, CommunityCollapseState, CommunityDiscoveryTab,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            channels::{GetChannelRecommendations, GetFullChannel, JoinChannel, LeaveChannel},
            communities::{GetJoinedCommunities, ToggleCommunityCollapsedInDialogs},
            messages::GetDialogs,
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
    left: bool,
    linked_community_id: Option<i64>,
) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: !left,
        left,
        broadcast,
        verified: true,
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
        participants_count: Some(5_200),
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
        linked_community_id,
        pinned_msg_id: None,
    }))
}

fn sample_community(id: i64, access_hash: i64, title: &str, collapsed: bool) -> enums::Chat {
    enums::Chat::Community(Box::new(types::Community {
        creator: true,
        left: false,
        min: false,
        collapsed_in_dialogs: collapsed,
        id,
        access_hash: Some(access_hash),
        title: title.into(),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        admin_rights: None,
        default_banned_rights: None,
    }))
}

fn channel_dialog(channel_id: i64) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: enums::Peer::Channel(types::PeerChannel { channel_id }),
        top_message: 10,
        read_inbox_max_id: 10,
        read_outbox_max_id: 10,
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

fn empty_updates_bytes() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date: 1_700_000_100,
        seq: 1,
    }))
    .to_bytes()
}

#[test]
fn similar_channels_join_leave_and_reject_non_broadcast() {
    let source_id = 6101;
    let group_id = 6102;
    let rec_id = 6201;
    let comm_id = 6900;
    let rec_rpc_count = Arc::new(AtomicUsize::new(0));
    let rpc_counter = Arc::clone(&rec_rpc_count);

    let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
        dialogs: vec![channel_dialog(source_id), channel_dialog(group_id)],
        messages: vec![],
        topics: None,
        chats: vec![
            sample_channel(
                source_id,
                11_001,
                "Rust News",
                Some("rust_news"),
                true,
                false,
                Some(comm_id),
            ),
            sample_channel(group_id, 11_002, "Rust Chat", None, false, false, None),
        ],
        users: vec![],
    }));

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(dialogs.to_bytes());
        }
        if let Ok(req) = GetChannelRecommendations::from_bytes(data) {
            rpc_counter.fetch_add(1, Ordering::SeqCst);
            assert!(matches!(
                req.channel,
                Some(enums::InputChannel::InputChannel(c))
                    if c.channel_id == source_id && c.access_hash == 11_001
            ));
            let resp = enums::messages::Chats::Slice(types::messages::ChatsSlice {
                count: 3,
                chats: vec![sample_channel(
                    rec_id,
                    22_001,
                    "Systems Weekly",
                    Some("systems_weekly"),
                    true,
                    true,
                    Some(comm_id),
                )],
            });
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = JoinChannel::from_bytes(data) {
            assert!(matches!(
                req.channel,
                enums::InputChannel::InputChannel(c)
                    if c.channel_id == rec_id && c.access_hash == 22_001
            ));
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = LeaveChannel::from_bytes(data) {
            assert!(matches!(
                req.channel,
                enums::InputChannel::InputChannel(c) if c.channel_id == rec_id
            ));
            return Reply::Result(empty_updates_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() == 2));

    // 1. Opening Chat Info on a channel with linked_community_id populates linked_community.
    app.client
        .dispatch(ClientCommand::OpenChatInfo(ChatId::Channel(source_id)));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .community_discovery
            .linked_community
            .as_ref()
            .map(|l| (l.for_chat, l.community_id)),
        Some((ChatId::Channel(source_id), comm_id))
    );

    // 2. Non-broadcast supergroup is rejected honestly without sending an RPC.
    app.client.dispatch(ClientCommand::OpenSimilarChannels {
        channel: Some(ChatId::Channel(group_id)),
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .community_discovery
            .recommendations_error
            .is_some()
    );
    assert_eq!(rec_rpc_count.load(Ordering::SeqCst), 0);

    // 3. Broadcast channel loads recommendations and caches access_hash for Join/Leave.
    app.client.dispatch(ClientCommand::OpenSimilarChannels {
        channel: Some(ChatId::Channel(source_id)),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().community_discovery;
        !s.recommendations_loading && s.recommendations.len() == 1
    }));
    {
        let disc = &app.client.snapshot_ref().community_discovery;
        assert_eq!(disc.active_tab, CommunityDiscoveryTab::SimilarChannels);
        assert_eq!(disc.recommendations_total, Some(3));
        assert_eq!(disc.recommendations[0].title, "Systems Weekly");
        assert!(!disc.recommendations[0].joined);
        assert_eq!(disc.recommendations[0].linked_community_id, Some(comm_id));
    }

    // 4. Join then Leave updates joined flag live.
    app.client
        .dispatch(ClientCommand::ToggleCommunityMembership {
            channel_id: rec_id,
            action: ChannelMembershipAction::Join,
        });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().community_discovery;
        s.busy_target_id.is_none() && s.recommendations[0].joined
    }));

    app.client
        .dispatch(ClientCommand::ToggleCommunityMembership {
            channel_id: rec_id,
            action: ChannelMembershipAction::Leave,
        });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().community_discovery;
        s.busy_target_id.is_none() && !s.recommendations[0].joined
    }));
}

#[test]
fn joined_communities_linked_peers_navigation_and_collapse_toggle() {
    let source_id = 7101;
    let comm_id = 7900;
    let peer_chan_id = 7201;

    let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
        dialogs: vec![channel_dialog(source_id)],
        messages: vec![],
        topics: None,
        chats: vec![sample_channel(
            source_id,
            31_001,
            "CranOS Announcements",
            Some("cranos_news"),
            true,
            false,
            Some(comm_id),
        )],
        users: vec![],
    }));

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(dialogs.to_bytes());
        }
        if GetJoinedCommunities::from_bytes(data).is_ok() {
            let resp = enums::messages::Chats::Chats(types::messages::Chats {
                chats: vec![sample_community(comm_id, 99_777, "CranOS Hub", false)],
            });
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = GetFullChannel::from_bytes(data) {
            assert!(matches!(
                req.channel,
                enums::InputChannel::InputChannel(c)
                    if c.channel_id == comm_id && c.access_hash == 99_777
            ));
            let resp = types::messages::ChatFull {
                full_chat: enums::ChatFull::CommunityFull(Box::new(types::CommunityFull {
                    id: comm_id,
                    about: "Official CranOS ecosystem channels".to_owned(),
                    chat_photo: enums::Photo::Empty(types::PhotoEmpty { id: 0 }),
                    linked_peers: vec![types::CommunityPeer {
                        can_view_history: true,
                        visible: Some(true),
                        peer: enums::Peer::Channel(types::PeerChannel {
                            channel_id: peer_chan_id,
                        }),
                    }],
                    notify_settings: None,
                    admins_count: Some(4),
                    kicked_count: Some(1),
                    peer_link_requests_pending: Some(2),
                })),
                chats: vec![
                    sample_community(comm_id, 99_777, "CranOS Hub", false),
                    sample_channel(
                        peer_chan_id,
                        44_201,
                        "CranOS Releases",
                        Some("cranos_releases"),
                        true,
                        true,
                        Some(comm_id),
                    ),
                ],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = ToggleCommunityCollapsedInDialogs::from_bytes(data) {
            assert!(req.collapsed);
            assert!(matches!(
                req.community,
                enums::InputChannel::InputChannel(c)
                    if c.channel_id == comm_id && c.access_hash == 99_777
            ));
            return Reply::Result(empty_updates_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));

    // 1. Opening a linked community without cached access_hash fetches joined communities first,
    //    then automatically fetches CommunityFull and its linked peers.
    app.client.dispatch(ClientCommand::OpenCommunity {
        community_id: comm_id,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .community_discovery
            .active_community
            .as_ref()
            .is_some_and(|d| !d.loading && d.linked_peers.len() == 1)
    }));

    {
        let disc = &app.client.snapshot_ref().community_discovery;
        assert_eq!(disc.joined_communities.len(), 1);
        assert_eq!(disc.joined_communities[0].title, "CranOS Hub");
        let detail = disc.active_community.as_ref().expect("community detail");
        assert_eq!(detail.about, "Official CranOS ecosystem channels");
        assert_eq!(detail.admins_count, Some(4));
        assert_eq!(detail.pending_link_requests, 2);
        assert_eq!(detail.linked_peers[0].title, "CranOS Releases");
        assert_eq!(
            detail.linked_peers[0].username.as_deref(),
            Some("cranos_releases")
        );
        assert!(detail.linked_peers[0].can_view_history);
    }

    // 2. Toggle collapse in dialogs updates both joined_communities and active_community.
    app.client.dispatch(ClientCommand::SetCommunityCollapsed {
        community_id: comm_id,
        state: CommunityCollapseState::Collapsed,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().community_discovery;
        s.busy_target_id.is_none()
            && s.joined_communities[0].collapsed_in_dialogs
            && s.active_community
                .as_ref()
                .is_some_and(|d| d.community.collapsed_in_dialogs)
    }));

    // 3. Closing detail keeps modal open; closing modal resets open state.
    app.client.dispatch(ClientCommand::CloseCommunityDetail);
    app.client.tick();
    assert!(app.client.snapshot_ref().community_discovery.open);
    assert!(
        app.client
            .snapshot_ref()
            .community_discovery
            .active_community
            .is_none()
    );

    app.client.dispatch(ClientCommand::CloseCommunityDiscovery);
    app.client.tick();
    assert!(!app.client.snapshot_ref().community_discovery.open);
}
