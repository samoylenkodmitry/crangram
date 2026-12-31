//! Group and channel identity, public username, history visibility, signatures,
//! content protection, and basic-group migration (`G03`) through public client commands.

pub(crate) mod linked_profile;
mod links;

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, DiscussionAction, DiscussionTarget, EditableChatKind,
    UsernameCheckState, validate_public_username,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            channels::{
                CheckUsername, EditTitle, GetFullChannel, TogglePreHistoryHidden, ToggleSignatures,
                UpdateUsername,
            },
            messages::{
                EditChatAbout, EditChatTitle, GetDialogs, GetDiscussionMessage, GetFullChat,
                GetHistory, GetReplies, MigrateChat, ToggleNoForwards,
            },
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_channel(
    id: i64,
    access_hash: i64,
    title: &str,
    broadcast: bool,
    megagroup: bool,
    username: Option<&str>,
) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: true,
        left: false,
        broadcast,
        verified: false,
        megagroup,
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
        participants_count: Some(12),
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
        participants_count: 5,
        date: 1_700_000_000,
        version: 1,
        migrated_to: None,
        admin_rights: None,
        default_banned_rights: None,
    }))
}

fn empty_updates_bytes() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date: 1_700_000_500,
        seq: 1,
    }))
    .to_bytes()
}

fn sample_channel_full_reply(
    id: i64,
    access_hash: i64,
    title: &str,
    about: &str,
    broadcast: bool,
    megagroup: bool,
    hidden_prehistory: bool,
) -> Vec<u8> {
    types::messages::ChatFull {
        full_chat: enums::ChatFull::ChannelFull(Box::new(types::ChannelFull {
            can_view_participants: true,
            can_set_username: true,
            can_set_stickers: false,
            hidden_prehistory,
            can_set_location: false,
            has_scheduled: false,
            can_view_stats: false,
            blocked: false,
            can_delete_channel: true,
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
            id,
            about: about.into(),
            participants_count: Some(12),
            admins_count: Some(1),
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
            slowmode_seconds: None,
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
        chats: vec![sample_channel(
            id,
            access_hash,
            title,
            broadcast,
            megagroup,
            Some("old_handle"),
        )],
        users: vec![],
    }
    .to_bytes()
}

fn sample_basic_chat_full_reply(id: i64, title: &str, about: &str) -> Vec<u8> {
    types::messages::ChatFull {
        full_chat: enums::ChatFull::ChatFull(Box::new(types::ChatFull {
            can_set_username: false,
            has_scheduled: false,
            translations_disabled: false,
            has_welcome_messages: false,
            id,
            about: about.into(),
            participants: enums::ChatParticipants::ChatParticipants(types::ChatParticipants {
                chat_id: id,
                participants: vec![],
                version: 1,
            }),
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
        chats: vec![sample_basic_chat(id, title)],
        users: vec![],
    }
    .to_bytes()
}

#[test]
fn chat_settings_identity_username_toggles_and_basic_group_migration() {
    assert!(validate_public_username("ab").is_err());
    assert!(validate_public_username("1invalid").is_err());
    assert!(validate_public_username("bad__name").is_err());
    assert_eq!(
        validate_public_username("@Valid_Name9"),
        Ok("Valid_Name9".into())
    );
    assert_eq!(validate_public_username("   "), Ok(String::new()));

    let titles = Arc::new(Mutex::new(Vec::<String>::new()));
    let abouts = Arc::new(Mutex::new(Vec::<String>::new()));
    let usernames = Arc::new(Mutex::new(Vec::<String>::new()));
    let prehistory = Arc::new(Mutex::new(Vec::<bool>::new()));
    let signatures = Arc::new(Mutex::new(Vec::<(bool, bool)>::new()));
    let noforwards = Arc::new(Mutex::new(Vec::<bool>::new()));
    let migrated_chats = Arc::new(Mutex::new(Vec::<i64>::new()));
    let corrupt_next_title = Arc::new(Mutex::new(true));

    let titles_dc = Arc::clone(&titles);
    let abouts_dc = Arc::clone(&abouts);
    let usernames_dc = Arc::clone(&usernames);
    let prehistory_dc = Arc::clone(&prehistory);
    let signatures_dc = Arc::clone(&signatures);
    let noforwards_dc = Arc::clone(&noforwards);
    let migrated_dc = Arc::clone(&migrated_chats);
    let corrupt_dc = Arc::clone(&corrupt_next_title);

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
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 701 }),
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
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 702 }),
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
                            peer: enums::Peer::Chat(types::PeerChat { chat_id: 703 }),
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
                        sample_channel(
                            701,
                            70_100,
                            "Rust Supergroup",
                            false,
                            true,
                            Some("old_handle"),
                        ),
                        sample_channel(702, 70_200, "News Channel", true, false, Some("news_old")),
                        sample_basic_chat(703, "Legacy Basic Group"),
                    ],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = GetFullChannel::from_bytes(data)
            && let enums::InputChannel::InputChannel(ch) = req.channel
        {
            if ch.channel_id == 701 {
                return Reply::Result(sample_channel_full_reply(
                    701,
                    70_100,
                    "Rust Supergroup",
                    "Initial bio",
                    false,
                    true,
                    false,
                ));
            }
            if ch.channel_id == 702 {
                return Reply::Result(sample_channel_full_reply(
                    702,
                    70_200,
                    "News Channel",
                    "Channel bio",
                    true,
                    false,
                    false,
                ));
            }
        }
        if let Ok(req) = GetFullChat::from_bytes(data) {
            return Reply::Result(sample_basic_chat_full_reply(
                req.chat_id,
                "Legacy Basic Group",
                "Basic bio",
            ));
        }
        if let Ok(req) = EditTitle::from_bytes(data) {
            lock(&titles_dc).push(req.title);
            let mut corrupt = lock(&corrupt_dc);
            if *corrupt {
                *corrupt = false;
                return Reply::Result(vec![0xde, 0xad, 0xbe, 0xef]);
            }
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = EditChatTitle::from_bytes(data) {
            lock(&titles_dc).push(req.title);
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = EditChatAbout::from_bytes(data) {
            lock(&abouts_dc).push(req.about);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = CheckUsername::from_bytes(data) {
            return Reply::Result((req.username == "cranpose_dev").to_bytes());
        }
        if let Ok(req) = UpdateUsername::from_bytes(data) {
            lock(&usernames_dc).push(req.username);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = TogglePreHistoryHidden::from_bytes(data) {
            lock(&prehistory_dc).push(req.enabled);
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = ToggleSignatures::from_bytes(data) {
            lock(&signatures_dc).push((req.signatures_enabled, req.profiles_enabled));
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = ToggleNoForwards::from_bytes(data) {
            lock(&noforwards_dc).push(req.enabled);
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = MigrateChat::from_bytes(data) {
            lock(&migrated_dc).push(req.chat_id);
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![sample_channel(
                        9_703,
                        97_030,
                        "Legacy Basic Group",
                        false,
                        true,
                        None,
                    )],
                    date: 1_700_000_999,
                    seq: 2,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 3));

    // 1. Open supergroup settings and guard against writes before load finishes.
    let supergroup = ChatId::Channel(701);
    app.client.dispatch(ClientCommand::UpdateChatIdentity {
        chat: supergroup,
        title: "Premature".into(),
        about: "Bio".into(),
    });
    app.client.tick();
    assert!(lock(&titles).is_empty());

    app.client
        .dispatch(ClientCommand::OpenChatSettings(supergroup));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().chat_settings.loaded));
    assert_eq!(
        app.client.snapshot_ref().chat_settings.kind,
        EditableChatKind::Supergroup
    );
    assert_eq!(app.client.snapshot_ref().chat_settings.about, "Initial bio");

    // 2. First title update gets undecodable Updates -> reports error and preserves original title.
    app.client.dispatch(ClientCommand::UpdateChatIdentity {
        chat: supergroup,
        title: "Cranpose Rust".into(),
        about: "Updated bio".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().chat_settings.busy));
    assert_eq!(
        app.client.snapshot_ref().chat_settings.title,
        "Rust Supergroup"
    );
    assert_eq!(app.client.snapshot_ref().chat_settings.about, "Updated bio");
    assert!(app.client.snapshot_ref().chat_settings.error.is_some());

    // 3. Second title update succeeds -> updates title cleanly.
    app.client.dispatch(ClientCommand::UpdateChatIdentity {
        chat: supergroup,
        title: "Cranpose Rust".into(),
        about: "Updated bio".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && s.title == "Cranpose Rust"
    }));

    // 4. Username check (taken vs available), update, and clear to private.
    app.client.dispatch(ClientCommand::CheckChatUsername {
        chat: supergroup,
        username: "taken_name".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| matches!(
        c.snapshot_ref().chat_settings.username_check,
        UsernameCheckState::Unavailable { .. }
    )));

    app.client.dispatch(ClientCommand::CheckChatUsername {
        chat: supergroup,
        username: "@cranpose_dev".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| matches!(
        &c.snapshot_ref().chat_settings.username_check,
        UsernameCheckState::Available(u) if u == "cranpose_dev"
    )));

    app.client.dispatch(ClientCommand::UpdateChatUsername {
        chat: supergroup,
        username: "@cranpose_dev".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && s.username.as_deref() == Some("cranpose_dev")
    }));

    // 5. Supergroup pre-join history visibility + content protection toggles.
    app.client.dispatch(ClientCommand::SetPreHistoryHidden {
        chat: supergroup,
        hidden: true,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && s.pre_history_hidden
    }));
    app.client.dispatch(ClientCommand::SetContentProtection {
        chat: supergroup,
        protected: true,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && s.no_forwards
    }));
    assert_eq!(*lock(&prehistory), vec![true]);
    assert_eq!(*lock(&noforwards), vec![true]);

    // 6. Broadcast channel signatures + author profiles toggle.
    let channel = ChatId::Channel(702);
    app.client
        .dispatch(ClientCommand::OpenChatSettings(channel));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        s.loaded && s.chat == Some(channel)
    }));
    app.client.dispatch(ClientCommand::SetChannelSignatures {
        chat: channel,
        signatures_enabled: true,
        profiles_enabled: true,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && s.signatures_enabled && s.signature_profiles_enabled
    }));
    assert_eq!(*lock(&signatures), vec![(true, true)]);

    // 7. Basic group migration to supergroup updates chat_settings.chat & active_chat.
    let basic = ChatId::Group(703);
    app.client.dispatch(ClientCommand::OpenChat(Some(basic)));
    app.client.dispatch(ClientCommand::OpenChatSettings(basic));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        s.loaded && s.chat == Some(basic) && s.can_migrate
    }));
    app.client
        .dispatch(ClientCommand::MigrateGroupToSupergroup { chat: basic });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && s.migrated_to == Some(ChatId::Channel(9_703))
    }));
    assert_eq!(
        app.client.snapshot_ref().chat_settings.kind,
        EditableChatKind::Supergroup
    );
    assert_eq!(
        app.client.snapshot_ref().active_chat,
        Some(ChatId::Channel(9_703))
    );
    assert_eq!(*lock(&migrated_chats), vec![703]);
}

#[test]
fn chat_settings_readonly_group_blocks_mutations_and_busy_guards_duplicate_writes() {
    let readonly_channel = |id: i64, access_hash: i64, title: &str| {
        enums::Chat::Channel(Box::new(types::Channel {
            creator: false,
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
            username: Some("readonly_sg".into()),
            photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
            date: 1_700_000_000,
            restriction_reason: None,
            admin_rights: None,
            banned_rights: None,
            default_banned_rights: None,
            participants_count: Some(20),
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
    };

    let mutation_count = Arc::new(Mutex::new(0usize));
    let mut_dc = Arc::clone(&mutation_count);
    let ro_chat_dc = readonly_channel(801, 80_100, "Readonly Group");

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
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 801 }),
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
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 802 }),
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
                        ro_chat_dc.clone(),
                        sample_channel(802, 80_200, "Editable Group", false, true, None),
                    ],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = GetFullChannel::from_bytes(data)
            && let enums::InputChannel::InputChannel(ch) = req.channel
        {
            if ch.channel_id == 801 {
                let mut reply_full =
                    types::messages::ChatFull::from_bytes(&sample_channel_full_reply(
                        801,
                        80_100,
                        "Readonly Group",
                        "Readonly bio",
                        false,
                        true,
                        false,
                    ))
                    .unwrap();
                if let enums::ChatFull::ChannelFull(full) = &mut reply_full.full_chat {
                    full.can_set_username = false;
                }
                reply_full.chats = vec![ro_chat_dc.clone()];
                return Reply::Result(reply_full.to_bytes());
            }
            if ch.channel_id == 802 {
                return Reply::Result(sample_channel_full_reply(
                    802,
                    80_200,
                    "Editable Group",
                    "Editable bio",
                    false,
                    true,
                    false,
                ));
            }
        }
        if EditTitle::from_bytes(data).is_ok()
            || EditChatAbout::from_bytes(data).is_ok()
            || CheckUsername::from_bytes(data).is_ok()
            || UpdateUsername::from_bytes(data).is_ok()
            || TogglePreHistoryHidden::from_bytes(data).is_ok()
            || ToggleNoForwards::from_bytes(data).is_ok()
        {
            *lock(&mut_dc) += 1;
            // Intentionally leave unanswered to verify duplicate-write busy guard on editable chat.
            return Reply::Silence;
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));

    // Unknown record must NOT assume edit rights.
    let unknown = ChatId::Group(999);
    app.client
        .dispatch(ClientCommand::OpenChatSettings(unknown));
    app.client.tick();
    assert!(!app.client.snapshot_ref().chat_settings.can_change_info);
    assert!(!app.client.snapshot_ref().chat_settings.can_migrate);

    // Read-only supergroup rejects every mutation locally with zero RPCs.
    let ro = ChatId::Channel(801);
    app.client.dispatch(ClientCommand::OpenChatSettings(ro));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        s.loaded && s.chat == Some(ro)
    }));
    assert!(!app.client.snapshot_ref().chat_settings.can_change_info);
    assert!(!app.client.snapshot_ref().chat_settings.can_set_username);

    app.client.dispatch(ClientCommand::UpdateChatIdentity {
        chat: ro,
        title: "Hack".into(),
        about: "Bio".into(),
    });
    app.client.dispatch(ClientCommand::CheckChatUsername {
        chat: ro,
        username: "new_name".into(),
    });
    app.client.dispatch(ClientCommand::UpdateChatUsername {
        chat: ro,
        username: "new_name".into(),
    });
    app.client.dispatch(ClientCommand::SetPreHistoryHidden {
        chat: ro,
        hidden: true,
    });
    app.client.dispatch(ClientCommand::SetContentProtection {
        chat: ro,
        protected: true,
    });
    for _ in 0..4 {
        app.client.tick();
    }
    assert_eq!(*lock(&mutation_count), 0);
    assert!(app.client.snapshot_ref().chat_settings.error.is_some());

    // Editable supergroup: duplicate writes while a mutation is in flight are rejected locally.
    let editable = ChatId::Channel(802);
    app.client
        .dispatch(ClientCommand::OpenChatSettings(editable));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        s.loaded && s.chat == Some(editable) && s.can_change_info
    }));

    app.client.dispatch(ClientCommand::UpdateChatIdentity {
        chat: editable,
        title: "First Save".into(),
        about: "Editable bio".into(),
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().chat_settings.busy);
    assert_eq!(*lock(&mutation_count), 1);

    app.client.dispatch(ClientCommand::UpdateChatIdentity {
        chat: editable,
        title: "Duplicate Save".into(),
        about: "Editable bio".into(),
    });
    app.client.dispatch(ClientCommand::SetContentProtection {
        chat: editable,
        protected: true,
    });
    for _ in 0..3 {
        app.client.tick();
    }
    assert_eq!(
        *lock(&mutation_count),
        1,
        "busy guard must prevent duplicate writes while first mutation is in flight"
    );
    assert!(app.client.snapshot_ref().chat_settings.busy);
    assert!(app.client.snapshot_ref().chat_settings.error.is_some());
}

#[test]
fn chat_settings_toggle_protection_updates_loaded_messages_and_preserves_per_message_noforwards() {
    let make_msg = |id: i32, text: &str, noforwards: bool| {
        enums::Message::Message(Box::new(types::Message {
            out: false,
            mentioned: false,
            media_unread: false,
            silent: false,
            post: false,
            from_scheduled: false,
            legacy: false,
            edit_hide: false,
            pinned: false,
            noforwards,
            invert_media: false,
            offline: false,
            video_processing_pending: false,
            paid_suggested_post_stars: false,
            paid_suggested_post_ton: false,
            id,
            from_id: None,
            from_boosts_applied: None,
            from_rank: None,
            peer_id: enums::Peer::Channel(types::PeerChannel { channel_id: 710 }),
            saved_peer_id: None,
            fwd_from: None,
            via_bot_id: None,
            via_business_bot_id: None,
            reply_to: None,
            date: 1_700_000_000 + id,
            message: text.into(),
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
    };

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
                        peer: enums::Peer::Channel(types::PeerChannel { channel_id: 710 }),
                        top_message: 11,
                        read_inbox_max_id: 11,
                        read_outbox_max_id: 11,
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
                    chats: vec![sample_channel(
                        710,
                        71_000,
                        "Protected Test SG",
                        false,
                        true,
                        None,
                    )],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if GetHistory::from_bytes(data).is_ok() {
            return Reply::Result(
                enums::messages::Messages::ChannelMessages(Box::new(
                    types::messages::ChannelMessages {
                        inexact: false,
                        pts: 1,
                        count: 2,
                        offset_id_offset: None,
                        messages: vec![
                            make_msg(10, "Ordinary message", false),
                            make_msg(11, "Individually restricted", true),
                        ],
                        topics: vec![],
                        chats: vec![sample_channel(
                            710,
                            71_000,
                            "Protected Test SG",
                            false,
                            true,
                            None,
                        )],
                        users: vec![],
                    },
                ))
                .to_bytes(),
            );
        }
        if GetFullChannel::from_bytes(data).is_ok() {
            return Reply::Result(sample_channel_full_reply(
                710,
                71_000,
                "Protected Test SG",
                "Bio",
                false,
                true,
                false,
            ));
        }
        if ToggleNoForwards::from_bytes(data).is_ok() {
            return Reply::Result(empty_updates_bytes());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    let chat = ChatId::Channel(710);
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));

    let msg_protected = |c: &crangram_client::TelegramClient, id: i64| -> bool {
        c.snapshot_ref()
            .active_messages
            .iter()
            .find(|m| m.id == id)
            .expect("message present")
            .protected
    };
    assert!(!msg_protected(&app.client, 10));
    assert!(msg_protected(&app.client, 11));

    app.client.dispatch(ClientCommand::OpenChatSettings(chat));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().chat_settings.loaded));

    // Enable chat protection -> already-loaded ordinary message becomes protected too.
    app.client.dispatch(ClientCommand::SetContentProtection {
        chat,
        protected: true,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && s.no_forwards
    }));
    assert!(msg_protected(&app.client, 10));
    assert!(msg_protected(&app.client, 11));

    // Disable chat protection -> ordinary message unprotects, individually restricted message stays protected!
    app.client.dispatch(ClientCommand::SetContentProtection {
        chat,
        protected: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && !s.no_forwards
    }));
    assert!(!msg_protected(&app.client, 10));
    assert!(msg_protected(&app.client, 11));
}

#[test]
fn chat_settings_toggle_protection_updates_open_discussion_rows_and_root_by_peer_id() {
    let channel_id = 720i64;
    let group_id = 721i64;
    let channel_rec = sample_channel(channel_id, 72_000, "News Channel", true, false, None);
    let group_rec = sample_channel(group_id, 72_100, "News Discussion", false, true, None);

    let make_msg = move |peer_id: i64,
                         id: i32,
                         text: &str,
                         noforwards: bool,
                         replies: Option<types::MessageReplies>| {
        enums::Message::Message(Box::new(types::Message {
            out: false,
            mentioned: false,
            media_unread: false,
            silent: false,
            post: peer_id == channel_id,
            from_scheduled: false,
            legacy: false,
            edit_hide: false,
            pinned: false,
            noforwards,
            invert_media: false,
            offline: false,
            video_processing_pending: false,
            paid_suggested_post_stars: false,
            paid_suggested_post_ton: false,
            id,
            from_id: None,
            from_boosts_applied: None,
            from_rank: None,
            peer_id: enums::Peer::Channel(types::PeerChannel {
                channel_id: peer_id,
            }),
            saved_peer_id: None,
            fwd_from: None,
            via_bot_id: None,
            via_business_bot_id: None,
            reply_to: None,
            date: 1_700_000_000 + id,
            message: text.into(),
            media: None,
            reply_markup: None,
            entities: None,
            views: None,
            forwards: None,
            replies,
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
            rich_message: None,
            guestchat_via_from: None,
        }))
    };

    let ch_copy = channel_rec;
    let gr_copy = group_rec;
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
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id }),
                            top_message: 11,
                            read_inbox_max_id: 11,
                            read_outbox_max_id: 11,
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
                            peer: enums::Peer::Channel(types::PeerChannel {
                                channel_id: group_id,
                            }),
                            top_message: 101,
                            read_inbox_max_id: 101,
                            read_outbox_max_id: 101,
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
                    chats: vec![ch_copy.clone(), gr_copy.clone()],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }

        if GetHistory::from_bytes(data).is_ok() {
            let replies_info = types::MessageReplies {
                comments: true,
                channel_id: Some(group_id),
                replies: 2,
                replies_pts: 1,
                recent_repliers: None,
                max_id: None,
                read_max_id: None,
            };
            return Reply::Result(
                enums::messages::Messages::ChannelMessages(Box::new(
                    types::messages::ChannelMessages {
                        inexact: false,
                        pts: 1,
                        count: 2,
                        offset_id_offset: None,
                        messages: vec![
                            make_msg(channel_id, 10, "Channel post", false, Some(replies_info)),
                            make_msg(channel_id, 11, "Private post", true, None),
                        ],
                        topics: vec![],
                        chats: vec![ch_copy.clone(), gr_copy.clone()],
                        users: vec![],
                    },
                ))
                .to_bytes(),
            );
        }

        if GetDiscussionMessage::from_bytes(data).is_ok() {
            return Reply::Result(
                types::messages::DiscussionMessage {
                    messages: vec![make_msg(group_id, 50, "Forwarded root", false, None)],
                    max_id: Some(101),
                    read_inbox_max_id: Some(101),
                    read_outbox_max_id: Some(101),
                    unread_count: 0,
                    chats: vec![ch_copy.clone(), gr_copy.clone()],
                    users: vec![],
                }
                .to_bytes(),
            );
        }

        if GetReplies::from_bytes(data).is_ok() {
            return Reply::Result(
                enums::messages::Messages::ChannelMessages(Box::new(
                    types::messages::ChannelMessages {
                        inexact: false,
                        pts: 1,
                        count: 2,
                        offset_id_offset: None,
                        messages: vec![
                            make_msg(group_id, 100, "Ordinary comment", false, None),
                            make_msg(group_id, 101, "Restricted comment", true, None),
                        ],
                        topics: vec![],
                        chats: vec![ch_copy.clone(), gr_copy.clone()],
                        users: vec![],
                    },
                ))
                .to_bytes(),
            );
        }

        if let Ok(req) = GetFullChannel::from_bytes(data) {
            let cid = match req.channel {
                enums::InputChannel::InputChannel(ic) => ic.channel_id,
                _ => channel_id,
            };
            let chat_obj = if cid == channel_id {
                ch_copy.clone()
            } else {
                gr_copy.clone()
            };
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
                        id: cid,
                        about: String::new(),
                        participants_count: Some(10),
                        admins_count: None,
                        kicked_count: None,
                        banned_count: None,
                        online_count: None,
                        read_inbox_max_id: 0,
                        read_outbox_max_id: 0,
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
                        linked_chat_id: (cid == channel_id).then_some(group_id),
                        location: None,
                        slowmode_seconds: None,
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
                        send_paid_messages_stars: None,
                        main_tab: None,
                        guard_bot_id: None,
                        share_theme: None,
                        stargifts_count: None,
                    })),
                    chats: vec![chat_obj],
                    users: vec![],
                }
                .to_bytes(),
            );
        }

        if ToggleNoForwards::from_bytes(data).is_ok() {
            return Reply::Result(empty_updates_bytes());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
    let channel = ChatId::Channel(channel_id);
    let group = ChatId::Channel(group_id);

    // 1. Load channel posts and open the discussion for post 10.
    app.client.dispatch(ClientCommand::OpenChat(Some(channel)));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));

    let target = DiscussionTarget {
        channel_id,
        post_id: Some(10),
    };
    app.client
        .dispatch(ClientCommand::Discussion(target, DiscussionAction::Open));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .discussion
            .as_ref()
            .is_some_and(|d| d.messages.len() == 2 && !d.root_messages.is_empty())
    }));

    let comment_protected = |c: &crangram_client::TelegramClient, id: i64| -> bool {
        c.snapshot_ref()
            .discussion
            .as_ref()
            .expect("discussion open")
            .messages
            .iter()
            .find(|m| m.id == id)
            .expect("comment present")
            .protected
    };
    let root_protected = |c: &crangram_client::TelegramClient| -> bool {
        c.snapshot_ref()
            .discussion
            .as_ref()
            .expect("discussion open")
            .root_messages
            .iter()
            .find(|m| m.id == 10)
            .expect("root present")
            .protected
    };

    assert!(!root_protected(&app.client));
    assert!(!comment_protected(&app.client, 100));
    assert!(comment_protected(&app.client, 101));

    // 2. Toggle protection ON for the linked discussion group -> comments protect, channel-owned root stays unprotected.
    app.client.dispatch(ClientCommand::OpenChatSettings(group));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        s.chat == Some(group) && s.loaded
    }));
    app.client.dispatch(ClientCommand::SetContentProtection {
        chat: group,
        protected: true,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && s.no_forwards
    }));
    assert!(comment_protected(&app.client, 100));
    assert!(comment_protected(&app.client, 101));
    assert!(!root_protected(&app.client));

    // 3. Toggle protection OFF for the discussion group -> ordinary comment unprotects, individually restricted stays protected!
    app.client.dispatch(ClientCommand::SetContentProtection {
        chat: group,
        protected: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && !s.no_forwards
    }));
    assert!(!comment_protected(&app.client, 100));
    assert!(comment_protected(&app.client, 101));

    // 4. Toggle protection ON then OFF for the channel -> open discussion root updates under channel peer ID without affecting group comments!
    app.client
        .dispatch(ClientCommand::OpenChatSettings(channel));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        s.chat == Some(channel) && s.loaded
    }));
    app.client.dispatch(ClientCommand::SetContentProtection {
        chat: channel,
        protected: true,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && s.no_forwards
    }));
    assert!(root_protected(&app.client));
    assert!(!comment_protected(&app.client, 100));
    assert!(comment_protected(&app.client, 101));

    app.client.dispatch(ClientCommand::SetContentProtection {
        chat: channel,
        protected: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().chat_settings;
        !s.busy && !s.no_forwards
    }));
    assert!(!root_protected(&app.client));
    assert!(comment_protected(&app.client, 101));
}
