//! Notification category defaults (private chats, groups, channels, stories),
//! per-chat notification overrides, exceptions, reset-all, and late-reply isolation (`C09`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, NotifyCategory, NotifyMutePreset, NotifySettingsPatch, NotifySound,
    NotifyTarget,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            account::{
                GetNotifyExceptions, GetNotifySettings, ResetNotifySettings, UpdateNotifySettings,
            },
            messages::GetDialogs,
        },
        types,
    },
};
use cranpose_services::unix_time_secs;

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, access_hash: i64, first: &str) -> enums::User {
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

fn sample_dialog(user_id: i64) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: enums::Peer::User(types::PeerUser { user_id }),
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
}

#[test]
fn category_defaults_guard_unloaded_preserve_untouched_fields_and_support_exceptions_and_reset() {
    let sent_updates = Arc::new(Mutex::new(
        Vec::<(String, types::InputPeerNotifySettings)>::new(),
    ));
    let reset_count = Arc::new(Mutex::new(0u32));
    let decline_first_update = Arc::new(Mutex::new(true));

    let upd_dc = Arc::clone(&sent_updates);
    let rst_dc = Arc::clone(&reset_count);
    let dec_dc = Arc::clone(&decline_first_update);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![sample_dialog(701), sample_dialog(702)],
                    messages: vec![],
                    topics: None,
                    chats: vec![],
                    users: vec![
                        sample_user(701, 70_100, "Alice"),
                        sample_user(702, 70_200, "Bob"),
                    ],
                }))
                .to_bytes(),
            );
        }

        if let Ok(req) = GetNotifySettings::from_bytes(data) {
            let reply = match req.peer {
                enums::InputNotifyPeer::InputNotifyUsers(_) => types::PeerNotifySettings {
                    show_previews: Some(true),
                    silent: Some(false),
                    mute_until: Some(0),
                    ios_sound: None,
                    android_sound: None,
                    other_sound: Some(enums::NotificationSound::Ringtone(
                        types::NotificationSoundRingtone { id: 888 },
                    )),
                    stories_muted: Some(false),
                    stories_hide_sender: Some(true),
                    stories_ios_sound: None,
                    stories_android_sound: None,
                    stories_other_sound: Some(enums::NotificationSound::Local(
                        types::NotificationSoundLocal {
                            title: "Chime".into(),
                            data: "chime.ogg".into(),
                        },
                    )),
                },
                enums::InputNotifyPeer::InputNotifyChats(_) => types::PeerNotifySettings {
                    show_previews: Some(false),
                    silent: Some(true),
                    mute_until: Some(i32::MAX),
                    ios_sound: None,
                    android_sound: None,
                    other_sound: Some(enums::NotificationSound::None(types::NotificationSoundNone)),
                    stories_muted: Some(true),
                    stories_hide_sender: Some(false),
                    stories_ios_sound: None,
                    stories_android_sound: None,
                    stories_other_sound: None,
                },
                enums::InputNotifyPeer::InputNotifyBroadcasts(_) => types::PeerNotifySettings {
                    show_previews: Some(true),
                    silent: Some(false),
                    mute_until: Some(0),
                    ios_sound: None,
                    android_sound: None,
                    other_sound: Some(enums::NotificationSound::Default(
                        types::NotificationSoundDefault,
                    )),
                    stories_muted: Some(false),
                    stories_hide_sender: Some(false),
                    stories_ios_sound: None,
                    stories_android_sound: None,
                    stories_other_sound: None,
                },
                enums::InputNotifyPeer::InputNotifyPeer(p) => {
                    if let enums::InputPeer::User(u) = p.peer
                        && u.user_id == 702
                    {
                        return Reply::Silence;
                    }
                    types::PeerNotifySettings {
                        show_previews: Some(true),
                        silent: Some(false),
                        mute_until: Some(0),
                        ios_sound: None,
                        android_sound: None,
                        other_sound: Some(enums::NotificationSound::Ringtone(
                            types::NotificationSoundRingtone { id: 999 },
                        )),
                        stories_muted: Some(false),
                        stories_hide_sender: Some(false),
                        stories_ios_sound: None,
                        stories_android_sound: None,
                        stories_other_sound: None,
                    }
                }
                _ => return Reply::Silence,
            };
            return Reply::Result(reply.to_bytes());
        }

        if let Ok(req) = UpdateNotifySettings::from_bytes(data) {
            let label = match req.peer {
                enums::InputNotifyPeer::InputNotifyUsers(_) => "users".to_owned(),
                enums::InputNotifyPeer::InputNotifyChats(_) => "chats".to_owned(),
                enums::InputNotifyPeer::InputNotifyBroadcasts(_) => "broadcasts".to_owned(),
                enums::InputNotifyPeer::InputNotifyPeer(p) => format!("{:?}", p.peer),
                _ => "other".to_owned(),
            };
            lock(&upd_dc).push((label, req.settings));
            let mut dec = lock(&dec_dc);
            if *dec {
                *dec = false;
                return Reply::Result(false.to_bytes());
            }
            return Reply::Result(true.to_bytes());
        }

        if GetNotifyExceptions::from_bytes(data).is_ok() {
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::NotifySettings(types::UpdateNotifySettings {
                        peer: enums::NotifyPeer::NotifyPeer(types::NotifyPeer {
                            peer: enums::Peer::User(types::PeerUser { user_id: 701 }),
                        }),
                        notify_settings: types::PeerNotifySettings {
                            show_previews: Some(false),
                            silent: Some(true),
                            mute_until: Some(i32::MAX),
                            ios_sound: None,
                            android_sound: None,
                            other_sound: Some(enums::NotificationSound::None(
                                types::NotificationSoundNone,
                            )),
                            stories_muted: Some(true),
                            stories_hide_sender: Some(true),
                            stories_ios_sound: None,
                            stories_android_sound: None,
                            stories_other_sound: None,
                        },
                    })],
                    users: vec![sample_user(701, 70_100, "Alice")],
                    chats: vec![],
                    date: 1_700_000_500,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }

        if ResetNotifySettings::from_bytes(data).is_ok() {
            *lock(&rst_dc) += 1;
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));

    // 1. Pre-load update must fail locally with zero RPCs.
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Category(NotifyCategory::Users),
        patch: NotifySettingsPatch {
            show_previews: Some(false),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().notify_settings.error.is_some());
    assert!(lock(&sent_updates).is_empty());

    // 2. Load all three category defaults.
    app.client.dispatch(ClientCommand::LoadAllNotifyCategories);
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().notify_settings;
        s.users.loaded && s.chats.loaded && s.broadcasts.loaded
    }));
    {
        let s = &app.client.snapshot_ref().notify_settings;
        assert_eq!(s.users.config.sound, NotifySound::Ringtone(888));
        assert!(s.users.config.stories_hide_sender);
        assert_eq!(
            s.users.config.stories_sound,
            NotifySound::Local {
                title: "Chime".into(),
                data: "chime.ogg".into()
            }
        );
        assert!(s.chats.config.silent);
        assert_eq!(s.chats.config.mute_until, i32::MAX);
    }

    // 3. Declined (boolFalse) update must NOT mutate local state.
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Category(NotifyCategory::Users),
        patch: NotifySettingsPatch {
            show_previews: Some(false),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.users.busy));
    assert!(app.client.snapshot_ref().notify_settings.error.is_some());
    assert!(
        app.client
            .snapshot_ref()
            .notify_settings
            .users
            .config
            .show_previews
    );

    // 4. Confirmed update + duplicate busy write: only one RPC sent, AND untouched ringtone/story fields preserved!
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Category(NotifyCategory::Users),
        patch: NotifySettingsPatch {
            show_previews: Some(false),
            stories_muted: Some(true),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Category(NotifyCategory::Users),
        patch: NotifySettingsPatch {
            silent: Some(true),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.users.busy));
    {
        let sent = lock(&sent_updates);
        assert_eq!(
            sent.len(),
            2,
            "busy guard must block duplicate category write"
        );
        let (target, wire) = &sent[1];
        assert_eq!(target, "users");
        assert_eq!(wire.show_previews, Some(false));
        assert_eq!(wire.stories_muted, Some(true));
        assert_eq!(wire.stories_hide_sender, Some(true));
        assert_eq!(
            wire.sound,
            Some(enums::NotificationSound::Ringtone(
                types::NotificationSoundRingtone { id: 888 }
            ))
        );
        assert_eq!(
            wire.stories_sound,
            Some(enums::NotificationSound::Local(
                types::NotificationSoundLocal {
                    title: "Chime".into(),
                    data: "chime.ogg".into()
                }
            ))
        );
    }

    // 5. Per-chat settings: stale peer reply isolation (Alice replies while Bob stays in flight -> Bob stays loading).
    let alice = ChatId::User(701);
    let bob = ChatId::User(702);
    app.client
        .dispatch(ClientCommand::LoadPeerNotifySettings(alice));
    app.client
        .dispatch(ClientCommand::LoadPeerNotifySettings(bob));
    for _ in 0..8 {
        app.client.tick();
    }
    {
        let s = &app.client.snapshot_ref().notify_settings;
        assert_eq!(s.peer_target, Some(bob));
        assert!(s.peer.loading);
        assert!(!s.peer.loaded);
    }

    // Now load Alice cleanly and apply timed 8h mute -> updates dialog.muted and preserves ringtone 999!
    app.client
        .dispatch(ClientCommand::LoadPeerNotifySettings(alice));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().notify_settings;
        s.peer_target == Some(alice) && s.peer.loaded
    }));
    let before = unix_time_secs() as i32;
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Peer(alice),
        patch: NotifySettingsPatch {
            mute_preset: Some(NotifyMutePreset::EightHours),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.peer.busy));
    assert!(
        app.client
            .snapshot_ref()
            .notify_settings
            .peer
            .config
            .mute_until
            >= before + 28_750
    );
    assert!(
        app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == alice)
            .unwrap()
            .muted
    );
    assert_eq!(
        app.client.snapshot_ref().notify_settings.peer.config.sound,
        NotifySound::Ringtone(999)
    );

    // 6. Load custom notification exceptions for Users.
    app.client
        .dispatch(ClientCommand::LoadNotifyExceptions(NotifyCategory::Users));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.exceptions_loading));
    assert_eq!(
        app.client.snapshot_ref().notify_settings.exceptions.len(),
        1
    );
    assert_eq!(
        app.client.snapshot_ref().notify_settings.exceptions[0].chat,
        alice
    );

    // 7. Reset all notifications clears exceptions and unmutes dialogs.
    app.client.dispatch(ClientCommand::ResetAllNotifySettings);
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.resetting));
    assert_eq!(*lock(&reset_count), 1);
    assert!(
        app.client
            .snapshot_ref()
            .notify_settings
            .exceptions
            .is_empty()
    );
    assert!(
        !app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == alice)
            .unwrap()
            .muted
    );
}
