//! Member & administrator search with pagination, inviting/removing members,
//! and invite privacy restrictions (`G04`) through public client commands.

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, GroupMemberRole, MemberSearchFilter};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            channels::{EditBanned, GetParticipants, InviteToChannel},
            messages::{AddChatUser, DeleteChatUser, GetDialogs, GetFullChat},
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_channel(id: i64, access_hash: i64, title: &str) -> enums::Chat {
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
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(5),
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

fn sample_basic_chat(id: i64, title: &str) -> enums::Chat {
    enums::Chat::Chat(Box::new(types::Chat {
        creator: true,
        left: false,
        deactivated: false,
        call_active: false,
        call_not_empty: false,
        noforwards: false,
        id,
        title: title.into(),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        participants_count: 3,
        date: 1_700_000_000,
        version: 1,
        migrated_to: None,
        admin_rights: None,
        default_banned_rights: None,
    }))
}

fn sample_user(id: i64, access_hash: i64, first: &str, username: Option<&str>) -> enums::User {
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
        first_name: Some(first.into()),
        last_name: None,
        username: username.map(str::to_owned),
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

fn empty_updates() -> enums::Updates {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date: 1_700_000_900,
        seq: 1,
    }))
}

#[test]
fn members_search_pagination_invites_privacy_restrictions_and_removal() {
    let search_queries = Arc::new(Mutex::new(Vec::<(String, i32)>::new()));
    let admin_queries = Arc::new(Mutex::new(Vec::<i32>::new()));
    let invited_batches = Arc::new(Mutex::new(Vec::<Vec<i64>>::new()));
    let removed_channel_users = Arc::new(Mutex::new(Vec::<i64>::new()));
    let removed_basic_users = Arc::new(Mutex::new(Vec::<(i64, bool)>::new()));
    let corrupt_next_remove = Arc::new(Mutex::new(true));

    let sq_dc = Arc::clone(&search_queries);
    let aq_dc = Arc::clone(&admin_queries);
    let inv_dc = Arc::clone(&invited_batches);
    let rch_dc = Arc::clone(&removed_channel_users);
    let rbg_dc = Arc::clone(&removed_basic_users);
    let corr_dc = Arc::clone(&corrupt_next_remove);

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
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 950 }),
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
                            peer: enums::Peer::Chat(types::PeerChat { chat_id: 951 }),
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
                        })),
                    ],
                    messages: vec![],
                    topics: None,
                    chats: vec![
                        sample_channel(950, 95_000, "Rust Supergroup"),
                        sample_basic_chat(951, "Legacy Basic Group"),
                    ],
                    users: vec![
                        sample_user(501, 50_100, "Alice", Some("alice")),
                        sample_user(502, 50_200, "Bob", Some("bob")),
                        sample_user(503, 50_300, "Carol", Some("carol")),
                        sample_user(504, 50_400, "Dave", Some("dave")),
                        sample_user(505, 50_500, "Eve", Some("eve")),
                    ],
                }))
                .to_bytes(),
            );
        }

        if let Ok(req) = GetParticipants::from_bytes(data) {
            match req.filter {
                enums::ChannelParticipantsFilter::ChannelParticipantsSearch(s) => {
                    lock(&sq_dc).push((s.q, req.offset));
                    if req.offset == 0 {
                        return Reply::Result(
                            enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                                types::channels::ChannelParticipants {
                                    count: 2,
                                    participants: vec![
                                        enums::ChannelParticipant::ChannelParticipant(Box::new(
                                            types::ChannelParticipant {
                                                user_id: 501,
                                                date: 1_700_000_000,
                                                subscription_until_date: None,
                                                rank: Some("Core".into()),
                                            },
                                        )),
                                    ],
                                    chats: vec![],
                                    users: vec![sample_user(501, 50_100, "Alice", Some("alice"))],
                                },
                            ))
                            .to_bytes(),
                        );
                    }
                    return Reply::Result(
                        enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                            types::channels::ChannelParticipants {
                                count: 2,
                                participants: vec![enums::ChannelParticipant::ChannelParticipant(
                                    Box::new(types::ChannelParticipant {
                                        user_id: 502,
                                        date: 1_700_000_001,
                                        subscription_until_date: None,
                                        rank: None,
                                    }),
                                )],
                                chats: vec![],
                                users: vec![sample_user(502, 50_200, "Bob", Some("bob"))],
                            },
                        ))
                        .to_bytes(),
                    );
                }
                enums::ChannelParticipantsFilter::ChannelParticipantsAdmins(_) => {
                    lock(&aq_dc).push(req.offset);
                    return Reply::Result(
                        enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                            types::channels::ChannelParticipants {
                                count: 1,
                                participants: vec![enums::ChannelParticipant::Creator(
                                    types::ChannelParticipantCreator {
                                        user_id: 501,
                                        admin_rights: types::ChatAdminRights {
                                            change_info: true,
                                            post_messages: true,
                                            edit_messages: true,
                                            delete_messages: true,
                                            ban_users: true,
                                            invite_users: true,
                                            pin_messages: true,
                                            add_admins: true,
                                            anonymous: false,
                                            manage_call: true,
                                            other: true,
                                            manage_topics: true,
                                            post_stories: false,
                                            edit_stories: false,
                                            delete_stories: false,
                                            manage_direct_messages: false,
                                            manage_ranks: true,
                                            manage_linked_peers: false,
                                            manage_welcome_messages: false,
                                        },
                                        rank: Some("Founder".into()),
                                    },
                                )],
                                chats: vec![],
                                users: vec![sample_user(501, 50_100, "Alice", Some("alice"))],
                            },
                        ))
                        .to_bytes(),
                    );
                }
                _ => {}
            }
        }

        if let Ok(req) = GetFullChat::from_bytes(data) {
            return Reply::Result(
                types::messages::ChatFull {
                    full_chat: enums::ChatFull::ChatFull(Box::new(types::ChatFull {
                        can_set_username: false,
                        has_scheduled: false,
                        translations_disabled: false,
                        has_welcome_messages: false,
                        id: req.chat_id,
                        about: String::new(),
                        participants: enums::ChatParticipants::ChatParticipants(
                            types::ChatParticipants {
                                chat_id: req.chat_id,
                                participants: vec![
                                    enums::ChatParticipant::Creator(
                                        types::ChatParticipantCreator {
                                            user_id: 501,
                                            rank: None,
                                        },
                                    ),
                                    enums::ChatParticipant::ChatParticipant(Box::new(
                                        types::ChatParticipant {
                                            user_id: 502,
                                            inviter_id: 501,
                                            date: 1_700_000_000,
                                            rank: None,
                                        },
                                    )),
                                ],
                                version: 1,
                            },
                        ),
                        chat_photo: None,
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
                        bot_info: None,
                        pinned_msg_id: None,
                        folder_id: None,
                        call: None,
                        ttl_period: None,
                        groupcall_default_join_as: None,
                        theme_emoticon: None,
                        requests_pending: None,
                        recent_requesters: None,
                        available_reactions: None,
                        reactions_limit: None,
                    })),
                    chats: vec![sample_basic_chat(req.chat_id, "Legacy Basic Group")],
                    users: vec![
                        sample_user(501, 50_100, "Alice", Some("alice")),
                        sample_user(502, 50_200, "Bob", Some("bob")),
                    ],
                }
                .to_bytes(),
            );
        }

        if let Ok(req) = InviteToChannel::from_bytes(data) {
            let ids: Vec<i64> = req
                .users
                .iter()
                .filter_map(|u| match u {
                    enums::InputUser::InputUser(iu) => Some(iu.user_id),
                    _ => None,
                })
                .collect();
            lock(&inv_dc).push(ids.clone());
            // Batch [503, 504] -> partial success (504 missing_invitee with premium hint).
            if ids == vec![503, 504] {
                return Reply::Result(
                    types::messages::InvitedUsers {
                        updates: empty_updates(),
                        missing_invitees: vec![types::MissingInvitee {
                            premium_would_allow_invite: true,
                            premium_required_for_pm: false,
                            user_id: 504,
                        }],
                    }
                    .to_bytes(),
                );
            }
            // Single user [505] -> all-restricted MissingInvitee (must report error, not "Invited").
            if ids == vec![505] {
                return Reply::Result(
                    types::messages::InvitedUsers {
                        updates: empty_updates(),
                        missing_invitees: vec![types::MissingInvitee {
                            premium_would_allow_invite: false,
                            premium_required_for_pm: true,
                            user_id: 505,
                        }],
                    }
                    .to_bytes(),
                );
            }
            return Reply::Error(403, "USER_PRIVACY_RESTRICTED".into());
        }

        if let Ok(req) = AddChatUser::from_bytes(data) {
            if let enums::InputUser::InputUser(iu) = req.user_id {
                lock(&inv_dc).push(vec![iu.user_id]);
            }
            return Reply::Error(403, "USER_PRIVACY_RESTRICTED".into());
        }

        if let Ok(req) = EditBanned::from_bytes(data) {
            if let enums::InputPeer::User(u) = req.participant {
                lock(&rch_dc).push(u.user_id);
            }
            let mut corrupt = lock(&corr_dc);
            if *corrupt {
                *corrupt = false;
                return Reply::Result(vec![0xde, 0xad, 0xbe, 0xef]);
            }
            return Reply::Result(empty_updates().to_bytes());
        }

        if let Ok(req) = DeleteChatUser::from_bytes(data) {
            if let enums::InputUser::InputUser(iu) = req.user_id {
                lock(&rbg_dc).push((iu.user_id, req.revoke_history));
            }
            return Reply::Result(empty_updates().to_bytes());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));

    let supergroup = ChatId::Channel(950);
    // 1. Search all members -> page 1 with has_more == true, then paginate page 2 with exact offset == 1.
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: supergroup,
        filter: MemberSearchFilter::AllMembers,
        query: "al".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().member_actions;
        s.loaded && s.members.len() == 1 && s.has_more
    }));

    app.client
        .dispatch(ClientCommand::LoadMoreGroupMembers { chat: supergroup });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().member_actions;
        !s.loading_more && s.members.len() == 2 && !s.has_more
    }));
    assert_eq!(
        *lock(&search_queries),
        vec![("al".into(), 0), ("al".into(), 1)]
    );

    // 2. Partial invite success: 503 added, 504 recorded in privacy_restrictions with premium hint.
    app.client.dispatch(ClientCommand::InviteGroupMembers {
        chat: supergroup,
        user_ids: vec![503, 504],
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().member_actions.busy));
    let snap = &app.client.snapshot_ref().member_actions;
    assert!(snap.members.iter().any(|m| m.user_id == 503));
    assert!(!snap.members.iter().any(|m| m.user_id == 504));
    assert_eq!(snap.privacy_restrictions.len(), 1);
    assert_eq!(snap.privacy_restrictions[0].user_id, 504);
    assert!(snap.privacy_restrictions[0].premium_would_allow_invite);
    assert!(
        snap.status_message
            .as_deref()
            .is_some_and(|s| s.contains("Invited 1"))
    );

    // 3. All-restricted invite: 505 missing_invitee -> must surface error and NOT claim success!
    app.client.dispatch(ClientCommand::InviteGroupMembers {
        chat: supergroup,
        user_ids: vec![505],
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().member_actions.busy));
    let snap = &app.client.snapshot_ref().member_actions;
    assert!(snap.error.is_some());
    assert!(snap.status_message.is_none());
    assert_eq!(snap.privacy_restrictions[0].user_id, 505);

    // 4. Remove member: first reply undecodable Updates -> preserves member & reports error; retry succeeds!
    app.client.dispatch(ClientCommand::RemoveGroupMember {
        chat: supergroup,
        user_id: 502,
        revoke_history: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().member_actions.busy));
    assert!(app.client.snapshot_ref().member_actions.error.is_some());
    assert!(
        app.client
            .snapshot_ref()
            .member_actions
            .members
            .iter()
            .any(|m| m.user_id == 502),
        "undecodable Updates must not mutate local members"
    );

    app.client.dispatch(ClientCommand::RemoveGroupMember {
        chat: supergroup,
        user_id: 502,
        revoke_history: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().member_actions.busy));
    assert!(
        !app.client
            .snapshot_ref()
            .member_actions
            .members
            .iter()
            .any(|m| m.user_id == 502)
    );
    assert_eq!(*lock(&removed_channel_users), vec![502, 502]);

    // 5. Administrators filter returns Creator role + custom rank.
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: supergroup,
        filter: MemberSearchFilter::Administrators,
        query: String::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().member_actions;
        s.loaded
            && s.filter == MemberSearchFilter::Administrators
            && s.members.len() == 1
            && s.members[0].role == GroupMemberRole::Creator
    }));
    assert_eq!(*lock(&admin_queries), vec![0]);

    // 6. Basic group: loads via GetFullChat, handles USER_PRIVACY_RESTRICTED error on AddChatUser,
    //    and removes member via DeleteChatUser with revoke_history: true.
    let basic = ChatId::Group(951);
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: basic,
        filter: MemberSearchFilter::AllMembers,
        query: String::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().member_actions;
        s.loaded && s.chat == Some(basic) && s.members.len() == 2
    }));

    app.client.dispatch(ClientCommand::InviteGroupMembers {
        chat: basic,
        user_ids: vec![503],
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().member_actions.busy));
    assert_eq!(
        app.client
            .snapshot_ref()
            .member_actions
            .privacy_restrictions
            .len(),
        1
    );
    assert!(app.client.snapshot_ref().member_actions.error.is_some());

    app.client.dispatch(ClientCommand::RemoveGroupMember {
        chat: basic,
        user_id: 502,
        revoke_history: true,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().member_actions.busy));
    assert_eq!(*lock(&removed_basic_users), vec![(502, true)]);
    assert_eq!(app.client.snapshot_ref().member_actions.members.len(), 1);
}

#[test]
fn members_enforce_invite_and_remove_rights_protect_creator_and_self_and_ignore_stale_search_replies()
 {
    let invite_rpcs = Arc::new(Mutex::new(Vec::<Vec<i64>>::new()));
    let remove_rpcs = Arc::new(Mutex::new(Vec::<i64>::new()));
    let stale_same_query_hits = Arc::new(Mutex::new(0u32));

    let inv_dc = Arc::clone(&invite_rpcs);
    let rem_dc = Arc::clone(&remove_rpcs);
    let same_dc = Arc::clone(&stale_same_query_hits);

    let restricted_rights = types::ChatBannedRights {
        view_messages: false,
        send_messages: false,
        send_media: false,
        send_stickers: false,
        send_gifs: false,
        send_games: false,
        send_inline: false,
        embed_links: false,
        send_polls: false,
        change_info: true,
        invite_users: true,
        pin_messages: true,
        manage_topics: true,
        send_photos: false,
        send_videos: false,
        send_roundvideos: false,
        send_audios: false,
        send_voices: false,
        send_docs: false,
        send_plain: false,
        edit_rank: true,
        send_reactions: false,
        manage_linked_peers: false,
        until_date: 0,
    };

    let readonly_channel = {
        let enums::Chat::Channel(mut ch) = sample_channel(960, 96_000, "Readonly Group") else {
            unreachable!();
        };
        ch.creator = false;
        ch.default_banned_rights = Some(restricted_rights.clone());
        enums::Chat::Channel(ch)
    };

    let mod_channel = {
        let enums::Chat::Channel(mut ch) = sample_channel(961, 96_100, "Mod Group") else {
            unreachable!();
        };
        ch.creator = false;
        ch.default_banned_rights = Some(restricted_rights);
        ch.admin_rights = Some(types::ChatAdminRights {
            change_info: false,
            post_messages: false,
            edit_messages: false,
            delete_messages: true,
            ban_users: true,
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
        });
        enums::Chat::Channel(ch)
    };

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
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 960 }),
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
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 961 }),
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
                    chats: vec![readonly_channel.clone(), mod_channel.clone()],
                    users: vec![
                        sample_user(5, 5_000, "Self User", Some("selfuser")),
                        sample_user(501, 50_100, "Owner Alice", Some("alice")),
                        sample_user(502, 50_200, "Member Bob", Some("bob")),
                        sample_user(503, 50_300, "Admin Carol", Some("carol")),
                        sample_user(504, 50_400, "Contact Dave", Some("dave")),
                    ],
                }))
                .to_bytes(),
            );
        }

        if let Ok(req) = GetParticipants::from_bytes(data) {
            let enums::ChannelParticipantsFilter::ChannelParticipantsSearch(s) = req.filter else {
                return Reply::Silence;
            };
            match s.q.as_str() {
                "old_err" => return Reply::Error(400, "STALE_QUERY_ERROR".into()),
                "old_ok" => {
                    return Reply::Result(
                        enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                            types::channels::ChannelParticipants {
                                count: 1,
                                participants: vec![enums::ChannelParticipant::ChannelParticipant(
                                    Box::new(types::ChannelParticipant {
                                        user_id: 504,
                                        date: 1_700_000_000,
                                        subscription_until_date: None,
                                        rank: None,
                                    }),
                                )],
                                chats: vec![],
                                users: vec![sample_user(504, 50_400, "Contact Dave", Some("dave"))],
                            },
                        ))
                        .to_bytes(),
                    );
                }
                "pending_new" => return Reply::Silence,
                "same_race" => {
                    let mut hits = lock(&same_dc);
                    *hits += 1;
                    if *hits == 1 {
                        return Reply::Result(
                            enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                                types::channels::ChannelParticipants {
                                    count: 1,
                                    participants: vec![
                                        enums::ChannelParticipant::ChannelParticipant(Box::new(
                                            types::ChannelParticipant {
                                                user_id: 504,
                                                date: 1_700_000_000,
                                                subscription_until_date: None,
                                                rank: None,
                                            },
                                        )),
                                    ],
                                    chats: vec![],
                                    users: vec![sample_user(
                                        504,
                                        50_400,
                                        "Contact Dave",
                                        Some("dave"),
                                    )],
                                },
                            ))
                            .to_bytes(),
                        );
                    }
                    return Reply::Silence;
                }
                "fresh" => {
                    return Reply::Result(
                        enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                            types::channels::ChannelParticipants {
                                count: 1,
                                participants: vec![enums::ChannelParticipant::ChannelParticipant(
                                    Box::new(types::ChannelParticipant {
                                        user_id: 502,
                                        date: 1_700_000_001,
                                        subscription_until_date: None,
                                        rank: None,
                                    }),
                                )],
                                chats: vec![],
                                users: vec![sample_user(502, 50_200, "Member Bob", Some("bob"))],
                            },
                        ))
                        .to_bytes(),
                    );
                }
                _ => {
                    let admin_rights = types::ChatAdminRights {
                        change_info: false,
                        post_messages: false,
                        edit_messages: false,
                        delete_messages: true,
                        ban_users: true,
                        invite_users: true,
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
                    };
                    return Reply::Result(
                        enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                            types::channels::ChannelParticipants {
                                count: 4,
                                participants: vec![
                                    enums::ChannelParticipant::Creator(
                                        types::ChannelParticipantCreator {
                                            user_id: 501,
                                            admin_rights: admin_rights.clone(),
                                            rank: Some("Founder".into()),
                                        },
                                    ),
                                    enums::ChannelParticipant::Admin(Box::new(
                                        types::ChannelParticipantAdmin {
                                            can_edit: false,
                                            self_: false,
                                            user_id: 503,
                                            inviter_id: Some(501),
                                            promoted_by: 501,
                                            date: 1_700_000_000,
                                            admin_rights,
                                            rank: Some("Mod".into()),
                                        },
                                    )),
                                    enums::ChannelParticipant::Self_(Box::new(
                                        types::ChannelParticipantSelf {
                                            via_request: false,
                                            user_id: 5,
                                            inviter_id: 501,
                                            date: 1_700_000_001,
                                            subscription_until_date: None,
                                            rank: None,
                                        },
                                    )),
                                    enums::ChannelParticipant::ChannelParticipant(Box::new(
                                        types::ChannelParticipant {
                                            user_id: 502,
                                            date: 1_700_000_002,
                                            subscription_until_date: None,
                                            rank: None,
                                        },
                                    )),
                                ],
                                chats: vec![],
                                users: vec![
                                    sample_user(5, 5_000, "Self User", Some("selfuser")),
                                    sample_user(501, 50_100, "Owner Alice", Some("alice")),
                                    sample_user(502, 50_200, "Member Bob", Some("bob")),
                                    sample_user(503, 50_300, "Admin Carol", Some("carol")),
                                ],
                            },
                        ))
                        .to_bytes(),
                    );
                }
            }
        }

        if let Ok(req) = InviteToChannel::from_bytes(data) {
            let ids: Vec<i64> = req
                .users
                .iter()
                .filter_map(|u| match u {
                    enums::InputUser::InputUser(iu) => Some(iu.user_id),
                    _ => None,
                })
                .collect();
            lock(&inv_dc).push(ids);
            return Reply::Result(
                types::messages::InvitedUsers {
                    updates: empty_updates(),
                    missing_invitees: vec![],
                }
                .to_bytes(),
            );
        }

        if let Ok(req) = EditBanned::from_bytes(data) {
            if let enums::InputPeer::User(u) = req.participant {
                lock(&rem_dc).push(u.user_id);
            }
            return Reply::Result(empty_updates().to_bytes());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));

    // 1. Read-only regular member: neither invite nor remove rights -> zero RPCs on both.
    let readonly = ChatId::Channel(960);
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: readonly,
        filter: MemberSearchFilter::AllMembers,
        query: String::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().member_actions.loaded));
    {
        let s = &app.client.snapshot_ref().member_actions;
        assert!(!s.can_invite_members);
        assert!(!s.can_remove_members);
        assert!(s.members.iter().all(|m| !m.removable));
    }

    app.client.dispatch(ClientCommand::InviteGroupMembers {
        chat: readonly,
        user_ids: vec![504],
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().member_actions.error.is_some());
    assert!(lock(&invite_rpcs).is_empty());

    app.client.dispatch(ClientCommand::RemoveGroupMember {
        chat: readonly,
        user_id: 502,
        revoke_history: false,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().member_actions.error.is_some());
    assert!(lock(&remove_rpcs).is_empty());

    // 2. Moderator with ban_users=true, invite_users=false:
    //    - Invite refused locally (0 RPCs).
    //    - Removing creator (501), signed-in user (5), or non-editable admin (503) refused locally (0 RPCs).
    //    - Removing regular member (502) succeeds.
    let mod_group = ChatId::Channel(961);
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: mod_group,
        filter: MemberSearchFilter::AllMembers,
        query: String::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().member_actions;
        s.chat == Some(mod_group) && s.loaded
    }));
    {
        let s = &app.client.snapshot_ref().member_actions;
        assert!(!s.can_invite_members);
        assert!(s.can_remove_members);
        let find_rem = |uid: i64| {
            s.members
                .iter()
                .find(|m| m.user_id == uid)
                .unwrap()
                .removable
        };
        assert!(!find_rem(501), "creator must not be removable");
        assert!(!find_rem(5), "signed-in user must not be removable");
        assert!(!find_rem(503), "non-editable admin must not be removable");
        assert!(find_rem(502), "regular member must be removable");
    }

    app.client.dispatch(ClientCommand::InviteGroupMembers {
        chat: mod_group,
        user_ids: vec![504],
    });
    app.client.tick();
    assert!(lock(&invite_rpcs).is_empty());

    for protected_uid in [501, 5, 503] {
        app.client.dispatch(ClientCommand::RemoveGroupMember {
            chat: mod_group,
            user_id: protected_uid,
            revoke_history: false,
        });
        app.client.tick();
        assert!(app.client.snapshot_ref().member_actions.error.is_some());
        assert!(
            lock(&remove_rpcs).is_empty(),
            "protected user {protected_uid} must not trigger EditBanned"
        );
    }

    app.client.dispatch(ClientCommand::RemoveGroupMember {
        chat: mod_group,
        user_id: 502,
        revoke_history: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().member_actions.busy));
    assert_eq!(*lock(&remove_rpcs), vec![502]);

    // 3. Stale search reply & error from older queries are ignored:
    //    (a) "old_ok" returns [504] while "pending_new" stays in flight -> must NOT populate [504] or clear loading.
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: mod_group,
        filter: MemberSearchFilter::AllMembers,
        query: "old_ok".into(),
    });
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: mod_group,
        filter: MemberSearchFilter::AllMembers,
        query: "pending_new".into(),
    });
    for _ in 0..8 {
        app.client.tick();
    }
    {
        let s = &app.client.snapshot_ref().member_actions;
        assert_eq!(s.query, "pending_new");
        assert!(s.loading);
        assert!(!s.loaded);
        assert!(s.members.is_empty());
        assert!(s.error.is_none());
    }

    //    (b) "old_err" returns an RPC error while "pending_new" stays in flight -> must NOT clobber error/loading.
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: mod_group,
        filter: MemberSearchFilter::AllMembers,
        query: "old_err".into(),
    });
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: mod_group,
        filter: MemberSearchFilter::AllMembers,
        query: "pending_new".into(),
    });
    for _ in 0..8 {
        app.client.tick();
    }
    {
        let s = &app.client.snapshot_ref().member_actions;
        assert_eq!(s.query, "pending_new");
        assert!(s.loading);
        assert!(s.error.is_none());
    }

    //    (c) Identical query string re-issued ("same_race" seq1 returns [504], seq2 stays pending) -> seq guard ignores seq1!
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: mod_group,
        filter: MemberSearchFilter::AllMembers,
        query: "same_race".into(),
    });
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: mod_group,
        filter: MemberSearchFilter::AllMembers,
        query: "same_race".into(),
    });
    for _ in 0..8 {
        app.client.tick();
    }
    {
        let s = &app.client.snapshot_ref().member_actions;
        assert_eq!(s.query, "same_race");
        assert!(s.loading);
        assert!(!s.loaded);
        assert!(s.members.is_empty());
    }

    //    (d) "old_ok" followed by "fresh" -> final state has ONLY "fresh" results (Bob 502, not Dave 504).
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: mod_group,
        filter: MemberSearchFilter::AllMembers,
        query: "old_ok".into(),
    });
    app.client.dispatch(ClientCommand::SearchGroupMembers {
        chat: mod_group,
        filter: MemberSearchFilter::AllMembers,
        query: "fresh".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().member_actions.loaded));
    {
        let s = &app.client.snapshot_ref().member_actions;
        assert_eq!(s.query, "fresh");
        assert_eq!(s.members.len(), 1);
        assert_eq!(s.members[0].user_id, 502);
    }
}
