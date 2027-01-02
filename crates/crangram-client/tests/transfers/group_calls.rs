//! Group calls, invitation links, scheduled rooms, participants, raise hand, host moderation (`C01`),
//! and live broadcasts with viewer mode, screen sharing, recording indicators, and replay (`C02`).

mod conference;
mod connection;

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, GroupCallInviteScope, GroupCallJoinMode, GroupCallKind,
    GroupCallParticipantAction, GroupCallRecordAction, GroupCallRef, GroupCallScreenShareAction,
    GroupCallSettingsAction, JoinMutedPolicy, ScheduledReminderAction, VideoOrientation,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::GetDialogs,
            phone::{
                CreateConferenceCall, CreateGroupCall, DiscardGroupCall, EditGroupCallParticipant,
                ExportGroupCallInvite, GetGroupCall, GetGroupCallStreamChannels,
                GetGroupParticipants, JoinGroupCall, JoinGroupCallPresentation, LeaveGroupCall,
                LeaveGroupCallPresentation, StartScheduledGroupCall, ToggleGroupCallRecord,
                ToggleGroupCallSettings, ToggleGroupCallStartSubscription,
            },
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

const GROUP_ID: i64 = 9_100;
const CHANNEL_ID: i64 = 9_200;
const CALL_ID: i64 = 808_001;
const CALL_HASH: i64 = 909_002;

fn sample_group_dialog() -> enums::messages::Dialogs {
    let channel = enums::Chat::Channel(Box::new(types::Channel {
        creator: true,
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
        call_active: true,
        call_not_empty: true,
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
        id: CHANNEL_ID,
        access_hash: Some(44_556),
        title: "Rust Live Broadcast".into(),
        username: Some("rust_live".into()),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(500),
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
    }));
    let group = enums::Chat::Chat(Box::new(types::Chat {
        creator: true,
        left: false,
        deactivated: false,
        call_active: false,
        call_not_empty: false,
        noforwards: false,
        id: GROUP_ID,
        title: "Core Team".into(),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        participants_count: 12,
        date: 1_700_000_000,
        version: 1,
        migrated_to: None,
        admin_rights: None,
        default_banned_rights: None,
    }));
    let make_dialog = |peer| {
        enums::Dialog::Dialog(Box::new(types::Dialog {
            pinned: false,
            unread_mark: false,
            view_forum_as_messages: false,
            spam: false,
            peer,
            top_message: 1,
            read_inbox_max_id: 1,
            read_outbox_max_id: 1,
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
            pts: None,
            draft: None,
            folder_id: None,
            ttl_period: None,
        }))
    };
    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
        dialogs: vec![
            make_dialog(enums::Peer::Chat(types::PeerChat { chat_id: GROUP_ID })),
            make_dialog(enums::Peer::Channel(types::PeerChannel {
                channel_id: CHANNEL_ID,
            })),
        ],
        messages: vec![],
        topics: None,
        chats: vec![group, channel],
        users: vec![sample_user(55, "Nadia"), sample_user(56, "Sam")],
    }))
}

fn sample_user(id: i64, first: &str) -> enums::User {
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
        access_hash: Some(id * 99),
        first_name: Some(first.into()),
        last_name: None,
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

fn sample_group_call(
    schedule_date: Option<i32>,
    rtmp: bool,
    record_start_date: Option<i32>,
) -> enums::GroupCall {
    enums::GroupCall::GroupCall(Box::new(types::GroupCall {
        join_muted: true,
        can_change_join_muted: true,
        join_date_asc: false,
        schedule_start_subscribed: false,
        can_start_video: true,
        record_video_active: record_start_date.is_some(),
        rtmp_stream: rtmp,
        listeners_hidden: rtmp,
        conference: false,
        creator: true,
        messages_enabled: true,
        can_change_messages_enabled: true,
        min: false,
        id: CALL_ID,
        access_hash: CALL_HASH,
        participants_count: 14,
        title: Some("Weekly Sync".into()),
        stream_dc_id: Some(2),
        record_start_date,
        schedule_date,
        unmuted_video_count: Some(1),
        unmuted_video_limit: 30,
        version: 3,
        invite_link: None,
        send_paid_messages_stars: None,
        default_send_as: None,
    }))
}

fn sample_participant(user_id: i64, muted: bool, hand: Option<i64>) -> types::GroupCallParticipant {
    types::GroupCallParticipant {
        muted,
        left: false,
        can_self_unmute: !muted,
        just_joined: false,
        versioned: true,
        min: false,
        muted_by_you: false,
        volume_by_admin: false,
        self_: user_id == 5,
        video_joined: false,
        peer: enums::Peer::User(types::PeerUser { user_id }),
        date: 1_700_000_010,
        active_date: None,
        source: user_id as i32 * 10,
        volume: Some(10_000),
        about: None,
        raise_hand_rating: hand,
        video: None,
        presentation: None,
        paid_stars_total: None,
    }
}

fn empty_updates() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date: 1_700_000_500,
        seq: 1,
    }))
    .to_bytes()
}

#[test]
fn group_call_scheduled_room_participants_raise_hand_moderation_and_invites() {
    let created = Arc::new(Mutex::new(Vec::<(Option<String>, Option<i32>, bool)>::new()));
    let moderated = Arc::new(Mutex::new(Vec::<(Option<bool>, Option<bool>)>::new()));
    let started = Arc::new(Mutex::new(false));
    let reminded = Arc::new(Mutex::new(Vec::<bool>::new()));
    let joined_flags = Arc::new(Mutex::new(Vec::<bool>::new()));
    let settings_muted = Arc::new(Mutex::new(Vec::<Option<bool>>::new()));
    let discarded = Arc::new(Mutex::new(false));

    let created_dc = Arc::clone(&created);
    let mod_dc = Arc::clone(&moderated);
    let start_dc = Arc::clone(&started);
    let rem_dc = Arc::clone(&reminded);
    let join_dc = Arc::clone(&joined_flags);
    let set_dc = Arc::clone(&settings_muted);
    let disc_dc = Arc::clone(&discarded);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        topics: None,
                        chats: vec![],
                        users: vec![],
                    }))
                    .to_bytes(),
                );
            }
            return Reply::Result(sample_group_dialog().to_bytes());
        }
        if let Ok(req) = CreateGroupCall::from_bytes(data) {
            lock(&created_dc).push((req.title.clone(), req.schedule_date, req.rtmp_stream));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::GroupCall(types::UpdateGroupCall {
                        live_story: false,
                        peer: Some(enums::Peer::Chat(types::PeerChat { chat_id: GROUP_ID })),
                        call: sample_group_call(req.schedule_date, req.rtmp_stream, None),
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_050,
                    seq: 2,
                }))
                .to_bytes(),
            );
        }
        if ToggleGroupCallStartSubscription::from_bytes(data).is_ok() {
            let req = ToggleGroupCallStartSubscription::from_bytes(data).expect("sub");
            lock(&rem_dc).push(req.subscribed);
            return Reply::Result(empty_updates());
        }
        if StartScheduledGroupCall::from_bytes(data).is_ok() {
            *lock(&start_dc) = true;
            return Reply::Result(empty_updates());
        }
        if GetGroupCall::from_bytes(data).is_ok() {
            return Reply::Result(
                types::phone::GroupCall {
                    call: sample_group_call(None, false, None),
                    participants: vec![sample_participant(55, true, Some(999))],
                    participants_next_offset: "next-p".into(),
                    chats: vec![],
                    users: vec![sample_user(55, "Nadia")],
                }
                .to_bytes(),
            );
        }
        if GetGroupParticipants::from_bytes(data).is_ok() {
            return Reply::Result(
                types::phone::GroupParticipants {
                    count: 15,
                    participants: vec![sample_participant(56, false, None)],
                    next_offset: String::new(),
                    chats: vec![],
                    users: vec![sample_user(56, "Sam")],
                    version: 4,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = JoinGroupCall::from_bytes(data) {
            lock(&join_dc).push(req.muted);
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = EditGroupCallParticipant::from_bytes(data) {
            lock(&mod_dc).push((req.muted, req.raise_hand));
            return Reply::Result(empty_updates());
        }
        if ExportGroupCallInvite::from_bytes(data).is_ok() {
            return Reply::Result(
                types::phone::ExportedGroupCallInvite {
                    link: "https://t.me/coreteam?voicechat=abc123".into(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = ToggleGroupCallSettings::from_bytes(data) {
            lock(&set_dc).push(req.join_muted);
            return Reply::Result(empty_updates());
        }
        if LeaveGroupCall::from_bytes(data).is_ok() {
            return Reply::Result(empty_updates());
        }
        if DiscardGroupCall::from_bytes(data).is_ok() {
            *lock(&disc_dc) = true;
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));

    // 1. Schedule a room in Core Team, subscribe to reminder, then start immediately.
    let group = ChatId::Group(GROUP_ID);
    app.client.dispatch(ClientCommand::CreateGroupCall {
        chat: group,
        title: "Weekly Sync".into(),
        schedule_date: Some(1_700_003_600),
        kind: GroupCallKind::VoiceChat,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.schedule_date == Some(1_700_003_600))
    }));
    assert_eq!(
        *lock(&created),
        vec![(Some("Weekly Sync".to_owned()), Some(1_700_003_600), false)]
    );

    app.client
        .dispatch(ClientCommand::ToggleScheduledGroupCallReminder(
            ScheduledReminderAction::Subscribe,
        ));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.schedule_subscribed)
    }));

    app.client.dispatch(ClientCommand::StartScheduledGroupCall);
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.schedule_date.is_none())
    }));
    assert!(*lock(&started));

    // 2. Load room + paginate participants.
    app.client.dispatch(ClientCommand::LoadGroupCall {
        chat: Some(group),
        call_ref: GroupCallRef {
            id: CALL_ID,
            access_hash: CALL_HASH,
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.participants.len() == 1)
    }));

    app.client
        .dispatch(ClientCommand::LoadMoreGroupCallParticipants);
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.participants.len() == 2)
    }));

    // 3. Join, raise hand, host allows Nadia to speak, export invite, update settings, leave & discard.
    app.client.dispatch(ClientCommand::JoinGroupCall {
        mode: GroupCallJoinMode::Speaker,
        invite_hash: None,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.joined)
    }));

    app.client
        .dispatch(ClientCommand::EditGroupCallParticipant {
            peer: ChatId::User(5),
            action: GroupCallParticipantAction::RaiseHand,
        });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.self_hand_raised)
    }));

    app.client
        .dispatch(ClientCommand::EditGroupCallParticipant {
            peer: ChatId::User(55),
            action: GroupCallParticipantAction::AllowSelfUnmute,
        });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().group_call.busy));
    assert_eq!(
        *lock(&moderated),
        vec![(None, Some(true)), (Some(false), None)]
    );

    app.client.dispatch(ClientCommand::ExportGroupCallInvite(
        GroupCallInviteScope::Speakers,
    ));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .and_then(|r| r.invite_link.as_deref())
            == Some("https://t.me/coreteam?voicechat=abc123")
    }));

    app.client.dispatch(ClientCommand::UpdateGroupCallSettings(
        GroupCallSettingsAction::SetJoinMuted(JoinMutedPolicy::SpeakFreely),
    ));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| !r.join_muted)
    }));
    assert_eq!(*lock(&settings_muted), vec![Some(false)]);

    app.client.dispatch(ClientCommand::LeaveGroupCall);
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| !r.joined)
    }));

    app.client.dispatch(ClientCommand::DiscardGroupCall);
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_none()));
    assert!(*lock(&discarded));
}

fn open_broadcast() -> ClientCommand {
    ClientCommand::LoadGroupCall {
        chat: Some(ChatId::Channel(CHANNEL_ID)),
        call_ref: GroupCallRef {
            id: CALL_ID,
            access_hash: CALL_HASH,
        },
    }
}

fn broadcast_at(dc: Option<i32>) -> Reply {
    let mut call = sample_group_call(None, true, None);
    if let enums::GroupCall::GroupCall(gc) = &mut call {
        gc.stream_dc_id = dc;
    }
    Reply::Result(
        types::phone::GroupCall {
            call,
            participants: Vec::new(),
            participants_next_offset: String::new(),
            chats: Vec::new(),
            users: Vec::new(),
        }
        .to_bytes(),
    )
}

#[test]
fn a_story_listener_joins_only_the_displayed_stream_and_stops_when_it_ends() {
    let now = cranpose_services::unix_time_secs() as i32;
    let peer = ChatId::Channel(CHANNEL_ID);
    let joins = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&joins);
    let opened = Arc::new(Mutex::new(Vec::new()));
    let requests = Arc::clone(&opened);
    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetGroupCall::from_bytes(body)
            && let enums::InputGroupCall::InputGroupCall(call) = req.call
        {
            let mut seen = lock(&requests);
            seen.push(call.id);
            if call.id != CALL_ID {
                return Reply::Silence;
            }
            return broadcast_at((seen.len() > 1).then_some(2));
        }
        if let Ok(req) = JoinGroupCall::from_bytes(body) {
            assert!(req.muted && req.video_stopped && req.invite_hash.is_none());
            assert!(matches!(req.join_as, enums::InputPeer::Self_(_)));
            if let enums::InputGroupCall::InputGroupCall(call) = req.call {
                lock(&recorded).push(call.id);
            }
            return connection::rtmp();
        }
        if GetGroupCallStreamChannels::from_bytes(body).is_ok() {
            return Reply::Result(
                types::phone::GroupCallStreamChannels { channels: vec![] }.to_bytes(),
            );
        }
        Reply::Silence
    });
    let owner = || {
        enums::Peer::Channel(types::PeerChannel {
            channel_id: CHANNEL_ID,
        })
    };
    let media = types::MessageMediaVideoStream {
        rtmp_stream: true,
        call: enums::InputGroupCall::InputGroupCall(types::InputGroupCall {
            id: CALL_ID,
            access_hash: CALL_HASH,
        }),
    }
    .into();
    let mut story = super::stories::broadcast_story(24, now, media);
    if let enums::StoryItem::StoryItem(row) = &mut story {
        row.out = false;
    }
    let update = |story| {
        types::UpdateShort {
            update: types::UpdateStory {
                peer: owner(),
                story,
            }
            .into(),
            date: now,
        }
        .to_bytes()
    };
    app.deliver(update(story));
    app.client.dispatch(ClientCommand::OpenStoryViewer {
        peer,
        story_id: Some(24),
    });
    app.client.tick();
    let stream = app
        .client
        .snapshot_ref()
        .stories
        .peers
        .iter()
        .find(|p| p.peer == peer)
        .and_then(|tray| tray.stories.first())
        .and_then(|story| story.broadcast())
        .expect("live story");
    let mut old = stream;
    old.target.id -= 1;
    app.client.dispatch(ClientCommand::OpenStoryBroadcast(old));
    app.client.tick();
    assert!(!app.client.snapshot_ref().group_call.open);
    app.client
        .dispatch(ClientCommand::OpenStoryBroadcast(stream));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|room| {
                room.kind == GroupCallKind::LiveStory && !room.joined && !room.can_manage
            })
    }));
    let mut other = sample_group_call(None, false, None);
    if let enums::GroupCall::GroupCall(row) = &mut other {
        row.id = CALL_ID + 1;
    }
    app.deliver(
        types::UpdateShort {
            update: types::UpdateGroupCall {
                live_story: false,
                peer: Some(owner()),
                call: other,
            }
            .into(),
            date: now,
        }
        .to_bytes(),
    );
    app.client
        .dispatch(ClientCommand::LoadGroupCallStreamChannels);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|room| {
                room.kind == GroupCallKind::LiveStory && room.stream_dc_id == Some(2)
            })
    }));
    app.client.dispatch(ClientCommand::JoinStoryBroadcast(old));
    app.client.dispatch(ClientCommand::JoinGroupCall {
        mode: GroupCallJoinMode::Speaker,
        invite_hash: None,
    });
    app.client.tick();
    assert!(lock(&joins).is_empty());
    app.client
        .dispatch(ClientCommand::JoinStoryBroadcast(stream));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.joined && r.join_mode == GroupCallJoinMode::ListenerViewer)
    }));
    assert_eq!(lock(&joins).as_slice(), &[CALL_ID]);
    app.deliver(update(enums::StoryItem::Deleted(types::StoryItemDeleted {
        id: 24,
    })));
    assert!(app.client.snapshot_ref().group_call.room.is_none());
    assert!(
        app.client
            .snapshot_ref()
            .group_call
            .watching_story
            .is_none()
    );
    app.client.dispatch(ClientCommand::CloseGroupCallSheet);
    app.client.dispatch(ClientCommand::OpenGroupCallSheet(peer));
    assert!(app.tick_until(|_| lock(&opened).last() == Some(&(CALL_ID + 1))));
    assert_eq!(app.client.snapshot_ref().group_call.target_chat, Some(peer));
}

#[test]
fn a_stream_on_another_dc_never_sends_discovery_to_the_home_connection() {
    use crangram_mtproto::{DcId, Environment, dc_endpoint};
    let mut app = SignedIn::new(|data| {
        assert!(
            GetGroupCallStreamChannels::from_bytes(data).is_err(),
            "wrong data center"
        );
        if GetGroupCall::from_bytes(data).is_ok() {
            return broadcast_at(Some(4));
        }
        Reply::Silence
    });
    let dc = dc_endpoint(Environment::Production, DcId(4)).expect("media DC");
    let address = std::net::SocketAddr::from((dc.ipv4, dc.port));
    assert!(!lock(&app.destinations).contains(&address));
    app.client.dispatch(open_broadcast());
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_some()));
    assert!(lock(&app.destinations).contains(&address));
    let state = &app.client.snapshot_ref().group_call;
    assert!(state.stream_channels_loading);
    let room = state.room.as_ref().expect("room");
    assert_eq!(room.stream_dc_id, Some(4));
    assert!(room.stream_channels.is_empty());
}

#[test]
fn no_route_or_invalid_stream_dc_never_falls_back_to_home() {
    for route in [None, Some(-1), Some(0), Some(i32::MAX)] {
        let mut app = SignedIn::new(move |data| {
            assert!(GetGroupCallStreamChannels::from_bytes(data).is_err());
            if GetGroupCall::from_bytes(data).is_ok() {
                return broadcast_at(route);
            }
            Reply::Silence
        });
        app.client.dispatch(open_broadcast());
        assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_some()));
        app.client
            .dispatch(ClientCommand::SeekGroupCallReplay(Some(1000)));
        app.client.tick();
        let state = &app.client.snapshot_ref().group_call;
        assert!(!state.stream_channels_loading && state.error.is_some());
        assert!(
            state
                .room
                .as_ref()
                .expect("room")
                .replay_timestamp_ms
                .is_none()
        );
    }
}

#[test]
fn refresh_fetches_the_room_again_when_the_stream_becomes_available() {
    let mut route = None;
    let mut app = SignedIn::new(move |data| {
        if GetGroupCall::from_bytes(data).is_ok() {
            return broadcast_at(route.replace(2));
        }
        if GetGroupCallStreamChannels::from_bytes(data).is_ok() {
            return Reply::Result(
                types::phone::GroupCallStreamChannels {
                    channels: vec![types::GroupCallStreamChannel {
                        channel: 1,
                        scale: 0,
                        last_timestamp_ms: 240_000,
                    }],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    app.client.dispatch(open_broadcast());
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.error.is_some()));
    app.client
        .dispatch(ClientCommand::LoadGroupCallStreamChannels);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .and_then(crangram_client::ActiveGroupCall::live_edge_ms)
            == Some(240_000)
    }));
    for (seek, expected) in [
        (Some(120_000), Some(120_000)),
        (Some(-1), Some(120_000)),
        (Some(240_000), None),
        (Some(250_000), None),
        (Some(0), Some(0)),
        (None, None),
    ] {
        app.client
            .dispatch(ClientCommand::SeekGroupCallReplay(seek));
        app.client.tick();
        let state = &app.client.snapshot_ref().group_call;
        assert!(state.error.is_none());
        assert_eq!(
            state.room.as_ref().expect("broadcast").replay_timestamp_ms,
            expected
        );
    }
}

#[test]
fn a_late_discovery_error_cannot_finish_another_visit_to_the_same_room() {
    let attempts = Arc::new(Mutex::new(0));
    let seen = Arc::clone(&attempts);
    let mut app = SignedIn::new(move |data| {
        if GetGroupCall::from_bytes(data).is_ok() {
            return broadcast_at(Some(2));
        }
        if GetGroupCallStreamChannels::from_bytes(data).is_ok() {
            let mut count = lock(&seen);
            *count += 1;
            return if *count == 1 {
                Reply::Hold
            } else {
                Reply::FlushOldestHeldError(400, "GROUPCALL_FORBIDDEN".into())
            };
        }
        Reply::Silence
    });
    app.client.dispatch(open_broadcast());
    assert!(app.tick_until(|_| *lock(&attempts) == 1));
    app.client.dispatch(ClientCommand::CloseGroupCallSheet);
    app.client.tick();
    app.client.dispatch(open_broadcast());
    assert!(app.tick_until(|_| *lock(&attempts) == 2));
    app.client.tick();
    let state = &app.client.snapshot_ref().group_call;
    assert!(state.open && state.stream_channels_loading && state.error.is_none());
}

fn live_bytes(offset: i32) -> Reply {
    let mut part = crangram_tl::TlWriter::new();
    part.write_u32(0xa12e810d);
    part.write_str("mp4");
    part.write_i32(1);
    part.write_i32(1);
    part.write_i32(offset);
    part.write_str("unified");
    part.write_i32(90);
    part.write_i32(0);
    part.write_raw(include_bytes!("../support/tone.mp4"));
    Reply::Result(
        types::upload::File {
            r#type: enums::storage::FileType::FileUnknown(types::storage::FileUnknown),
            mtime: 0,
            bytes: part.into_bytes(),
        }
        .to_bytes(),
    )
}

fn viewer(segment: impl FnMut(i64) -> Reply + Send + 'static) -> SignedIn {
    viewer_with_clock(|| 120_721, segment)
}

fn viewer_with_clock(
    edge: impl Fn() -> i64 + Send + 'static,
    mut segment: impl FnMut(i64) -> Reply + Send + 'static,
) -> SignedIn {
    let mut app = SignedIn::new(move |data| {
        if GetGroupCall::from_bytes(data).is_ok() {
            return broadcast_at(Some(2));
        }
        if GetGroupCallStreamChannels::from_bytes(data).is_ok() {
            return Reply::Result(
                types::phone::GroupCallStreamChannels {
                    channels: vec![types::GroupCallStreamChannel {
                        channel: 1,
                        scale: 4,
                        last_timestamp_ms: edge(),
                    }],
                }
                .to_bytes(),
            );
        }
        if JoinGroupCall::from_bytes(data).is_ok() {
            return connection::rtmp();
        }
        if let Ok(req) = crangram_tl::api::functions::upload::GetFile::from_bytes(data)
            && let enums::InputFileLocation::InputGroupCallStream(part) = req.location
        {
            assert_eq!((req.offset, req.limit), (0, 1024 * 1024));
            assert_eq!(part.video_channel, Some(1));
            assert_eq!(part.video_quality, Some(2));
            assert_eq!(part.scale, 0);
            return segment(part.time_ms);
        }
        Reply::Silence
    });
    app.client.dispatch(open_broadcast());
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|room| room.live_edge_ms().is_some())
    }));
    let call = app
        .client
        .snapshot_ref()
        .group_call
        .room
        .as_ref()
        .expect("room")
        .call_ref;
    app.client.dispatch(ClientCommand::WatchBroadcast(call));
    app.client.tick();
    assert!(app.client.snapshot_ref().group_call.broadcast.is_none());
    app.client.dispatch(ClientCommand::JoinGroupCall {
        mode: GroupCallJoinMode::ListenerViewer,
        invite_hash: None,
    });
    assert!(app.tick_until(|c| {
        let state = &c.snapshot_ref().group_call;
        !state.stream_channels_loading && state.room.as_ref().is_some_and(|room| room.joined)
    }));
    app.client.dispatch(ClientCommand::WatchBroadcast(call));
    app
}

#[test]
fn combined_stream_buffers_only_one_part_ahead_and_restarts_on_seek() {
    let times = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&times);
    let mut app = viewer(move |at| {
        lock(&sent).push(at);
        live_bytes(0)
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .broadcast
            .as_ref()
            .is_some_and(|p| p.next.is_some())
    }));
    let playback = app
        .client
        .snapshot_ref()
        .group_call
        .broadcast
        .as_ref()
        .expect("player");
    let part = playback.current.as_ref().expect("playing");
    assert_eq!(part.media.as_slice(), include_bytes!("../support/tone.mp4"));
    assert_eq!(part.rotation, 90);
    assert_eq!(part.mime, "video/mp4");
    let first = part.id;
    let old = playback.generation;
    assert_eq!(&*lock(&times), &[118_000, 119_000]);
    app.client
        .dispatch(ClientCommand::BroadcastPartEnded(first));
    app.client
        .dispatch(ClientCommand::BroadcastPartEnded(first));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .broadcast
            .as_ref()
            .and_then(|p| p.next.as_ref())
            .is_some_and(|part| part.at_ms == 120_000)
    }));
    app.client
        .dispatch(ClientCommand::SeekGroupCallReplay(Some(63_400)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .broadcast
            .as_ref()
            .and_then(|p| p.next.as_ref())
            .is_some_and(|part| part.at_ms == 64_000)
    }));
    app.client.dispatch(ClientCommand::StopBroadcast(old));
    app.client.tick();
    assert!(app.client.snapshot_ref().group_call.broadcast.is_some());
    app.client.dispatch(ClientCommand::CloseGroupCallSheet);
    app.client.tick();
    assert!(app.client.snapshot_ref().group_call.broadcast.is_none());
    assert_eq!(&*lock(&times), &[118_000, 119_000, 120_000, 63_000, 64_000]);
}

#[test]
fn a_paused_replay_reloads_the_live_clock_and_rejects_the_old_players_resume() {
    use crangram_client::BroadcastIntent;
    let edge = Arc::new(Mutex::new(120_721));
    let server = Arc::clone(&edge);
    let mut app = viewer_with_clock(move || *lock(&server), |_| live_bytes(0));
    let buffered_at = |client: &crangram_client::TelegramClient, timestamp| {
        client
            .snapshot_ref()
            .group_call
            .broadcast
            .as_ref()
            .is_some_and(|p| {
                p.next.is_some()
                    && p.current
                        .as_ref()
                        .is_some_and(|part| part.at_ms == timestamp)
            })
    };
    assert!(app.tick_until(|c| buffered_at(c, 118_000)));
    let original = app
        .client
        .snapshot_ref()
        .group_call
        .broadcast
        .as_ref()
        .expect("live")
        .generation;
    app.client.dispatch(ClientCommand::SetBroadcastIntent {
        generation: original,
        intent: BroadcastIntent::Pause,
    });
    app.client
        .dispatch(ClientCommand::SeekGroupCallReplay(Some(62_500)));
    assert!(app.tick_until(|c| buffered_at(c, 62_000)));
    let replay = app
        .client
        .snapshot_ref()
        .group_call
        .broadcast
        .as_ref()
        .expect("replay");
    assert_eq!(replay.intent, BroadcastIntent::Pause);
    let previous = replay.generation;
    assert_ne!(previous, original);

    *lock(&edge) = 375_999;
    app.client
        .dispatch(ClientCommand::SeekGroupCallReplay(None));
    assert!(app.tick_until(|c| buffered_at(c, 373_000)));
    app.client.dispatch(ClientCommand::SetBroadcastIntent {
        generation: previous,
        intent: BroadcastIntent::Play,
    });
    app.client.tick();
    let state = &app.client.snapshot_ref().group_call;
    let current = state.broadcast.as_ref().expect("fresh live edge");
    assert_eq!(current.intent, BroadcastIntent::Pause);
    assert_eq!(
        state.room.as_ref().expect("room").live_edge_ms(),
        Some(375_999)
    );
    app.client.dispatch(ClientCommand::SetBroadcastIntent {
        generation: current.generation,
        intent: BroadcastIntent::Play,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .broadcast
            .as_ref()
            .is_some_and(|p| p.intent == BroadcastIntent::Play)
    }));
}

#[test]
fn a_broken_stream_envelope_stops_without_publishing_media() {
    let mut app = viewer(|_| live_bytes(i32::MAX));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .error
            .as_deref()
            .is_some_and(|error| error.contains("segment"))
    }));
    assert!(app.client.snapshot_ref().group_call.broadcast.is_none());
}

#[test]
fn an_empty_recording_reply_reads_once_and_never_invents_a_start_time() {
    let reads = Arc::new(Mutex::new(0));
    let checks = Arc::clone(&reads);
    let mut app = SignedIn::new(move |query| {
        if GetGroupCall::from_bytes(query).is_ok() {
            *lock(&checks) += 1;
            return broadcast_at(Some(2));
        }
        if let Ok(request) = ToggleGroupCallRecord::from_bytes(query) {
            assert!(request.start && !request.video);
            assert_eq!(request.title.as_deref(), Some("Roundtable"));
            assert!(request.video_portrait.is_none());
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });
    app.client.dispatch(open_broadcast());
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_some()));
    app.client.dispatch(ClientCommand::ToggleGroupCallRecord {
        call: GroupCallRef {
            id: CALL_ID,
            access_hash: CALL_HASH,
        },
        expected_start: None,
        action: GroupCallRecordAction::StartAudio {
            title: Some("Roundtable".into()),
        },
    });
    assert!(app.tick_until(|c| {
        let group = &c.snapshot_ref().group_call;
        !group.busy
            && group
                .error
                .as_deref()
                .is_some_and(|error| error.contains("did not confirm"))
    }));
    let group = &app.client.snapshot_ref().group_call;
    assert_eq!(*lock(&reads), 2);
    assert!(
        group
            .room
            .as_ref()
            .expect("room")
            .record_start_date
            .is_none()
    );
    assert!(group.status_message.is_none());
    assert!(group.recording_stopped.is_none());
}

#[test]
fn partial_room_updates_keep_host_rights_and_the_live_stream_route() {
    let mut app = SignedIn::new(|query| {
        if GetGroupCall::from_bytes(query).is_ok() {
            return broadcast_at(Some(2));
        }
        Reply::Silence
    });
    app.client.dispatch(open_broadcast());
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_some()));
    let mut call = sample_group_call(None, false, Some(1_700_000_501));
    if let enums::GroupCall::GroupCall(room) = &mut call {
        room.min = true;
        room.creator = false;
        room.can_change_join_muted = false;
        room.stream_dc_id = Some(4);
        room.join_muted = false;
    }
    app.deliver(
        types::UpdateShort {
            update: enums::Update::GroupCall(types::UpdateGroupCall {
                live_story: false,
                peer: None,
                call,
            }),
            date: 1_700_000_502,
        }
        .to_bytes(),
    );
    let room = app
        .client
        .snapshot_ref()
        .group_call
        .room
        .as_ref()
        .expect("broadcast");
    assert!(room.can_manage && room.join_muted && room.rtmp_stream);
    assert_eq!(room.stream_dc_id, Some(2));
    assert_eq!(room.record_start_date, Some(1_700_000_501));
}

#[test]
fn live_broadcast_rejects_screen_sharing_but_allows_recording_and_replay() {
    let screen_events = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let record_events = Arc::new(Mutex::new(Vec::<(bool, bool)>::new()));
    let scr_dc = Arc::clone(&screen_events);
    let rec_dc = Arc::clone(&record_events);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        topics: None,
                        chats: vec![],
                        users: vec![],
                    }))
                    .to_bytes(),
                );
            }
            return Reply::Result(sample_group_dialog().to_bytes());
        }
        if GetGroupCall::from_bytes(data).is_ok() {
            return Reply::Result(
                types::phone::GroupCall {
                    call: sample_group_call(None, true, None),
                    participants: vec![sample_participant(55, false, None)],
                    participants_next_offset: String::new(),
                    chats: vec![],
                    users: vec![sample_user(55, "Nadia")],
                }
                .to_bytes(),
            );
        }
        if GetGroupCallStreamChannels::from_bytes(data).is_ok() {
            return Reply::Result(
                types::phone::GroupCallStreamChannels {
                    channels: vec![types::GroupCallStreamChannel {
                        channel: 1,
                        scale: 1,
                        last_timestamp_ms: 120_000,
                    }],
                }
                .to_bytes(),
            );
        }
        if JoinGroupCall::from_bytes(data).is_ok() {
            return connection::rtmp();
        }
        if JoinGroupCallPresentation::from_bytes(data).is_ok() {
            lock(&scr_dc).push("start");
            return Reply::Result(empty_updates());
        }
        if LeaveGroupCallPresentation::from_bytes(data).is_ok() {
            lock(&scr_dc).push("stop");
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = ToggleGroupCallRecord::from_bytes(data) {
            lock(&rec_dc).push((req.start, req.video));
            let mut updates =
                types::Updates::from_bytes(&empty_updates()).expect("update envelope");
            updates
                .updates
                .push(enums::Update::GroupCall(types::UpdateGroupCall {
                    live_story: false,
                    peer: None,
                    call: sample_group_call(None, true, req.start.then_some(1_700_000_510)),
                }));
            return Reply::Result(updates.to_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));

    // 1. Load live broadcast channel -> auto-loads stream channels for viewer replay.
    let chan = ChatId::Channel(CHANNEL_ID);
    app.client.dispatch(ClientCommand::LoadGroupCall {
        chat: Some(chan),
        call_ref: GroupCallRef {
            id: CALL_ID,
            access_hash: CALL_HASH,
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.kind == GroupCallKind::LiveStream && !r.stream_channels.is_empty())
    }));

    // 2. Join as viewer (muted listener mode) and seek replay timestamp.
    app.client.dispatch(ClientCommand::JoinGroupCall {
        mode: GroupCallJoinMode::ListenerViewer,
        invite_hash: None,
    });
    app.client.tick();
    assert!(
        app.tick_until(|c| c
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.joined
                && r.join_mode == GroupCallJoinMode::ListenerViewer
                && r.self_muted))
    );

    app.client
        .dispatch(ClientCommand::SeekGroupCallReplay(Some(90_000)));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .and_then(|r| r.replay_timestamp_ms),
        Some(90_000)
    );

    // A stale WebRTC control cannot turn an RTMP viewer into a presenter.
    for action in [
        GroupCallScreenShareAction::Start,
        GroupCallScreenShareAction::Stop,
    ] {
        app.client
            .dispatch(ClientCommand::ToggleGroupCallScreenShare { visit: 77, action });
    }
    app.client.tick();
    assert!(app.client.snapshot_ref().group_call.audio.is_none());
    assert!(lock(&screen_events).is_empty());

    // 4. Start and stop video recording -> updates recording indicator.
    let call = GroupCallRef {
        id: CALL_ID,
        access_hash: CALL_HASH,
    };
    app.client.dispatch(ClientCommand::ToggleGroupCallRecord {
        call,
        expected_start: None,
        action: GroupCallRecordAction::StartVideo {
            title: Some("Release Keynote".into()),
            orientation: VideoOrientation::Landscape,
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.record_start_date == Some(1_700_000_510) && r.record_video_active)
    }));

    app.client.dispatch(ClientCommand::ToggleGroupCallRecord {
        call,
        expected_start: Some(1_700_000_509),
        action: GroupCallRecordAction::Stop,
    });
    assert!(!app.client.snapshot_ref().group_call.busy);
    app.client.dispatch(ClientCommand::ToggleGroupCallRecord {
        call,
        expected_start: Some(1_700_000_510),
        action: GroupCallRecordAction::Stop,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.record_start_date.is_none())
    }));
    assert_eq!(*lock(&record_events), vec![(true, true), (false, false)]);
    assert_eq!(
        app.client.snapshot_ref().group_call.recording_stopped,
        Some(call)
    );
}

#[test]
fn standalone_conference_call_creates_opens_by_slug_refuses_placeholder_join_and_guards_failures() {
    const CONF_ID: i64 = 990_011;
    const CONF_HASH: i64 = 770_022;
    const CONF_SLUG: &str = "confSlug42";
    const CONF_URL: &str = "https://t.me/call/confSlug42";
    const EXPIRED_SLUG: &str = "expiredSlug99";

    let created_count = Arc::new(Mutex::new(0usize));
    let opened_slugs = Arc::new(Mutex::new(Vec::<String>::new()));
    let joined_ids = Arc::new(Mutex::new(Vec::<i64>::new()));
    let discarded_ids = Arc::new(Mutex::new(Vec::<i64>::new()));

    let created_dc = Arc::clone(&created_count);
    let slugs_dc = Arc::clone(&opened_slugs);
    let joined_dc = Arc::clone(&joined_ids);
    let discarded_dc = Arc::clone(&discarded_ids);

    let make_conf_call = || {
        enums::GroupCall::GroupCall(Box::new(types::GroupCall {
            join_muted: false,
            can_change_join_muted: true,
            join_date_asc: false,
            schedule_start_subscribed: false,
            can_start_video: true,
            record_video_active: false,
            rtmp_stream: false,
            listeners_hidden: false,
            conference: true,
            creator: true,
            messages_enabled: true,
            can_change_messages_enabled: true,
            min: false,
            id: CONF_ID,
            access_hash: CONF_HASH,
            participants_count: 1,
            title: None,
            stream_dc_id: None,
            record_start_date: None,
            schedule_date: None,
            unmuted_video_count: None,
            unmuted_video_limit: 0,
            version: 1,
            invite_link: Some(CONF_URL.into()),
            default_send_as: None,
            send_paid_messages_stars: None,
        }))
    };

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        topics: None,
                        chats: vec![],
                        users: vec![],
                    }))
                    .to_bytes(),
                );
            }
            return Reply::Result(sample_group_dialog().to_bytes());
        }
        if CreateGroupCall::from_bytes(query).is_ok() {
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::GroupCall(types::UpdateGroupCall {
                        live_story: false,
                        peer: Some(enums::Peer::Chat(types::PeerChat { chat_id: GROUP_ID })),
                        call: sample_group_call(None, false, None),
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_050,
                    seq: 2,
                }))
                .to_bytes(),
            );
        }
        if CreateConferenceCall::from_bytes(query).is_ok() {
            *lock(&created_dc) += 1;
            let upd = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![enums::Update::GroupCall(types::UpdateGroupCall {
                    live_story: false,
                    peer: None,
                    call: make_conf_call(),
                })],
                users: vec![],
                chats: vec![],
                date: 1_700_000_500,
                seq: 1,
            }));
            return Reply::Result(upd.to_bytes());
        }
        if let Ok(req) = GetGroupCall::from_bytes(query) {
            if let enums::InputGroupCall::Slug(slug) = req.call {
                lock(&slugs_dc).push(slug.slug.clone());
                if slug.slug == EXPIRED_SLUG {
                    return Reply::Error(400, "INVITE_SLUG_EXPIRED".into());
                }
            }
            let resp = types::phone::GroupCall {
                call: make_conf_call(),
                participants: vec![],
                participants_next_offset: String::new(),
                chats: vec![],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = JoinGroupCall::from_bytes(query) {
            if let enums::InputGroupCall::InputGroupCall(gc) = req.call {
                lock(&joined_dc).push(gc.id);
            }
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = DiscardGroupCall::from_bytes(query) {
            if let enums::InputGroupCall::InputGroupCall(gc) = req.call {
                lock(&discarded_dc).push(gc.id);
            }
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));

    // 1. Invalid conference links are rejected locally with zero RPCs and no stale room.
    app.client.dispatch(ClientCommand::OpenConferenceCallLink(
        "not a link / bad".into(),
    ));
    app.client.tick();
    assert!(app.client.snapshot_ref().group_call.error.is_some());
    assert!(app.client.snapshot_ref().group_call.room.is_none());
    assert!(lock(&opened_slugs).is_empty());

    // 2. CreateConferenceCall sends phone.createConferenceCall and surfaces the shareable link.
    app.client.dispatch(ClientCommand::CreateConferenceCall);
    assert!(app.tick_until(|c| {
        c.snapshot_ref().group_call.room.as_ref().is_some_and(|r| {
            r.call_ref.id == CONF_ID
                && r.chat.is_none()
                && r.kind == GroupCallKind::Conference
                && r.invite_link.as_deref() == Some(CONF_URL)
        })
    }));
    assert_eq!(*lock(&created_count), 1);

    // 3. Joining a standalone conference is refused until encrypted conference media transport works.
    app.client.dispatch(ClientCommand::JoinGroupCall {
        mode: GroupCallJoinMode::Speaker,
        invite_hash: None,
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .group_call
            .error
            .as_deref()
            .is_some_and(|e| e.contains("not available yet"))
    );
    assert!(
        app.client
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| !r.joined)
    );
    assert!(lock(&joined_ids).is_empty());

    // 4. Failed slug lookup clears the previous unjoined room so no stale room actions remain.
    app.client
        .dispatch(ClientCommand::OpenConferenceCallLink(format!(
            "https://t.me/call/{EXPIRED_SLUG}"
        )));
    assert!(app.tick_until(|c| {
        !c.snapshot_ref().group_call.loading
            && c.snapshot_ref()
                .group_call
                .error
                .as_deref()
                .is_some_and(|e| e.contains("INVITE_SLUG_EXPIRED"))
    }));
    assert!(app.client.snapshot_ref().group_call.room.is_none());
    assert!(app.client.snapshot_ref().group_call.target_chat.is_none());

    // 5. Opening a valid https://t.me/call/<slug> loads via InputGroupCallSlug and creator can discard.
    app.client
        .dispatch(ClientCommand::OpenConferenceCallLink(CONF_URL.into()));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().group_call.room.as_ref().is_some_and(|r| {
            r.call_ref.id == CONF_ID
                && r.kind == GroupCallKind::Conference
                && r.invite_link.as_deref() == Some(CONF_URL)
        })
    }));
    assert_eq!(lock(&opened_slugs).as_slice(), [EXPIRED_SLUG, CONF_SLUG]);

    app.client.dispatch(ClientCommand::DiscardGroupCall);
    assert!(app.tick_until(|c| c.snapshot_ref().group_call.room.is_none()));
    assert_eq!(lock(&discarded_ids).as_slice(), [CONF_ID]);

    // 6. While an active voice chat is joined, opening or creating a conference link keeps the active call intact.
    app.client.dispatch(ClientCommand::CreateGroupCall {
        chat: ChatId::Group(GROUP_ID),
        title: "Team Room".into(),
        schedule_date: None,
        kind: GroupCallKind::VoiceChat,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.call_ref.id == CALL_ID)
    }));
    app.client.dispatch(ClientCommand::JoinGroupCall {
        mode: GroupCallJoinMode::Speaker,
        invite_hash: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.call_ref.id == CALL_ID && r.joined)
    }));
    let slugs_before = lock(&opened_slugs).len();
    let created_before = *lock(&created_count);

    app.client
        .dispatch(ClientCommand::OpenConferenceCallLink(format!(
            "https://t.me/call/{EXPIRED_SLUG}"
        )));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.call_ref.id == CALL_ID
                && r.joined
                && r.chat == Some(ChatId::Group(GROUP_ID)))
    );
    assert_eq!(
        app.client.snapshot_ref().group_call.target_chat,
        Some(ChatId::Group(GROUP_ID))
    );
    assert!(app.client.snapshot_ref().group_call.error.is_some());

    app.client.dispatch(ClientCommand::CreateConferenceCall);
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .group_call
            .room
            .as_ref()
            .is_some_and(|r| r.call_ref.id == CALL_ID && r.joined)
    );
    assert_eq!(lock(&opened_slugs).len(), slugs_before);
    assert_eq!(*lock(&created_count), created_before);
    assert_eq!(lock(&joined_ids).as_slice(), [CALL_ID]);
}

#[test]
fn unavailable_live_media_keeps_the_timestamp_and_ignores_expired_retries() {
    let times = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&times);
    let mut app = viewer(move |at| {
        let mut requested = lock(&sent);
        requested.push(at);
        match requested.len() {
            1 => Reply::Error(400, "TIME_TOO_BIG".into()),
            2 => live_bytes(0),
            _ => Reply::Error(420, "FLOOD_WAIT_1".into()),
        }
    });
    let pending = |c: &crangram_client::TelegramClient| {
        c.snapshot_ref()
            .group_call
            .broadcast
            .as_ref()
            .and_then(|p| p.retry)
    };
    assert!(app.tick_until(|c| pending(c).is_some()));
    let first = pending(&app.client).expect("retry first segment");
    app.client
        .dispatch(ClientCommand::RetryBroadcastPart(first.request_id));
    assert!(app.tick_until(|c| pending(c).is_some_and(|r| r.request_id != first.request_id)));
    let second = pending(&app.client).expect("retry next segment");
    let state = app
        .client
        .snapshot_ref()
        .group_call
        .broadcast
        .as_ref()
        .expect("playback");
    let generation = state.generation;
    let active = state.current.as_ref().expect("first segment").id;
    app.client
        .dispatch(ClientCommand::BroadcastPartEnded(active));
    app.client
        .dispatch(ClientCommand::RetryBroadcastPart(first.request_id));
    app.client.tick();
    assert_eq!(pending(&app.client), Some(second));
    app.client
        .dispatch(ClientCommand::StopBroadcast(generation));
    app.client
        .dispatch(ClientCommand::RetryBroadcastPart(second.request_id));
    app.client.tick();
    assert!(app.client.snapshot_ref().group_call.broadcast.is_none());
    assert_eq!(&*lock(&times), &[118_000, 118_000, 119_000]);
}
