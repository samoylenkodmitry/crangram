//! Configurable archive behavior (`GlobalPrivacySettings`), timed mute snooze durations,
//! and archived unread mention surfacing (`D04`) through public client commands.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ArchiveBehaviorPatch, ChatId, ClientCommand, SnoozeDuration, format_snooze_label,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            account::{GetGlobalPrivacySettings, SetGlobalPrivacySettings, UpdateNotifySettings},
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

fn sample_channel(id: i64, access_hash: i64, title: &str) -> enums::Chat {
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
        username: None,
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
}

fn sample_basic_chat(id: i64, title: &str) -> enums::Chat {
    enums::Chat::Chat(Box::new(types::Chat {
        creator: false,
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

fn sample_dialog(
    peer: enums::Peer,
    folder_id: Option<i32>,
    unread_count: i32,
    unread_mentions_count: i32,
) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer,
        top_message: 1,
        read_inbox_max_id: 0,
        read_outbox_max_id: 0,
        unread_count,
        unread_mentions_count,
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
        folder_id,
        ttl_period: None,
    }))
}

#[test]
fn archive_settings_guards_unloaded_and_busy_and_preserves_untouched_privacy_fields() {
    let sent_updates = Arc::new(Mutex::new(Vec::<types::GlobalPrivacySettings>::new()));
    let upd_dc = Arc::clone(&sent_updates);

    let initial_privacy = types::GlobalPrivacySettings {
        archive_and_mute_new_noncontact_peers: false,
        keep_archived_unmuted: true,
        keep_archived_folders: false,
        hide_read_marks: true,
        new_noncontact_peers_require_premium: true,
        display_gifts_button: true,
        noncontact_peers_paid_stars: Some(42),
        disallowed_gifts: Some(types::DisallowedGiftsSettings {
            disallow_unlimited_stargifts: true,
            disallow_limited_stargifts: false,
            disallow_unique_stargifts: true,
            disallow_premium_gifts: false,
            disallow_stargifts_from_channels: true,
        }),
    };
    let get_privacy = initial_privacy.clone();

    let mut app = SignedIn::new(move |data| {
        if GetGlobalPrivacySettings::from_bytes(data).is_ok() {
            return Reply::Result(get_privacy.to_bytes());
        }
        if let Ok(req) = SetGlobalPrivacySettings::from_bytes(data) {
            lock(&upd_dc).push(req.settings.clone());
            return Reply::Result(req.settings.to_bytes());
        }
        Reply::Silence
    });

    // 1. Pre-load update must be rejected locally with zero RPCs.
    app.client
        .dispatch(ClientCommand::UpdateArchiveSettings(ArchiveBehaviorPatch {
            archive_and_mute_new_noncontact_peers: true,
            keep_archived_unmuted: true,
            keep_archived_folders: true,
            hide_read_marks: None,
        }));
    app.client.tick();
    assert!(!app.client.snapshot_ref().archive_settings.loaded);
    assert!(app.client.snapshot_ref().archive_settings.error.is_some());
    assert!(lock(&sent_updates).is_empty());

    // 2. Load authoritative GlobalPrivacySettings from Telegram.
    app.client.dispatch(ClientCommand::LoadArchiveSettings);
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().archive_settings.loaded));
    {
        let s = &app.client.snapshot_ref().archive_settings;
        assert!(!s.archive_and_mute_new_noncontact_peers);
        assert!(s.keep_archived_unmuted);
        assert!(!s.keep_archived_folders);
        assert!(s.error.is_none());
    }

    // 3. Submit archive patch + duplicate back-to-back while busy -> only one RPC sent,
    //    and ALL untouched privacy fields are preserved verbatim on the wire!
    app.client
        .dispatch(ClientCommand::UpdateArchiveSettings(ArchiveBehaviorPatch {
            archive_and_mute_new_noncontact_peers: true,
            keep_archived_unmuted: false,
            keep_archived_folders: true,
            hide_read_marks: None,
        }));
    app.client
        .dispatch(ClientCommand::UpdateArchiveSettings(ArchiveBehaviorPatch {
            archive_and_mute_new_noncontact_peers: false,
            keep_archived_unmuted: false,
            keep_archived_folders: false,
            hide_read_marks: None,
        }));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().archive_settings.busy));

    let sent = lock(&sent_updates);
    assert_eq!(sent.len(), 1, "busy guard must block duplicate write");
    let wire = &sent[0];
    assert!(wire.archive_and_mute_new_noncontact_peers);
    assert!(!wire.keep_archived_unmuted);
    assert!(wire.keep_archived_folders);
    assert_eq!(wire.hide_read_marks, initial_privacy.hide_read_marks);
    assert_eq!(
        wire.new_noncontact_peers_require_premium,
        initial_privacy.new_noncontact_peers_require_premium
    );
    assert_eq!(
        wire.display_gifts_button,
        initial_privacy.display_gifts_button
    );
    assert_eq!(
        wire.noncontact_peers_paid_stars,
        initial_privacy.noncontact_peers_paid_stars
    );
    drop(sent);

    // 4. Explicitly toggling hide_read_marks updates it on the wire while keeping all other fields.
    assert!(app.client.snapshot_ref().archive_settings.hide_read_marks);
    app.client
        .dispatch(ClientCommand::UpdateArchiveSettings(ArchiveBehaviorPatch {
            archive_and_mute_new_noncontact_peers: true,
            keep_archived_unmuted: false,
            keep_archived_folders: true,
            hide_read_marks: Some(false),
        }));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().archive_settings.busy));
    assert!(!app.client.snapshot_ref().archive_settings.hide_read_marks);
    let sent = lock(&sent_updates);
    assert_eq!(sent.len(), 2);
    assert!(!sent[1].hide_read_marks);
    assert_eq!(
        sent[1].noncontact_peers_paid_stars,
        initial_privacy.noncontact_peers_paid_stars
    );
    assert_eq!(sent[1].disallowed_gifts, initial_privacy.disallowed_gifts);
    drop(sent);

    let final_state = &app.client.snapshot_ref().archive_settings;
    assert!(final_state.archive_and_mute_new_noncontact_peers);
    assert!(!final_state.keep_archived_unmuted);
    assert!(final_state.keep_archived_folders);
    assert!(final_state.status_message.is_some());
    assert!(final_state.error.is_none());
}

#[test]
fn timed_snooze_validates_reply_and_archived_unread_mentions_surface_and_clear() {
    let notify_updates = Arc::new(Mutex::new(Vec::<Option<i32>>::new()));
    let decline_first = Arc::new(Mutex::new(true));

    let nu_dc = Arc::clone(&notify_updates);
    let dec_dc = Arc::clone(&decline_first);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![
                            sample_dialog(
                                enums::Peer::Channel(types::PeerChannel { channel_id: 202 }),
                                Some(1),
                                5,
                                3,
                            ),
                            sample_dialog(
                                enums::Peer::Chat(types::PeerChat { chat_id: 203 }),
                                Some(1),
                                2,
                                0,
                            ),
                        ],
                        messages: vec![],
                        topics: None,
                        chats: vec![
                            sample_channel(202, 20_200, "Archived Rust Alerts"),
                            sample_basic_chat(203, "Quiet Archived Group"),
                        ],
                        users: vec![],
                    }))
                    .to_bytes(),
                );
            }
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![
                        sample_dialog(
                            enums::Peer::User(types::PeerUser { user_id: 201 }),
                            None,
                            1,
                            4,
                        ),
                        enums::Dialog::Folder(Box::new(types::DialogFolder {
                            pinned: false,
                            folder: types::Folder {
                                autofill_new_broadcasts: false,
                                autofill_public_groups: false,
                                autofill_new_correspondents: false,
                                id: 1,
                                title: "Archive".into(),
                                photo: None,
                            },
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 202 }),
                            top_message: 1,
                            unread_muted_peers_count: 1,
                            unread_unmuted_peers_count: 0,
                            unread_muted_messages_count: 5,
                            unread_unmuted_messages_count: 0,
                        })),
                    ],
                    messages: vec![],
                    topics: None,
                    chats: vec![],
                    users: vec![sample_user(201, 20_100, "Alice")],
                }))
                .to_bytes(),
            );
        }

        if let Ok(req) = UpdateNotifySettings::from_bytes(data) {
            lock(&nu_dc).push(req.settings.mute_until);
            let mut dec = lock(&dec_dc);
            if *dec {
                *dec = false;
                return Reply::Result(false.to_bytes());
            }
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    // Wait for both active and archived dialogs to ingest.
    assert!(app.tick_until(|c| !c.snapshot_ref().archived_mentions.is_empty()));
    {
        let mentions = &app.client.snapshot_ref().archived_mentions;
        assert_eq!(mentions.len(), 1);
        assert_eq!(mentions[0].chat, ChatId::Channel(202));
        assert_eq!(mentions[0].title, "Archived Rust Alerts");
        assert_eq!(mentions[0].unread_mentions_count, 3);
    }

    // 1. Declined (boolFalse) snooze reply must NOT mute locally.
    let alice = ChatId::User(201);
    app.client.dispatch(ClientCommand::SnoozeDialog {
        chat: alice,
        duration: SnoozeDuration::OneHour,
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().status_banner.is_some()));
    assert!(app.client.snapshot_ref().dialog_snooze_deadlines.is_empty());
    assert!(
        !app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == alice)
            .unwrap()
            .muted
    );

    // 2. Confirmed 8h snooze updates mute deadline and dialog.muted.
    let before_secs = unix_time_secs() as i32;
    app.client.dispatch(ClientCommand::SnoozeDialog {
        chat: alice,
        duration: SnoozeDuration::EightHours,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().dialog_snooze_deadlines.is_empty()));
    let deadline = app.client.snapshot_ref().dialog_snooze_deadlines[0];
    assert_eq!(deadline.chat, alice);
    assert!(deadline.mute_until >= before_secs + 28_750);
    assert!(deadline.mute_until <= before_secs + 28_900);
    assert!(
        app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == alice)
            .unwrap()
            .muted
    );

    assert!(crangram_client::MuteInterval::from_minutes(0).is_none());
    assert!(crangram_client::MuteInterval::from_minutes(u32::MAX).is_none());
    let interval = crangram_client::MuteInterval::from_minutes(90).expect("finite mute");
    let first = unix_time_secs() as i32;
    app.client.dispatch(ClientCommand::SnoozeDialog {
        chat: alice,
        duration: SnoozeDuration::Custom(interval),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .dialog_snooze_deadlines
            .iter()
            .any(|row| row.chat == alice && row.mute_until != deadline.mute_until)
    }));
    let actual = app.client.snapshot_ref().dialog_snooze_deadlines[0].mute_until;
    assert!((first..=unix_time_secs() as i32).contains(&(actual - 90 * 60)));
    assert_eq!(lock(&notify_updates).last(), Some(&Some(actual)));

    // 3. Forever mute sends i32::MAX, then Off sends 0 and removes deadline.
    app.client.dispatch(ClientCommand::SnoozeDialog {
        chat: alice,
        duration: SnoozeDuration::Forever,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .dialog_snooze_deadlines
            .iter()
            .any(|d| d.chat == alice && d.mute_until == i32::MAX)
    }));

    app.client.dispatch(ClientCommand::SnoozeDialog {
        chat: alice,
        duration: SnoozeDuration::Off,
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().dialog_snooze_deadlines.is_empty()));
    assert!(
        !app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == alice)
            .unwrap()
            .muted
    );
    assert_eq!(lock(&notify_updates).last().copied().flatten(), Some(0));

    // 4. Marking the archived chat read clears its archived mention alert.
    app.client
        .dispatch(ClientCommand::MarkDialogRead(ChatId::Channel(202)));
    app.client.tick();
    assert!(app.client.snapshot_ref().archived_mentions.is_empty());

    // 5. Snooze label formatting checks.
    assert_eq!(format_snooze_label(1000, 1000), None);
    assert_eq!(
        format_snooze_label(1000 + 90 * 60, 1000).as_deref(),
        Some("Snoozed 1h 30m")
    );
    assert_eq!(
        format_snooze_label(1000 + 45 * 86400, 1000).as_deref(),
        Some("Snoozed 45d")
    );
    assert_eq!(
        format_snooze_label(1000 + 3600, 1000).as_deref(),
        Some("Snoozed 1h")
    );
    assert_eq!(
        format_snooze_label(1000 + 28_800, 1000).as_deref(),
        Some("Snoozed 8h")
    );
    assert_eq!(
        format_snooze_label(1000 + 172_800, 1000).as_deref(),
        Some("Snoozed 2d")
    );
    assert_eq!(
        format_snooze_label(i32::MAX, 1000).as_deref(),
        Some("Muted")
    );
}

#[test]
fn live_mentions_guard_duplicates_and_open_chat_and_idle_snooze_expires() {
    use std::time::Duration;

    use crangram_tl::api::functions::messages::SetTyping;

    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 301 });
    let archived_peer = enums::Peer::Channel(types::PeerChannel { channel_id: 302 });
    let step = Arc::new(Mutex::new(0u32));
    let step_srv = Arc::clone(&step);
    let archived_served = Arc::new(Mutex::new(false));
    let archived_srv = Arc::clone(&archived_served);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                *lock(&archived_srv) = true;
                let slice = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![sample_dialog(archived_peer.clone(), Some(1), 0, 0)],
                    messages: vec![],
                    chats: vec![sample_channel(302, 777, "Archived Group")],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(slice.to_bytes());
            }
            let slice = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![
                    sample_dialog(alice_peer.clone(), None, 0, 0),
                    enums::Dialog::Folder(Box::new(types::DialogFolder {
                        pinned: false,
                        folder: types::Folder {
                            autofill_new_broadcasts: false,
                            autofill_public_groups: false,
                            autofill_new_correspondents: false,
                            id: 1,
                            title: "Archive".into(),
                            photo: None,
                        },
                        peer: archived_peer.clone(),
                        top_message: 1,
                        unread_muted_peers_count: 0,
                        unread_unmuted_peers_count: 0,
                        unread_muted_messages_count: 0,
                        unread_unmuted_messages_count: 0,
                    })),
                ],
                messages: vec![],
                chats: vec![sample_channel(302, 777, "Archived Group")],
                users: vec![sample_user(301, 555, "Alice")],
                topics: None,
            }));
            return Reply::Result(slice.to_bytes());
        }

        if SetTyping::from_bytes(query).is_ok() {
            let mut s = lock(&step_srv);
            *s += 1;
            let current = *s;
            let make_mention = |msg_id: i32| {
                let msg = enums::Message::Message(Box::new(types::Message {
                    out: false,
                    mentioned: true,
                    media_unread: false,
                    silent: false,
                    post: false,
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
                    from_id: Some(alice_peer.clone()),
                    guestchat_via_from: None,
                    from_boosts_applied: None,
                    from_rank: None,
                    peer_id: archived_peer.clone(),
                    saved_peer_id: None,
                    fwd_from: None,
                    via_bot_id: None,
                    via_business_bot_id: None,
                    reply_to: None,
                    date: unix_time_secs() as i32,
                    message: format!("@you ping {msg_id}"),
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
                    rich_message: None,
                }));
                let upd = enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::NewChannelMessage(
                        types::UpdateNewChannelMessage {
                            message: msg,
                            pts: 10 + msg_id,
                            pts_count: 1,
                        },
                    )],
                    users: vec![],
                    chats: vec![],
                    date: unix_time_secs() as i32,
                    seq: 0,
                }));
                Reply::Update(upd.to_bytes())
            };
            return match current {
                1 | 2 => make_mention(501), // 1: new live mention; 2: duplicate same ID
                3 => make_mention(502),     // 3: new mention while chat is open
                4 => {
                    let expire_at = (unix_time_secs() as i32).saturating_add(1);
                    let upd = enums::Updates::Updates(Box::new(types::Updates {
                        updates: vec![enums::Update::NotifySettings(types::UpdateNotifySettings {
                            peer: enums::NotifyPeer::NotifyPeer(types::NotifyPeer {
                                peer: alice_peer.clone(),
                            }),
                            notify_settings: types::PeerNotifySettings {
                                show_previews: None,
                                silent: None,
                                mute_until: Some(expire_at),
                                ios_sound: None,
                                android_sound: None,
                                other_sound: None,
                                stories_muted: None,
                                stories_hide_sender: None,
                                stories_ios_sound: None,
                                stories_android_sound: None,
                                stories_other_sound: None,
                            },
                        })],
                        users: vec![],
                        chats: vec![],
                        date: unix_time_secs() as i32,
                        seq: 0,
                    }));
                    Reply::Update(upd.to_bytes())
                }
                _ => Reply::Result(true.to_bytes()),
            };
        }

        Reply::Silence
    });

    let alice = ChatId::User(301);
    let archived = ChatId::Channel(302);
    assert!(app.tick_until(|c| {
        *lock(&archived_served) && c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)
    }));
    for _ in 0..4 {
        app.client.tick();
    }
    assert!(app.client.snapshot_ref().archived_mentions.is_empty());

    // 1. New live mention in closed archived chat bumps archived mention count to 1.
    app.client.dispatch(ClientCommand::SendTyping(alice));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .archived_mentions
            .iter()
            .any(|m| m.chat == archived && m.unread_mentions_count == 1)
    }));

    // 2. Duplicate live update with the same message ID must NOT inflate the count.
    app.client.dispatch(ClientCommand::SendTyping(alice));
    for _ in 0..8 {
        app.client.tick();
    }
    assert_eq!(
        app.client.snapshot_ref().archived_mentions[0].unread_mentions_count,
        1
    );

    // 3. Live mention arriving while that archived chat is open must NOT bump unread mentions.
    app.client.dispatch(ClientCommand::OpenChat(Some(archived)));
    app.client.tick();
    app.client.dispatch(ClientCommand::SendTyping(alice));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 502)));
    assert_eq!(
        app.client.snapshot_ref().archived_mentions[0].unread_mentions_count,
        1
    );

    // Freeze the platform clock before the server assigns the snooze deadline.
    let clock = super::offline_composer::AfterReconnect;
    clock.elapse(Duration::ZERO);
    app.client.dispatch(ClientCommand::SendTyping(alice));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .dialogs
            .iter()
            .any(|d| d.id == alice && d.muted)
            && c.snapshot_ref()
                .dialog_snooze_deadlines
                .iter()
                .any(|d| d.chat == alice)
    }));

    let deadline = app
        .client
        .snapshot_ref()
        .dialog_snooze_deadlines
        .iter()
        .find(|d| d.chat == alice)
        .expect("snoozed dialog")
        .mute_until;
    let remaining = u64::try_from(deadline - unix_time_secs() as i32).expect("future deadline");
    clock.elapse(Duration::from_secs(remaining));
    app.client.tick();
    let snapshot = app.client.snapshot_ref();
    assert!(
        !snapshot
            .dialogs
            .iter()
            .find(|d| d.id == alice)
            .expect("dialog after expiry")
            .muted
    );
    assert!(snapshot.dialog_snooze_deadlines.is_empty());
}
