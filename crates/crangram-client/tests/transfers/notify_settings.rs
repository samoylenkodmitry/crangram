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

    // Startup can load the category before the dialogs. A refresh must also guard writes.
    app.client
        .dispatch(ClientCommand::LoadNotifyCategory(NotifyCategory::Users));
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Category(NotifyCategory::Users),
        patch: NotifySettingsPatch {
            show_previews: Some(false),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    assert!(lock(&sent_updates).is_empty());

    // 2. Load all three category defaults.
    app.client.dispatch(ClientCommand::LoadAllNotifyCategories);
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().notify_settings;
        NotifyCategory::ALL.into_iter().all(|category| {
            let slot = s.category(category);
            slot.loaded && !slot.loading
        })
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
            .expect("dialog in the loaded list")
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

    app.client
        .dispatch(ClientCommand::ResetPeerNotifyException(alice));
    app.client.tick();
    let cleared = &app.client.snapshot_ref().notify_settings;
    assert_eq!(cleared.exception_reset_busy, None);
    assert_eq!(cleared.peer.config, cleared.users.config);
    assert!(cleared.exceptions.is_empty());
    let change_mute = ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Peer(alice),
        patch: NotifySettingsPatch {
            mute_preset: Some(NotifyMutePreset::OneHour),
            ..NotifySettingsPatch::default()
        },
    };
    app.client.dispatch(change_mute);
    app.client.tick();
    let changed = &app.client.snapshot_ref().notify_settings;
    assert!(changed.error.is_none());
    assert!(changed.peer.config.mute_until > unix_time_secs() as i32);
    assert_eq!(changed.peer.config.sound, changed.users.config.sound);
    {
        let sent = lock(&sent_updates);
        let (_, wire) = sent.last().expect("mute after clearing the exception");
        assert!(wire.mute_until.is_some_and(|value| value > 0));
        assert_eq!(wire.sound, None);
        assert_eq!(wire.show_previews, None);
        assert_eq!(wire.stories_muted, None);
    }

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
            .expect("dialog in the loaded list")
            .muted
    );
    // The current editor must accept a new patch without reopening it.
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Peer(alice),
        patch: NotifySettingsPatch {
            show_previews: Some(false),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    let prefs = &app.client.snapshot_ref().notify_settings;
    assert!(prefs.error.is_none());
    assert!(!prefs.peer.config.show_previews);
    assert_eq!(prefs.peer.config.mute_until, prefs.users.config.mute_until);
    let sent = lock(&sent_updates);
    let (_, wire) = sent.last().expect("preview after global reset");
    assert_eq!(wire.show_previews, Some(false));
    assert_eq!(wire.mute_until, None);
}

#[test]
fn live_settings_win_over_the_boolean_reply_to_an_older_edit() {
    let mut app = SignedIn::new(|data| {
        if GetNotifySettings::from_bytes(data).is_ok() {
            return Reply::Result(super::dialogs::settings(0).to_bytes());
        }
        if UpdateNotifySettings::from_bytes(data).is_ok() {
            let live = types::UpdateShort {
                update: enums::Update::NotifySettings(types::UpdateNotifySettings {
                    peer: enums::NotifyPeer::NotifyUsers(types::NotifyUsers),
                    notify_settings: super::dialogs::settings(i32::MAX),
                }),
                date: unix_time_secs() as i32,
            };
            return Reply::UpdateAndResult(live.to_bytes(), true.to_bytes());
        }
        Reply::Silence
    });
    app.client
        .dispatch(ClientCommand::LoadNotifyCategory(NotifyCategory::Users));
    app.client.tick();
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Category(NotifyCategory::Users),
        patch: NotifySettingsPatch {
            mute_preset: Some(NotifyMutePreset::OneHour),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    let slot = &app.client.snapshot_ref().notify_settings.users;
    assert_eq!(slot.config.mute_until, i32::MAX);
    assert!(!slot.busy);
}

#[test]
fn local_delivery_applies_category_defaults_peer_overrides_and_preview_redaction() {
    use cranpose_services::{
        Notifier, NotifyRequest, clear_platform_notifier, set_platform_notifier,
    };

    #[derive(Default)]
    struct FakeAlerts(Mutex<Vec<NotifyRequest>>);

    impl Notifier for FakeAlerts {
        fn allowed(&self) -> bool {
            true
        }
        fn request_permission(&self) {}
        fn notify(&self, request: NotifyRequest) {
            lock(&self.0).push(request);
        }
        fn cancel(&self, id: &str) {
            lock(&self.0).retain(|r| r.id != id);
        }
    }

    struct NotifierGuard;
    impl Drop for NotifierGuard {
        fn drop(&mut self) {
            clear_platform_notifier();
        }
    }

    let alice_id = 801i64;
    let bob_id = 802i64;
    let alice = ChatId::User(alice_id);
    let bob = ChatId::User(bob_id);

    let mut incoming = vec![
        // 1. Alice while Users category is muted (no peer override) -> suppressed!
        types::UpdateShortMessage {
            id: 101,
            user_id: alice_id,
            message: "Muted category secret".into(),
            date: 1_700_000_101,
            pts: 101,
            pts_count: 1,
            out: false,
            mentioned: false,
            media_unread: false,
            silent: false,
            fwd_from: None,
            via_bot_id: None,
            reply_to: None,
            entities: None,
            ttl_period: None,
        }
        .to_bytes(),
        // 2. Bob has explicit unmute override while Users category is muted -> delivered!
        types::UpdateShortMessage {
            id: 102,
            user_id: bob_id,
            message: "Bob override alert".into(),
            date: 1_700_000_102,
            pts: 102,
            pts_count: 1,
            out: false,
            mentioned: false,
            media_unread: false,
            silent: false,
            fwd_from: None,
            via_bot_id: None,
            reply_to: None,
            entities: None,
            ttl_period: None,
        }
        .to_bytes(),
        // 3. Alice after Users category unmuted but show_previews = false -> empty body!
        types::UpdateShortMessage {
            id: 103,
            user_id: alice_id,
            message: "Secret OTP 4242".into(),
            date: 1_700_000_103,
            pts: 103,
            pts_count: 1,
            out: false,
            mentioned: false,
            media_unread: false,
            silent: false,
            fwd_from: None,
            via_bot_id: None,
            reply_to: None,
            entities: None,
            ttl_period: None,
        }
        .to_bytes(),
        // 4. Bob has explicit show_previews = true while Users category has false -> keeps body!
        types::UpdateShortMessage {
            id: 104,
            user_id: bob_id,
            message: "Bob visible preview".into(),
            date: 1_700_000_104,
            pts: 104,
            pts_count: 1,
            out: false,
            mentioned: false,
            media_unread: false,
            silent: false,
            fwd_from: None,
            via_bot_id: None,
            reply_to: None,
            entities: None,
            ttl_period: None,
        }
        .to_bytes(),
        // 5. Alice after per-chat show_previews = false while Users category has true -> empty body!
        types::UpdateShortMessage {
            id: 105,
            user_id: alice_id,
            message: "Private bank code".into(),
            date: 1_700_000_105,
            pts: 105,
            pts_count: 1,
            out: false,
            mentioned: false,
            media_unread: false,
            silent: false,
            fwd_from: None,
            via_bot_id: None,
            reply_to: None,
            entities: None,
            ttl_period: None,
        }
        .to_bytes(),
        // 6. Alice after ResetAllNotifySettings -> restored default preview body!
        types::UpdateShortMessage {
            id: 106,
            user_id: alice_id,
            message: "Restored preview text".into(),
            date: 1_700_000_106,
            pts: 106,
            pts_count: 1,
            out: false,
            mentioned: false,
            media_unread: false,
            silent: false,
            fwd_from: None,
            via_bot_id: None,
            reply_to: None,
            entities: None,
            ttl_period: None,
        }
        .to_bytes(),
    ]
    .into_iter();

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            // Alice has inheriting PeerNotifySettings (all None).
            // Bob has explicit unmute (mute_until = Some(0), silent = Some(false)) + show_previews = Some(true).
            let mut alice_dialog = sample_dialog(alice_id);
            if let enums::Dialog::Dialog(ref mut d) = alice_dialog {
                d.notify_settings = types::PeerNotifySettings {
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
                };
            }
            let mut bob_dialog = sample_dialog(bob_id);
            if let enums::Dialog::Dialog(ref mut d) = bob_dialog {
                d.notify_settings = types::PeerNotifySettings {
                    show_previews: Some(true),
                    silent: Some(false),
                    mute_until: Some(0),
                    ios_sound: None,
                    android_sound: None,
                    other_sound: None,
                    stories_muted: None,
                    stories_hide_sender: None,
                    stories_ios_sound: None,
                    stories_android_sound: None,
                    stories_other_sound: None,
                };
            }
            let slice = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![alice_dialog, bob_dialog],
                messages: vec![],
                chats: vec![],
                users: vec![
                    sample_user(alice_id, 1801, "Alice"),
                    sample_user(bob_id, 1802, "Bob"),
                ],
                topics: None,
            }));
            return Reply::Result(slice.to_bytes());
        }

        if let Ok(req) = GetNotifySettings::from_bytes(query) {
            let make_cat = |mute_until: i32| types::PeerNotifySettings {
                show_previews: Some(true),
                silent: Some(false),
                mute_until: Some(mute_until),
                ios_sound: None,
                android_sound: None,
                other_sound: None,
                stories_muted: None,
                stories_hide_sender: None,
                stories_ios_sound: None,
                stories_android_sound: None,
                stories_other_sound: None,
            };
            return match req.peer {
                enums::InputNotifyPeer::InputNotifyUsers(_) => {
                    Reply::Result(make_cat(i32::MAX).to_bytes())
                }
                enums::InputNotifyPeer::InputNotifyPeer(_) => Reply::Result(
                    types::PeerNotifySettings {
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
                    }
                    .to_bytes(),
                ),
                _ => Reply::Result(make_cat(0).to_bytes()),
            };
        }

        if UpdateNotifySettings::from_bytes(query).is_ok()
            || ResetNotifySettings::from_bytes(query).is_ok()
        {
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    let alerts = Arc::new(FakeAlerts::default());
    set_platform_notifier(Arc::<FakeAlerts>::clone(&alerts));
    let _notifier_guard = NotifierGuard;

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() == 2));
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();

    // Load Users category default (muted forever: mute_until = i32::MAX).
    app.client
        .dispatch(ClientCommand::LoadNotifyCategory(NotifyCategory::Users));
    assert!(app.tick_until(|c| {
        let slot = &c.snapshot_ref().notify_settings.users;
        slot.loaded && !slot.loading
    }));
    // Alice inherits muted category default; Bob's explicit unmute override keeps Bob unmuted!
    assert!(
        app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == alice)
            .expect("dialog in the loaded list")
            .muted
    );
    assert!(
        !app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == bob)
            .expect("dialog in the loaded list")
            .muted
    );

    let mut deliver = |app: &mut SignedIn| app.deliver(incoming.next().expect("incoming message"));

    // 1. Incoming message from Alice while Users category is muted -> NO OS notification!
    deliver(&mut app);
    assert!(
        lock(&alerts.0).is_empty(),
        "muted category default must suppress local notification"
    );

    // 2. Incoming message from Bob (explicitly unmuted) -> OS notification delivered with preview!
    deliver(&mut app);
    {
        let mut q = lock(&alerts.0);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].body, "Bob override alert");
        q.clear();
    }

    // 3. Unmute Users category default AND disable previews -> Alice delivers with empty body!
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Category(NotifyCategory::Users),
        patch: NotifySettingsPatch {
            mute_preset: Some(NotifyMutePreset::Unmuted),
            show_previews: Some(false),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.users.busy));
    assert!(
        !app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == alice)
            .expect("dialog in the loaded list")
            .muted
    );
    deliver(&mut app);
    {
        let mut q = lock(&alerts.0);
        assert_eq!(q.len(), 1);
        assert!(
            q[0].body.is_empty(),
            "category show_previews=false must strip notification text body"
        );
        q.clear();
    }

    // 4. Bob's per-chat show_previews=true overrides Users category show_previews=false!
    deliver(&mut app);
    {
        let mut q = lock(&alerts.0);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].body, "Bob visible preview");
        q.clear();
    }

    // 5. Enable Users category previews, then disable Alice's per-chat show_previews -> empty body!
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Category(NotifyCategory::Users),
        patch: NotifySettingsPatch {
            show_previews: Some(true),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.users.busy));
    app.client
        .dispatch(ClientCommand::LoadPeerNotifySettings(alice));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().notify_settings.peer.loaded));
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Peer(alice),
        patch: NotifySettingsPatch {
            show_previews: Some(false),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.peer.busy));
    deliver(&mut app);
    {
        let mut q = lock(&alerts.0);
        assert_eq!(q.len(), 1);
        assert!(
            q[0].body.is_empty(),
            "per-chat show_previews=false must strip notification text body"
        );
        q.clear();
    }

    // A preview-only exception inherits the category timer. An explicit unmute does not.
    let clock = super::offline_composer::AfterReconnect;
    clock.elapse(std::time::Duration::ZERO);
    let now = unix_time_secs() as i32;
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Category(NotifyCategory::Users),
        patch: NotifySettingsPatch {
            mute_preset: Some(NotifyMutePreset::OneHour),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    let state = app.client.snapshot_ref();
    assert_eq!(state.notify_settings.peer.config.mute_until, now + 3600);
    assert!(!state.notify_settings.peer.config.show_previews);
    assert!(state.dialogs.iter().any(|d| d.id == alice && d.muted));
    assert!(state.dialogs.iter().any(|d| d.id == bob && !d.muted));
    assert!(state.dialog_snooze_deadlines.is_empty());
    clock.elapse(std::time::Duration::from_secs(3600));
    app.client.tick();
    assert!(app.client.snapshot_ref().dialogs.iter().all(|d| !d.muted));

    // 6. Reset all notifications clears Alice's per-chat preview override -> body restored!
    app.client.dispatch(ClientCommand::ResetAllNotifySettings);
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.resetting));
    deliver(&mut app);
    {
        let mut q = lock(&alerts.0);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].body, "Restored preview text");
        q.clear();
    }
}
