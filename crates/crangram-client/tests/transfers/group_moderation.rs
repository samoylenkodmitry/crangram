//! Group/channel administration, granular default permissions, restrictions/bans,
//! slow mode, member tags, and custom titles (`G05`) verified through public client commands.

use std::sync::{Arc, Mutex};

use crangram_client::{
    AdminPermissions, ChatId, ClientCommand, MemberRestrictions, ModerationParticipantKind,
    validate_custom_title, validate_slow_mode_seconds,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            channels::{EditAdmin, EditBanned, GetFullChannel, GetParticipants, ToggleSlowMode},
            messages::{EditChatDefaultBannedRights, EditChatParticipantRank, GetDialogs},
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, first_name: &str, access_hash: i64) -> enums::User {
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
        access_hash: Some(access_hash),
        first_name: Some(first_name.into()),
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

fn sample_supergroup(id: i64, access_hash: i64) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: true,
        left: false,
        broadcast: false,
        verified: false,
        megagroup: true,
        restricted: false,
        signatures: false,
        min: false,
        scam: false,
        has_link: false,
        has_geo: false,
        slowmode_enabled: true,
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
        title: "Moderation Group".into(),
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: Some(MemberRestrictions::default().to_tl()),
        participants_count: Some(40),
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

fn empty_updates() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date: 1_700_000_999,
        seq: 1,
    }))
    .to_bytes()
}

#[test]
fn moderation_loads_paginates_edits_defaults_slowmode_admins_restrictions_bans_and_ranks() {
    assert!(validate_slow_mode_seconds(45).is_err());
    assert_eq!(validate_slow_mode_seconds(300), Ok(300));
    assert!(validate_custom_title("01234567890123456").is_err());
    assert_eq!(validate_custom_title("  Lead Mod  "), Ok("Lead Mod".into()));

    let permitted_at = cranpose_services::unix_time_secs() as i32 + 30;
    let slow_calls = Arc::new(Mutex::new(Vec::<i32>::new()));
    let admin_calls = Arc::new(Mutex::new(Vec::<(i64, i64, bool, Option<String>)>::new()));
    let banned_calls = Arc::new(Mutex::new(Vec::<(i64, bool, bool)>::new()));
    let rank_calls = Arc::new(Mutex::new(Vec::<(i64, String)>::new()));
    let corrupt_next_defaults = Arc::new(Mutex::new(true));

    let slow_dc = Arc::clone(&slow_calls);
    let admin_dc = Arc::clone(&admin_calls);
    let ban_dc = Arc::clone(&banned_calls);
    let rank_dc = Arc::clone(&rank_calls);
    let corrupt_dc = Arc::clone(&corrupt_next_defaults);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: enums::Peer::Channel(types::PeerChannel { channel_id: 810 }),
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
                        pts: Some(1),
                        draft: None,
                        folder_id: None,
                        ttl_period: None,
                    }))],
                    messages: vec![],
                    topics: None,
                    chats: vec![sample_supergroup(810, 81_000)],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if crangram_tl::api::functions::help::GetAppConfig::from_bytes(data).is_ok() {
            let config = enums::JsonValue::JsonObject(types::JsonObject {
                value: vec![types::JsonObjectValue {
                    key: "telegram_antispam_user_id".into(),
                    value: enums::JsonValue::JsonString(types::JsonString {
                        value: "6000000010".into(),
                    }),
                }],
            });
            return Reply::Result(types::help::AppConfig { hash: 1, config }.to_bytes());
        }
        if GetFullChannel::from_bytes(data).is_ok() {
            return Reply::Result(
                types::messages::ChatFull {
                    full_chat: enums::ChatFull::ChannelFull(Box::new(types::ChannelFull {
                        can_view_participants: true,
                        can_set_username: true,
                        can_set_stickers: false,
                        hidden_prehistory: false,
                        can_set_location: false,
                        has_scheduled: false,
                        can_view_stats: false,
                        blocked: false,
                        can_delete_channel: true,
                        antispam: true,
                        participants_hidden: false,
                        translations_disabled: false,
                        stories_pinned_available: false,
                        view_forum_as_messages: false,
                        restricted_sponsored: false,
                        can_view_revenue: false,
                        paid_media_allowed: false,
                        can_view_stars_revenue: false,
                        paid_reactions_available: false,
                        stargifts_available: false,
                        paid_messages_available: false,
                        has_welcome_messages: false,
                        id: 810,
                        about: String::new(),
                        participants_count: Some(40),
                        admins_count: Some(2),
                        kicked_count: Some(1),
                        banned_count: Some(1),
                        online_count: None,
                        read_inbox_max_id: 1,
                        read_outbox_max_id: 1,
                        unread_count: 0,
                        chat_photo: enums::Photo::Empty(types::PhotoEmpty { id: 0 }),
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
                        exported_invite: None,
                        bot_info: vec![],
                        migrated_from_chat_id: None,
                        migrated_from_max_id: None,
                        pinned_msg_id: None,
                        stickerset: None,
                        available_min_id: None,
                        folder_id: None,
                        linked_chat_id: None,
                        location: None,
                        slowmode_seconds: Some(30),
                        slowmode_next_send_date: Some(permitted_at),
                        stats_dc: None,
                        pts: 1,
                        call: None,
                        ttl_period: None,
                        pending_suggestions: None,
                        groupcall_default_join_as: None,
                        theme_emoticon: None,
                        requests_pending: None,
                        recent_requesters: None,
                        default_send_as: None,
                        available_reactions: None,
                        reactions_limit: None,
                        stories: None,
                        wallpaper: None,
                        boosts_applied: None,
                        boosts_unrestrict: None,
                        emojiset: None,
                        bot_verification: None,
                        stargifts_count: None,
                        send_paid_messages_stars: None,
                        main_tab: None,
                        guard_bot_id: None,
                        share_theme: None,
                    })),
                    chats: vec![sample_supergroup(810, 81_000)],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = GetParticipants::from_bytes(data) {
            match req.filter {
                enums::ChannelParticipantsFilter::ChannelParticipantsAdmins(_) => {
                    assert!(
                        matches!(req.offset, 0 | 1),
                        "the bot must not move the cursor"
                    );
                    let (participants, users) = if req.offset == 0 {
                        (
                            vec![enums::ChannelParticipant::Admin(Box::new(
                                types::ChannelParticipantAdmin {
                                    can_edit: true,
                                    self_: false,
                                    user_id: 301,
                                    inviter_id: Some(1),
                                    promoted_by: 1,
                                    date: 1_700_000_000,
                                    admin_rights: AdminPermissions {
                                        delete_messages: true,
                                        pin_messages: true,
                                        ..AdminPermissions::default()
                                    }
                                    .to_tl(),
                                    rank: Some("Mod".into()),
                                },
                            ))],
                            vec![sample_user(301, "Alice Mod", 301_999)],
                        )
                    } else {
                        (
                            vec![enums::ChannelParticipant::Admin(Box::new(
                                types::ChannelParticipantAdmin {
                                    can_edit: true,
                                    self_: false,
                                    user_id: 302,
                                    inviter_id: Some(1),
                                    promoted_by: 1,
                                    date: 1_700_000_010,
                                    admin_rights: AdminPermissions {
                                        ban_users: true,
                                        ..AdminPermissions::default()
                                    }
                                    .to_tl(),
                                    rank: None,
                                },
                            ))],
                            vec![sample_user(302, "Bob Mod", 302_999)],
                        )
                    };
                    return Reply::Result(
                        enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                            types::channels::ChannelParticipants {
                                count: 2,
                                participants,
                                chats: vec![],
                                users,
                            },
                        ))
                        .to_bytes(),
                    );
                }
                enums::ChannelParticipantsFilter::ChannelParticipantsBanned(_) => {
                    return Reply::Result(
                        enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                            types::channels::ChannelParticipants {
                                count: 1,
                                participants: vec![enums::ChannelParticipant::Banned(Box::new(
                                    types::ChannelParticipantBanned {
                                        left: false,
                                        peer: enums::Peer::User(types::PeerUser { user_id: 401 }),
                                        kicked_by: 1,
                                        date: 1_700_000_100,
                                        banned_rights: MemberRestrictions {
                                            send_media: true,
                                            ..MemberRestrictions::default()
                                        }
                                        .to_tl(),
                                        rank: Some("Muted".into()),
                                    },
                                ))],
                                chats: vec![],
                                users: vec![sample_user(401, "Charlie", 401_999)],
                            },
                        ))
                        .to_bytes(),
                    );
                }
                enums::ChannelParticipantsFilter::ChannelParticipantsKicked(_) => {
                    return Reply::Result(
                        enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                            types::channels::ChannelParticipants {
                                count: 1,
                                participants: vec![enums::ChannelParticipant::Banned(Box::new(
                                    types::ChannelParticipantBanned {
                                        left: true,
                                        peer: enums::Peer::User(types::PeerUser { user_id: 501 }),
                                        kicked_by: 1,
                                        date: 1_700_000_200,
                                        banned_rights: MemberRestrictions {
                                            view_messages: true,
                                            ..MemberRestrictions::default()
                                        }
                                        .to_tl(),
                                        rank: None,
                                    },
                                ))],
                                chats: vec![],
                                users: vec![sample_user(501, "Spammer", 501_999)],
                            },
                        ))
                        .to_bytes(),
                    );
                }
                _ => {}
            }
        }
        if EditChatDefaultBannedRights::from_bytes(data).is_ok() {
            let mut corrupt = lock(&corrupt_dc);
            if *corrupt {
                *corrupt = false;
                return Reply::Result(vec![0xde, 0xad, 0xbe, 0xef]);
            }
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = ToggleSlowMode::from_bytes(data) {
            lock(&slow_dc).push(req.seconds);
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = EditAdmin::from_bytes(data) {
            let (uid, hash) = match req.user_id {
                enums::InputUser::InputUser(u) => (u.user_id, u.access_hash),
                _ => (0, 0),
            };
            lock(&admin_dc).push((uid, hash, req.admin_rights.ban_users, req.rank));
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = EditBanned::from_bytes(data) {
            let uid = match req.participant {
                enums::InputPeer::User(u) => u.user_id,
                _ => 0,
            };
            lock(&ban_dc).push((
                uid,
                req.banned_rights.view_messages,
                req.banned_rights.send_messages,
            ));
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = EditChatParticipantRank::from_bytes(data) {
            let uid = match req.participant {
                enums::InputPeer::User(u) => u.user_id,
                _ => 0,
            };
            lock(&rank_dc).push((uid, req.rank));
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    let group = ChatId::Channel(810);

    // 1. Guard prevents mutations before loading finishes.
    app.client.dispatch(ClientCommand::SetSlowMode {
        chat: group,
        seconds: 60,
    });
    app.client.tick();
    assert!(lock(&slow_calls).is_empty());

    // 2. Open moderation -> loads slow mode (30s), page 1 admins (has_more_admins=true), restricted, banned.
    app.client
        .dispatch(ClientCommand::OpenGroupModeration(group));
    app.client.tick();
    let bot = 6_000_000_010;
    assert!(app.tick_until(|c| {
        let state = &c.snapshot_ref().group_moderation;
        state.loaded && state.antispam_user_id == Some(bot)
    }));
    let state = app.client.snapshot_ref().group_moderation.clone();
    assert_eq!(state.slow_mode_seconds, 30);
    assert_eq!(
        app.client.slow_mode_until_ms(group),
        Some(permitted_at as u64 * 1000)
    );
    assert_eq!(state.admins.len(), 1);
    assert!(state.has_more_admins);
    assert_eq!(state.restricted.len(), 1);
    assert_eq!(state.banned.len(), 1);

    assert!(!state.can_target_member(bot));
    app.client.dispatch(ClientCommand::EditAdminRole {
        chat: group,
        user_id: bot,
        rights: AdminPermissions::default(),
        rank: String::new(),
    });
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().group_moderation.error.as_deref(),
        Some("Telegram manages the anti-spam bot")
    );
    assert!(lock(&admin_calls).is_empty());

    // 3. Paginate admins to page 2.
    app.client
        .dispatch(ClientCommand::LoadMoreModerationParticipants {
            chat: group,
            kind: ModerationParticipantKind::Admins,
        });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        !s.loading_more && s.admins.len() == 2
    }));
    assert!(!app.client.snapshot_ref().group_moderation.has_more_admins);

    // 4. Undecodable default permissions reply reports error without mutating local defaults; retry succeeds.
    let next_defaults = MemberRestrictions {
        send_polls: true,
        embed_links: true,
        ..MemberRestrictions::default()
    };
    app.client
        .dispatch(ClientCommand::UpdateDefaultPermissions {
            chat: group,
            restrictions: next_defaults,
        });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().group_moderation.busy));
    assert!(app.client.snapshot_ref().group_moderation.error.is_some());
    assert!(
        !app.client
            .snapshot_ref()
            .group_moderation
            .default_restrictions
            .send_polls
    );

    app.client
        .dispatch(ClientCommand::UpdateDefaultPermissions {
            chat: group,
            restrictions: next_defaults,
        });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        !s.busy && s.default_restrictions.send_polls && s.default_restrictions.embed_links
    }));

    // 5. Slow mode rejects invalid interval (45s) with zero RPC, accepts 300s.
    app.client.dispatch(ClientCommand::SetSlowMode {
        chat: group,
        seconds: 45,
    });
    app.client.tick();
    assert!(lock(&slow_calls).is_empty());

    app.client.dispatch(ClientCommand::SetSlowMode {
        chat: group,
        seconds: 300,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        !s.busy && s.slow_mode_seconds == 300
    }));
    assert_eq!(*lock(&slow_calls), vec![300]);
    app.client.dispatch(ClientCommand::SetSlowMode {
        chat: group,
        seconds: 0,
    });
    assert!(app.tick_until(|c| c.slow_mode_until_ms(group).is_none()));
    assert_eq!(*lock(&slow_calls), vec![300, 0]);

    // 6. Edit admin rights & custom title (using cached hash 301_999), then demote admin 302.
    app.client.dispatch(ClientCommand::EditAdminRole {
        chat: group,
        user_id: 301,
        rights: AdminPermissions {
            ban_users: true,
            delete_messages: true,
            ..AdminPermissions::default()
        },
        rank: "Head Mod".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        !s.busy
            && s.admins
                .iter()
                .any(|a| a.user_id == 301 && a.rank == "Head Mod" && a.rights.ban_users)
    }));

    app.client.dispatch(ClientCommand::EditAdminRole {
        chat: group,
        user_id: 302,
        rights: AdminPermissions::default(),
        rank: String::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        !s.busy && !s.admins.iter().any(|a| a.user_id == 302)
    }));
    assert_eq!(
        *lock(&admin_calls),
        vec![
            (301, 301_999, true, Some("Head Mod".to_owned())),
            (302, 302_999, false, None),
        ]
    );

    // 7. Edit member tag (`messages.editChatParticipantRank`), ban restricted user 401, and unban 501.
    app.client.dispatch(ClientCommand::EditMemberRank {
        chat: group,
        user_id: 401,
        rank: "VIP".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        !s.busy
            && s.restricted
                .iter()
                .any(|r| r.user_id == 401 && r.rank == "VIP")
    }));
    assert_eq!(*lock(&rank_calls), vec![(401, "VIP".to_owned())]);

    app.client.dispatch(ClientCommand::EditMemberRestriction {
        chat: group,
        user_id: 401,
        restrictions: MemberRestrictions {
            view_messages: true,
            ..MemberRestrictions::default()
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        !s.busy
            && !s.restricted.iter().any(|r| r.user_id == 401)
            && s.banned.iter().any(|b| b.user_id == 401)
    }));

    app.client.dispatch(ClientCommand::EditMemberRestriction {
        chat: group,
        user_id: 501,
        restrictions: MemberRestrictions::default(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        !s.busy && !s.banned.iter().any(|b| b.user_id == 501)
    }));
    assert_eq!(
        *lock(&banned_calls),
        vec![(401, true, false), (501, false, false)]
    );
}

#[test]
fn moderation_refuses_readonly_noneditable_admin_creator_and_ignores_late_replies_after_group_switch()
 {
    let readonly_supergroup = |id: i64, access_hash: i64| {
        let mut group = sample_supergroup(id, access_hash);
        let enums::Chat::Channel(chat) = &mut group else {
            panic!("expected a supergroup");
        };
        chat.creator = false;
        chat.title = "Readonly Group".into();
        group
    };

    let edit_admin_calls = Arc::new(Mutex::new(0usize));
    let other_mutation_calls = Arc::new(Mutex::new(0usize));
    let held_slowmode_req = Arc::new(Mutex::new(Option::<i64>::None));

    let ea_dc = Arc::clone(&edit_admin_calls);
    let om_dc = Arc::clone(&other_mutation_calls);
    let ro_chat = readonly_supergroup(820, 82_000);
    let ro_chat_full = ro_chat.clone();

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![
                        enums::Dialog::Dialog(Box::new(types::Dialog {
                            pinned: false,
                            unread_mark: false,
                            view_forum_as_messages: false,
                            spam: false,
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 820 }),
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
                            pts: Some(1),
                            draft: None,
                            folder_id: None,
                            ttl_period: None,
                        })),
                        enums::Dialog::Dialog(Box::new(types::Dialog {
                            pinned: false,
                            unread_mark: false,
                            view_forum_as_messages: false,
                            spam: false,
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 821 }),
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
                            pts: Some(1),
                            draft: None,
                            folder_id: None,
                            ttl_period: None,
                        })),
                        enums::Dialog::Dialog(Box::new(types::Dialog {
                            pinned: false,
                            unread_mark: false,
                            view_forum_as_messages: false,
                            spam: false,
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 822 }),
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
                            pts: Some(1),
                            draft: None,
                            folder_id: None,
                            ttl_period: None,
                        })),
                    ],
                    messages: vec![],
                    topics: None,
                    chats: vec![
                        ro_chat.clone(),
                        sample_supergroup(821, 82_100),
                        sample_supergroup(822, 82_200),
                    ],
                    users: vec![
                        sample_user(100, "Owner", 100_111),
                        sample_user(303, "LockedAdmin", 303_333),
                    ],
                }))
                .to_bytes(),
            );
        }

        if let Ok(req) = GetFullChannel::from_bytes(data)
            && let enums::InputChannel::InputChannel(ch) = req.channel
        {
            let chat_obj = if ch.channel_id == 820 {
                ro_chat_full.clone()
            } else {
                sample_supergroup(ch.channel_id, ch.access_hash)
            };
            return Reply::Result(
                types::messages::ChatFull {
                    full_chat: enums::ChatFull::ChannelFull(Box::new(types::ChannelFull {
                        can_view_participants: true,
                        can_set_username: ch.channel_id != 820,
                        can_set_stickers: false,
                        hidden_prehistory: false,
                        can_set_location: false,
                        has_scheduled: false,
                        can_view_stats: false,
                        blocked: false,
                        can_delete_channel: ch.channel_id != 820,
                        antispam: false,
                        participants_hidden: false,
                        translations_disabled: false,
                        stories_pinned_available: false,
                        view_forum_as_messages: false,
                        restricted_sponsored: false,
                        can_view_revenue: false,
                        paid_media_allowed: false,
                        can_view_stars_revenue: false,
                        paid_reactions_available: false,
                        stargifts_available: false,
                        paid_messages_available: false,
                        has_welcome_messages: false,
                        id: ch.channel_id,
                        about: String::new(),
                        participants_count: Some(20),
                        admins_count: Some(2),
                        kicked_count: None,
                        banned_count: None,
                        online_count: None,
                        read_inbox_max_id: 1,
                        read_outbox_max_id: 1,
                        unread_count: 0,
                        chat_photo: enums::Photo::Empty(types::PhotoEmpty { id: 0 }),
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
                        exported_invite: None,
                        bot_info: vec![],
                        migrated_from_chat_id: None,
                        migrated_from_max_id: None,
                        pinned_msg_id: None,
                        stickerset: None,
                        available_min_id: None,
                        folder_id: None,
                        linked_chat_id: None,
                        location: None,
                        slowmode_seconds: Some(if ch.channel_id == 822 { 60 } else { 0 }),
                        slowmode_next_send_date: None,
                        stats_dc: None,
                        pts: 1,
                        call: None,
                        ttl_period: None,
                        pending_suggestions: None,
                        groupcall_default_join_as: None,
                        theme_emoticon: None,
                        requests_pending: None,
                        recent_requesters: None,
                        default_send_as: None,
                        available_reactions: None,
                        reactions_limit: None,
                        stories: None,
                        wallpaper: None,
                        boosts_applied: None,
                        boosts_unrestrict: None,
                        emojiset: None,
                        bot_verification: None,
                        stargifts_count: None,
                        send_paid_messages_stars: None,
                        main_tab: None,
                        guard_bot_id: None,
                        share_theme: None,
                    })),
                    chats: vec![chat_obj],
                    users: vec![],
                }
                .to_bytes(),
            );
        }

        if let Ok(req) = GetParticipants::from_bytes(data) {
            if matches!(
                req.filter,
                enums::ChannelParticipantsFilter::ChannelParticipantsAdmins(_)
            ) {
                return Reply::Result(
                    enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                        types::channels::ChannelParticipants {
                            count: 2,
                            participants: vec![
                                enums::ChannelParticipant::Creator(
                                    types::ChannelParticipantCreator {
                                        user_id: 100,
                                        admin_rights: AdminPermissions::default().to_tl(),
                                        rank: Some("Owner".into()),
                                    },
                                ),
                                enums::ChannelParticipant::Admin(Box::new(
                                    types::ChannelParticipantAdmin {
                                        can_edit: false,
                                        self_: false,
                                        user_id: 303,
                                        inviter_id: Some(100),
                                        promoted_by: 100,
                                        date: 1_700_000_000,
                                        admin_rights: AdminPermissions {
                                            delete_messages: true,
                                            ..AdminPermissions::default()
                                        }
                                        .to_tl(),
                                        rank: Some("Locked".into()),
                                    },
                                )),
                            ],
                            chats: vec![],
                            users: vec![
                                sample_user(100, "Owner", 100_111),
                                sample_user(303, "LockedAdmin", 303_333),
                            ],
                        },
                    ))
                    .to_bytes(),
                );
            }
            return Reply::Result(
                enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                    types::channels::ChannelParticipants {
                        count: 0,
                        participants: vec![],
                        chats: vec![],
                        users: vec![],
                    },
                ))
                .to_bytes(),
            );
        }

        if EditAdmin::from_bytes(data).is_ok() {
            *lock(&ea_dc) += 1;
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = ToggleSlowMode::from_bytes(data) {
            *lock(&om_dc) += 1;
            if let enums::InputChannel::InputChannel(ch) = req.channel
                && ch.channel_id == 821
            {
                // Hold reply for Group 821 to verify late reply isolation after switching to 822.
                return Reply::Silence;
            }
            return Reply::Result(empty_updates());
        }
        if EditChatDefaultBannedRights::from_bytes(data).is_ok()
            || EditBanned::from_bytes(data).is_ok()
            || EditChatParticipantRank::from_bytes(data).is_ok()
        {
            *lock(&om_dc) += 1;
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });
    let _ = held_slowmode_req;

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 3));

    // 1. Read-only supergroup refuses all moderation mutations locally (zero RPCs).
    let ro = ChatId::Channel(820);
    app.client.dispatch(ClientCommand::OpenGroupModeration(ro));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        s.loaded && s.chat == Some(ro)
    }));
    assert!(!app.client.snapshot_ref().group_moderation.can_ban_users);
    assert!(!app.client.snapshot_ref().group_moderation.can_add_admins);
    assert!(!app.client.snapshot_ref().group_moderation.can_manage_ranks);

    app.client
        .dispatch(ClientCommand::UpdateDefaultPermissions {
            chat: ro,
            restrictions: MemberRestrictions {
                send_polls: true,
                ..MemberRestrictions::default()
            },
        });
    app.client.dispatch(ClientCommand::SetSlowMode {
        chat: ro,
        seconds: 30,
    });
    app.client.dispatch(ClientCommand::EditAdminRole {
        chat: ro,
        user_id: 303,
        rights: AdminPermissions::default(),
        rank: String::new(),
    });
    app.client.dispatch(ClientCommand::EditMemberRank {
        chat: ro,
        user_id: 303,
        rank: "Blocked".into(),
    });
    for _ in 0..3 {
        app.client.tick();
    }
    assert_eq!(*lock(&edit_admin_calls), 0);
    assert_eq!(*lock(&other_mutation_calls), 0);
    assert!(app.client.snapshot_ref().group_moderation.error.is_some());

    // 2. Editable supergroup (821): refuses mutating creator (100) AND non-editable admin (303).
    let g1 = ChatId::Channel(821);
    app.client.dispatch(ClientCommand::OpenGroupModeration(g1));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        s.loaded && s.chat == Some(g1) && s.can_add_admins
    }));

    app.client.dispatch(ClientCommand::EditAdminRole {
        chat: g1,
        user_id: 100,
        rights: AdminPermissions::default(),
        rank: "Nope".into(),
    });
    app.client.dispatch(ClientCommand::EditAdminRole {
        chat: g1,
        user_id: 303,
        rights: AdminPermissions::default(),
        rank: "Nope".into(),
    });
    for _ in 0..3 {
        app.client.tick();
    }
    assert_eq!(
        *lock(&edit_admin_calls),
        0,
        "client must refuse editing creator or can_edit == false admin locally"
    );
    assert!(app.client.snapshot_ref().group_moderation.error.is_some());

    for user_id in [100, 303] {
        app.client.dispatch(ClientCommand::EditMemberRestriction {
            chat: g1,
            user_id,
            restrictions: MemberRestrictions {
                view_messages: true,
                ..MemberRestrictions::default()
            },
        });
        app.client.tick();
        app.client.dispatch(ClientCommand::EditMemberRank {
            chat: g1,
            user_id,
            rank: "Not allowed".into(),
        });
        app.client.tick();
    }
    assert_eq!(
        *lock(&other_mutation_calls),
        0,
        "locked roles cannot be changed from the members list"
    );

    // 3. Switch from Group 821 (with in-flight unanswered ToggleSlowMode) to Group 822:
    //    Group 822 starts clean (not busy), loads slow_mode == 60, and a late reply for 821
    //    must NOT clobber Group 822's busy flag, slow_mode, or error.
    app.client.dispatch(ClientCommand::SetSlowMode {
        chat: g1,
        seconds: 300,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().group_moderation.busy);
    assert_eq!(*lock(&other_mutation_calls), 1);

    let g2 = ChatId::Channel(822);
    app.client.dispatch(ClientCommand::OpenGroupModeration(g2));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().group_moderation;
        s.loaded && s.chat == Some(g2) && s.slow_mode_seconds == 60
    }));
    assert!(!app.client.snapshot_ref().group_moderation.busy);
    assert!(app.client.snapshot_ref().group_moderation.error.is_none());

    // Revocation can arrive while this panel is still open, without another full load.
    let push = |chat| {
        types::Updates {
            updates: vec![],
            users: vec![],
            chats: vec![chat],
            date: 1_700_001_000,
            seq: 0,
        }
        .to_bytes()
    };
    app.deliver(push(readonly_supergroup(821, 82_100)));
    assert!(app.client.snapshot_ref().group_moderation.can_add_admins);
    app.deliver(push(readonly_supergroup(822, 82_200)));
    let current = &app.client.snapshot_ref().group_moderation;
    assert!(current.loaded && current.chat == Some(g2));
    assert!(!current.can_add_admins && !current.is_creator);
    assert!(!current.can_ban_users && !current.can_manage_ranks);
    app.client.dispatch(ClientCommand::SetSlowMode {
        chat: g2,
        seconds: 300,
    });
    app.client.tick();
    assert_eq!(*lock(&other_mutation_calls), 1, "rights were revoked");
    assert_eq!(
        app.client.snapshot_ref().group_moderation.slow_mode_seconds,
        60
    );
    app.deliver(push(sample_supergroup(822, 82_200)));
    assert!(app.client.snapshot_ref().group_moderation.can_add_admins);
}
