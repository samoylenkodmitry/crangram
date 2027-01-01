//! Custom notification sounds (`account.getSavedRingtones`, `account.uploadRingtone`,
//! `account.saveRingtone`, live `Update::SavedRingtones`), per-chat exception reset,
//! and OS notification quick actions (`InlineReply`, `MarkRead`, `Mute`, and app-lock guard) (`C10`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ClientCommand, LockAction, LockState, NotificationLink, NotificationQuickAction,
    NotifyCategory, NotifyMutePreset, NotifySettingsPatch, NotifySound, NotifyTarget,
    RingtoneSaveAction,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            account::{
                GetNotifyExceptions, GetNotifySettings, GetSavedRingtones, SaveRingtone,
                UpdateNotifySettings, UploadRingtone,
            },
            messages::{GetDialogs, ReadDiscussion, ReadHistory, SendMessage},
            upload::SaveFilePart,
        },
        types,
    },
};
use cranpose_services::{
    DeviceAuthAvailability, DeviceAuthOutcome, DeviceAuthRequest, DeviceAuthenticator,
    LifecycleState, Notifier, NotifyRequest, clear_platform_notifier, current_lifecycle_state,
    dispatch_lifecycle_state, finish_device_auth, set_platform_device_authenticator,
    set_platform_notifier, unix_time_secs,
};

use super::{
    dialogs::forum_dialogs,
    forum::{self, FORUM},
    support::{CHAT, Reply, SignedIn, blobs::lock},
};

#[derive(Default)]
struct CaptureAlerts {
    posted: Mutex<Vec<NotifyRequest>>,
    cancelled: Mutex<Vec<String>>,
}

impl Notifier for CaptureAlerts {
    fn allowed(&self) -> bool {
        true
    }
    fn request_permission(&self) {}
    fn notify(&self, request: NotifyRequest) {
        lock(&self.posted).push(request);
    }
    fn cancel(&self, id: &str) {
        lock(&self.cancelled).push(id.to_owned());
        lock(&self.posted).retain(|r| r.id != id);
    }
}

struct NotifierCleanup;
impl Drop for NotifierCleanup {
    fn drop(&mut self) {
        clear_platform_notifier();
    }
}

fn dm_dialogs() -> enums::messages::Dialogs {
    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
        dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
            pinned: false,
            unread_mark: false,
            view_forum_as_messages: false,
            spam: false,
            peer: enums::Peer::User(types::PeerUser {
                user_id: CHAT.stable_key(),
            }),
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
        }))],
        messages: vec![],
        topics: None,
        chats: vec![],
        users: vec![enums::User::User(Box::new(types::User {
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
            id: CHAT.stable_key(),
            access_hash: Some(77_001),
            first_name: Some("Alice".into()),
            last_name: None,
            username: Some("alice".into()),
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
        }))],
    }))
}

fn ringtone_doc(
    id: i64,
    title: &str,
    file_name: &str,
    duration: i32,
    size: i64,
) -> enums::Document {
    enums::Document::Document(Box::new(types::Document {
        id,
        access_hash: id * 17,
        file_reference: vec![9, (id & 0xFF) as u8],
        date: 1_700_000_000,
        mime_type: "audio/mpeg".into(),
        size,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes: vec![
            enums::DocumentAttribute::Audio(Box::new(types::DocumentAttributeAudio {
                voice: false,
                duration,
                title: Some(title.into()),
                performer: None,
                waveform: None,
            })),
            enums::DocumentAttribute::Filename(types::DocumentAttributeFilename {
                file_name: file_name.into(),
            }),
        ],
    }))
}

#[test]
fn saved_ringtones_upload_assign_exception_reset_remove_and_live_update_round_trip() {
    let get_hashes = Arc::new(Mutex::new(Vec::<i64>::new()));
    let uploaded_names = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let saved_calls = Arc::new(Mutex::new(Vec::<(i64, bool)>::new()));
    let notify_updates = Arc::new(Mutex::new(Vec::<types::InputPeerNotifySettings>::new()));
    let live_reloaded = Arc::new(Mutex::new(false));

    let hashes_dc = Arc::clone(&get_hashes);
    let up_dc = Arc::clone(&uploaded_names);
    let save_dc = Arc::clone(&saved_calls);
    let upd_dc = Arc::clone(&notify_updates);
    let live_dc = Arc::clone(&live_reloaded);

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
            return Reply::Result(dm_dialogs().to_bytes());
        }

        if let Ok(req) = GetSavedRingtones::from_bytes(data) {
            lock(&hashes_dc).push(req.hash);
            if req.hash == 4242 {
                return Reply::Result(
                    enums::account::SavedRingtones::NotModified(
                        types::account::SavedRingtonesNotModified,
                    )
                    .to_bytes(),
                );
            }
            let docs = if *lock(&live_dc) {
                vec![ringtone_doc(9003, "Synced Bell", "synced.mp3", 2, 18_432)]
            } else {
                vec![ringtone_doc(9001, "Ocean Chime", "ocean.mp3", 3, 24_576)]
            };
            return Reply::Result(
                enums::account::SavedRingtones::SavedRingtones(types::account::SavedRingtones {
                    hash: 4242,
                    ringtones: docs,
                })
                .to_bytes(),
            );
        }

        if SaveFilePart::from_bytes(data).is_ok() {
            return Reply::Result(true.to_bytes());
        }

        if let Ok(req) = UploadRingtone::from_bytes(data) {
            lock(&up_dc).push((req.file_name.clone(), req.mime_type.clone()));
            return Reply::Result(
                ringtone_doc(9002, "Desk Ping", &req.file_name, 1, 12_288).to_bytes(),
            );
        }

        if let Ok(req) = SaveRingtone::from_bytes(data) {
            if let enums::InputDocument::InputDocument(doc) = req.id {
                lock(&save_dc).push((doc.id, req.unsave));
            }
            return Reply::Result(
                enums::account::SavedRingtone::SavedRingtone(types::account::SavedRingtone)
                    .to_bytes(),
            );
        }

        if let Ok(req) = GetNotifySettings::from_bytes(data) {
            let reply = types::PeerNotifySettings {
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
                stories_other_sound: Some(enums::NotificationSound::Default(
                    types::NotificationSoundDefault,
                )),
            };
            let _ = req;
            return Reply::Result(reply.to_bytes());
        }

        if GetNotifyExceptions::from_bytes(data).is_ok() {
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::NotifySettings(types::UpdateNotifySettings {
                        peer: enums::NotifyPeer::NotifyPeer(types::NotifyPeer {
                            peer: enums::Peer::User(types::PeerUser {
                                user_id: CHAT.stable_key(),
                            }),
                        }),
                        notify_settings: types::PeerNotifySettings {
                            show_previews: Some(true),
                            silent: Some(false),
                            mute_until: Some(i32::MAX),
                            ios_sound: None,
                            android_sound: None,
                            other_sound: Some(enums::NotificationSound::Ringtone(
                                types::NotificationSoundRingtone { id: 9001 },
                            )),
                            stories_muted: Some(false),
                            stories_hide_sender: Some(false),
                            stories_ios_sound: None,
                            stories_android_sound: None,
                            stories_other_sound: None,
                        },
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_010,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }

        if let Ok(req) = UpdateNotifySettings::from_bytes(data) {
            lock(&upd_dc).push(req.settings);
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));

    // 1. Load saved ringtones, then verify NotModified preserves loaded ringtones.
    app.client.dispatch(ClientCommand::LoadSavedRingtones);
    assert!(app.tick_until(|c| c.snapshot_ref().notify_settings.ringtones_loaded));
    assert_eq!(app.client.snapshot_ref().notify_settings.ringtones.len(), 1);
    assert_eq!(
        app.client.snapshot_ref().notify_settings.ringtones[0].title,
        "Ocean Chime"
    );

    app.client.dispatch(ClientCommand::LoadSavedRingtones);
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.ringtones_loading));
    assert_eq!(*lock(&get_hashes), vec![0, 4242]);
    assert_eq!(app.client.snapshot_ref().notify_settings.ringtones.len(), 1);

    // 2. Local validation guards reject empty, oversized, and non-audio files with zero RPCs.
    app.client.dispatch(ClientCommand::UploadRingtone {
        file_name: "notes.txt".into(),
        mime_type: "text/plain".into(),
        bytes: b"hello".to_vec(),
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().notify_settings.error.is_some());
    assert!(lock(&uploaded_names).is_empty());

    app.client.dispatch(ClientCommand::UploadRingtone {
        file_name: "huge.mp3".into(),
        mime_type: "audio/mpeg".into(),
        bytes: vec![0xAA; 600 * 1024],
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().notify_settings.error.is_some());
    assert!(lock(&uploaded_names).is_empty());

    // 3. Valid custom ringtone uploads via chunked saveFilePart -> account.uploadRingtone.
    app.client.dispatch(ClientCommand::UploadRingtone {
        file_name: "desk_ping.mp3".into(),
        mime_type: String::new(),
        bytes: vec![0xFF, 0xFB, 0x90, 0x64, 0x00, 0x11, 0x22, 0x33],
    });
    assert!(app.tick_until(|c| {
        !c.snapshot_ref().notify_settings.ringtones_uploading
            && c.snapshot_ref()
                .notify_settings
                .ringtones
                .iter()
                .any(|r| r.id == 9002)
    }));
    assert_eq!(
        *lock(&uploaded_names),
        vec![("desk_ping.mp3".to_owned(), "audio/mpeg".to_owned())]
    );
    assert_eq!(
        NotifySound::Ringtone(9002)
            .label_with_ringtones(&app.client.snapshot_ref().notify_settings.ringtones),
        "Desk Ping"
    );

    // 4. Load peer settings & exceptions, assign uploaded ringtone 9002, then reset peer exception.
    app.client
        .dispatch(ClientCommand::LoadNotifyExceptions(NotifyCategory::Users));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().notify_settings.exceptions_loading));
    assert_eq!(
        app.client.snapshot_ref().notify_settings.exceptions.len(),
        1
    );

    app.client
        .dispatch(ClientCommand::LoadPeerNotifySettings(CHAT));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().notify_settings.peer.loaded));
    app.client.dispatch(ClientCommand::UpdateNotifySettings {
        target: NotifyTarget::Peer(CHAT),
        patch: NotifySettingsPatch {
            sound: Some(NotifySound::Ringtone(9002)),
            ..NotifySettingsPatch::default()
        },
    });
    app.client.tick();
    assert!(
        app.tick_until(|c| !c.snapshot_ref().notify_settings.peer.busy
            && c.snapshot_ref().notify_settings.peer.config.sound == NotifySound::Ringtone(9002))
    );

    app.client
        .dispatch(ClientCommand::ResetPeerNotifyException(CHAT));
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .notify_settings
            .exception_reset_busy
            .is_none()
            && c.snapshot_ref().notify_settings.exceptions.is_empty()
    }));
    let last_update = lock(&notify_updates).last().cloned().expect("reset update");
    assert_eq!(last_update.sound, None);
    assert_eq!(last_update.mute_until, None);
    assert_eq!(last_update.show_previews, None);

    // 5. Remove custom sound via account.saveRingtone { unsave: true }.
    let tone = app
        .client
        .snapshot_ref()
        .notify_settings
        .ringtones
        .iter()
        .find(|r| r.id == 9002)
        .cloned()
        .expect("uploaded ringtone");
    app.client.dispatch(ClientCommand::SaveRingtone {
        id: tone.id,
        access_hash: tone.access_hash,
        file_reference: tone.file_reference,
        action: RingtoneSaveAction::Remove,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().notify_settings.ringtone_busy_id.is_none()
            && !c
                .snapshot_ref()
                .notify_settings
                .ringtones
                .iter()
                .any(|r| r.id == 9002)
    }));
    assert_eq!(*lock(&saved_calls), vec![(9002, true)]);

    // 6. Live Update::SavedRingtones invalidates hash and reloads the fresh list.
    *lock(&live_reloaded) = true;
    app.deliver(
        types::UpdateShort {
            update: enums::Update::SavedRingtones(types::UpdateSavedRingtones),
            date: 1_700_000_020,
        }
        .to_bytes(),
    );
    assert!(app.tick_until(|c| {
        !c.snapshot_ref().notify_settings.ringtones_loading
            && c.snapshot_ref()
                .notify_settings
                .ringtones
                .iter()
                .any(|r| r.id == 9003)
    }));
}

#[test]
fn inline_reply_waits_for_its_own_receipt_across_restart() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&requests);
    let mut app = SignedIn::new(move |data| {
        if GetDialogs::from_bytes(data).is_ok() {
            return Reply::Result(dm_dialogs().to_bytes());
        }
        if let Ok(request) = SendMessage::from_bytes(data) {
            assert!(!request.clear_draft);
            assert!(
                matches!(request.reply_to, Some(enums::InputReplyTo::Message(parent))
                if parent.reply_to_msg_id == 201)
            );
            let mut ids = lock(&sent);
            ids.push(request.random_id);
            return if ids.len() == 1 {
                Reply::Error(400, "CHAT_WRITE_FORBIDDEN".into())
            } else {
                Reply::Result(types::UpdatesTooLong.to_bytes())
            };
        }
        Reply::Silence
    });
    let alerts = Arc::new(CaptureAlerts::default());
    set_platform_notifier(Arc::<CaptureAlerts>::clone(&alerts));
    let _cleanup = NotifierCleanup;
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    let link = NotificationLink::parse(&format!(
        "crangram://notification/production/{}/user/{}/201",
        super::support::ACCOUNT,
        CHAT.stable_key()
    ))
    .expect("cloud notification");
    let reply = || ClientCommand::HandleNotificationAction {
        link,
        action: NotificationQuickAction::InlineReply("Reply from the tray".into()),
    };
    app.client.dispatch(reply());
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.delivery == crangram_client::DeliveryState::Failed)
    }));
    assert!(!lock(&alerts.cancelled).contains(&link.to_string()));

    app.client.dispatch(reply());
    app.client.dispatch(reply());
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.delivery == crangram_client::DeliveryState::Unconfirmed)
    }));
    assert_eq!(lock(&requests).len(), 2);
    let request = lock(&requests)[1];
    assert!(!lock(&alerts.cancelled).contains(&link.to_string()));
    super::offline_composer::restart(&mut app);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    app.client.dispatch(reply());
    app.client.tick();
    assert_eq!(lock(&requests).len(), 2);
    assert!(!lock(&alerts.cancelled).contains(&link.to_string()));
    app.deliver(
        types::UpdateShort {
            update: enums::Update::MessageId(types::UpdateMessageId {
                random_id: request,
                id: 202,
            }),
            date: unix_time_secs() as i32,
        }
        .to_bytes(),
    );
    assert_eq!(
        lock(&alerts.cancelled)
            .iter()
            .filter(|id| **id == link.to_string())
            .count(),
        1
    );
}

#[test]
fn os_notification_quick_actions_reply_read_mute_and_enforce_app_lock() {
    struct BiometricHost;
    impl DeviceAuthenticator for BiometricHost {
        fn availability(&self) -> DeviceAuthAvailability {
            DeviceAuthAvailability::Biometric
        }
        fn authenticate(&self, request: DeviceAuthRequest, _: &str) {
            finish_device_auth(request, DeviceAuthOutcome::Unlocked);
        }
    }

    let sent_replies = Arc::new(Mutex::new(
        Vec::<(String, bool, Option<i32>, Option<i32>)>::new(),
    ));
    let read_histories = Arc::new(Mutex::new(Vec::<i32>::new()));
    let read_discussions = Arc::new(Mutex::new(Vec::<(i32, i32)>::new()));
    let mute_updates = Arc::new(Mutex::new(Vec::<(String, Option<i32>)>::new()));

    let replies_dc = Arc::clone(&sent_replies);
    let read_dc = Arc::clone(&read_histories);
    let disc_dc = Arc::clone(&read_discussions);
    let mute_dc = Arc::clone(&mute_updates);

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
            let enums::messages::Dialogs::Dialogs(mut main) = dm_dialogs() else {
                unreachable!()
            };
            let mut forum_set = forum_dialogs();
            for d in &mut forum_set.dialogs {
                if let enums::Dialog::Dialog(inner) = d {
                    inner.folder_id = None;
                }
            }
            main.dialogs.extend(forum_set.dialogs);
            main.messages.extend(forum_set.messages);
            main.chats.extend(forum_set.chats);
            main.users.extend(forum_set.users);
            return Reply::Result(enums::messages::Dialogs::Dialogs(main).to_bytes());
        }
        if let Ok(req) = SendMessage::from_bytes(data) {
            let (reply_id, top_id) = match req.reply_to {
                Some(enums::InputReplyTo::Message(ref m)) => {
                    (Some(m.reply_to_msg_id), m.top_msg_id)
                }
                _ => (None, None),
            };
            lock(&replies_dc).push((req.message.clone(), req.clear_draft, reply_id, top_id));
            return Reply::Result(
                types::UpdateShortSentMessage {
                    out: true,
                    id: 500,
                    pts: 500,
                    pts_count: 1,
                    date: 1_700_000_200,
                    media: None,
                    entities: None,
                    ttl_period: None,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = ReadHistory::from_bytes(data) {
            let mut reads = lock(&read_dc);
            reads.push(req.max_id);
            if reads.len() == 1 {
                return Reply::Error(400, "PEER_ID_INVALID".into());
            }
            return Reply::Result(
                types::messages::AffectedMessages {
                    pts: 501,
                    pts_count: 0,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = ReadDiscussion::from_bytes(data) {
            let mut reads = lock(&disc_dc);
            reads.push((req.msg_id, req.read_max_id));
            return Reply::Result((reads.len() > 1).to_bytes());
        }
        if let Ok(req) = GetNotifySettings::from_bytes(data) {
            let enums::InputNotifyPeer::InputNotifyForumTopic(topic) = req.peer else {
                return Reply::Result(super::dialogs::settings(0).to_bytes());
            };
            assert_eq!(topic.top_msg_id, 9);
            assert!(
                matches!(topic.peer, enums::InputPeer::Channel(peer) if peer.channel_id == FORUM)
            );
            let mut server = super::dialogs::settings(0);
            server.show_previews = Some(false);
            server.stories_hide_sender = Some(true);
            server.android_sound =
                Some(enums::NotificationSound::None(types::NotificationSoundNone));
            return Reply::Result(server.to_bytes());
        }
        if let Ok(req) = UpdateNotifySettings::from_bytes(data) {
            let kind = match req.peer {
                enums::InputNotifyPeer::InputNotifyForumTopic(t) => {
                    assert_eq!(req.settings.show_previews, Some(false));
                    assert_eq!(req.settings.stories_hide_sender, Some(true));
                    assert!(matches!(
                        req.settings.sound,
                        Some(enums::NotificationSound::None(_))
                    ));
                    format!("topic:{}", t.top_msg_id)
                }
                enums::InputNotifyPeer::InputNotifyPeer(_) => "peer".to_owned(),
                _ => "other".to_owned(),
            };
            let accepted = req.settings.mute_until != Some(i32::MAX);
            lock(&mute_dc).push((kind, req.settings.mute_until));
            return Reply::Result(accepted.to_bytes());
        }
        Reply::Silence
    });

    let alerts = Arc::new(CaptureAlerts::default());
    set_platform_notifier(Arc::<CaptureAlerts>::clone(&alerts));
    let _cleanup = NotifierCleanup;

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));

    // Keep an active composer draft in CHAT, then switch away so incoming messages alert.
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: "Unsent draft must survive".into(),
    });
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();

    // Deliver a live direct message and a live forum topic message.
    app.deliver(
        types::UpdateShortMessage {
            id: 201,
            user_id: CHAT.stable_key(),
            message: "Are you free?".into(),
            date: 1_700_000_100,
            pts: 201,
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
    );
    app.deliver(
        types::UpdateShort {
            update: enums::Update::NewChannelMessage(types::UpdateNewChannelMessage {
                message: forum::message(305, 1_700_000_110, "Topic ping", Some(9)),
                pts: 305,
                pts_count: 1,
            }),
            date: 1_700_000_110,
        }
        .to_bytes(),
    );

    assert!(app.tick_until(|_| lock(&alerts.posted).len() == 2));
    let profile = app.client.snapshot().profile.expect("signed in");
    let posted = lock(&alerts.posted).clone();
    assert_eq!(posted.len(), 2);
    let dm_link = NotificationLink::for_profile(&posted[0].id, &profile).expect("dm alert");
    let topic_link = NotificationLink::for_profile(&posted[1].id, &profile).expect("topic alert");

    // 1. App Lock guard: locked device rejects inline reply, read, and mute with zero RPCs.
    let prior = current_lifecycle_state();
    set_platform_device_authenticator(Some(Arc::new(BiometricHost)));
    dispatch_lifecycle_state(LifecycleState::Resumed);
    let gate = app.client.app_lock();
    coroflow::TestScheduler::new()
        .block_on(gate.confirm(LockAction::Enable))
        .expect("system prompt")
        .expect("enabled");
    dispatch_lifecycle_state(LifecycleState::Paused);
    assert_eq!(gate.state().value(), LockState::Locked);

    app.client
        .dispatch(ClientCommand::HandleNotificationAction {
            link: dm_link,
            action: NotificationQuickAction::InlineReply("Leaked reply".into()),
        });
    app.client
        .dispatch(ClientCommand::HandleNotificationAction {
            link: dm_link,
            action: NotificationQuickAction::MarkRead,
        });
    app.client
        .dispatch(ClientCommand::HandleNotificationAction {
            link: dm_link,
            action: NotificationQuickAction::Mute(NotifyMutePreset::OneHour),
        });
    app.client.tick();
    assert!(lock(&sent_replies).is_empty());
    assert!(lock(&read_histories).is_empty());
    assert!(lock(&mute_updates).is_empty());
    assert!(lock(&alerts.cancelled).is_empty());

    // Unlock and disable app lock cleanly before normal OS action verification.
    dispatch_lifecycle_state(LifecycleState::Resumed);
    coroflow::TestScheduler::new()
        .block_on(gate.confirm(LockAction::Unlock))
        .expect("system prompt")
        .expect("unlocked");
    coroflow::TestScheduler::new()
        .block_on(gate.confirm(LockAction::Disable))
        .expect("system prompt")
        .expect("disabled");
    dispatch_lifecycle_state(prior);
    set_platform_device_authenticator(None);

    // 2. Empty inline reply is ignored with zero RPCs.
    app.client
        .dispatch(ClientCommand::HandleNotificationAction {
            link: dm_link,
            action: NotificationQuickAction::InlineReply("   ".into()),
        });
    app.client.tick();
    assert!(lock(&sent_replies).is_empty());

    // 3. Inline reply on forum topic preserves top_msg_id=9, reply_to_msg_id=305, clear_draft=false,
    // does NOT steal active_chat, preserves CHAT's draft, and cancels the notification.
    app.client
        .dispatch(ClientCommand::HandleNotificationAction {
            link: topic_link,
            action: NotificationQuickAction::InlineReply("On it!".into()),
        });
    app.client.tick();
    assert!(app.tick_until(|_| lock(&alerts.cancelled).contains(&topic_link.to_string())));
    assert_eq!(
        *lock(&sent_replies),
        vec![("On it!".to_owned(), false, Some(305), Some(9))]
    );
    assert_eq!(app.client.snapshot_ref().active_chat, None);
    assert_eq!(
        app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == CHAT)
            .and_then(|d| d.draft.as_deref()),
        Some("Unsent draft must survive")
    );
    assert!(lock(&alerts.cancelled).contains(&topic_link.to_string()));

    // 4. Telegram rejects each first attempt. A duplicate tap cannot consume the retry.
    lock(&alerts.cancelled).clear();
    let unread = app
        .client
        .snapshot_ref()
        .dialogs
        .iter()
        .find(|d| d.id == CHAT)
        .expect("dm before rejected read")
        .unread_count;
    assert!(unread > 0);
    for link in [topic_link, dm_link] {
        app.client.dispatch(ClientCommand::DismissBanner);
        for _ in 0..2 {
            app.client
                .dispatch(ClientCommand::HandleNotificationAction {
                    link,
                    action: NotificationQuickAction::MarkRead,
                });
        }
        assert!(lock(&alerts.cancelled).is_empty());
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|banner| banner.contains("notification action"))
        }));
        assert!(lock(&alerts.cancelled).is_empty());
        assert_eq!(
            app.client
                .snapshot_ref()
                .dialogs
                .iter()
                .find(|d| d.id == CHAT)
                .expect("dm after rejected read")
                .unread_count,
            unread
        );
    }
    assert_eq!(*lock(&read_discussions), vec![(9, 305)]);
    assert_eq!(*lock(&read_histories), vec![201]);
    for link in [topic_link, dm_link] {
        app.client
            .dispatch(ClientCommand::HandleNotificationAction {
                link,
                action: NotificationQuickAction::MarkRead,
            });
        assert!(app.tick_until(|_| lock(&alerts.cancelled).contains(&link.to_string())));
    }
    assert_eq!(*lock(&read_discussions), vec![(9, 305), (9, 305)]);
    assert_eq!(*lock(&read_histories), vec![201, 201]);
    assert_eq!(
        app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == CHAT)
            .expect("dm dialog")
            .unread_count,
        0
    );
    assert!(lock(&alerts.cancelled).contains(&dm_link.to_string()));

    // Earlier read and reply actions already cancelled these IDs.
    lock(&alerts.cancelled).clear();
    // A negative acknowledgement must leave both settings unchanged and allow a retry.
    for (link, reason) in [(dm_link, "mute duration"), (topic_link, "topic")] {
        app.client
            .dispatch(ClientCommand::HandleNotificationAction {
                link,
                action: NotificationQuickAction::Mute(NotifyMutePreset::Forever),
            });
        assert!(app.tick_until(|c| {
            c.snapshot_ref()
                .status_banner
                .as_deref()
                .is_some_and(|text| text.contains(reason))
        }));
        let snapshot = app.client.snapshot_ref();
        assert!(
            !snapshot
                .dialogs
                .iter()
                .find(|d| d.id == CHAT)
                .expect("DM")
                .muted
        );
        assert!(snapshot.active_chat.is_none());
    }
    assert_eq!(lock(&mute_updates).len(), 2);
    assert!(
        lock(&alerts.cancelled).is_empty(),
        "rejected mutes must not cancel alerts"
    );
    lock(&mute_updates).clear();

    // 5. Mute(EightHours) on DM and topic sends UpdateNotifySettings, marks DM muted, and suppresses follow-up alerts.
    let before = unix_time_secs() as i32;
    app.client
        .dispatch(ClientCommand::HandleNotificationAction {
            link: dm_link,
            action: NotificationQuickAction::Mute(NotifyMutePreset::EightHours),
        });
    app.client
        .dispatch(ClientCommand::HandleNotificationAction {
            link: topic_link,
            action: NotificationQuickAction::Mute(NotifyMutePreset::OneHour),
        });
    assert!(app.tick_until(|c| {
        let cancelled = lock(&alerts.cancelled);
        lock(&mute_updates).len() == 2
            && cancelled.contains(&topic_link.to_string())
            && cancelled.contains(&dm_link.to_string())
            && c.snapshot_ref()
                .dialogs
                .iter()
                .any(|d| d.id == CHAT && d.muted)
    }));
    {
        let mutes = lock(&mute_updates);
        assert_eq!(mutes.len(), 2);
        assert_eq!(mutes[0].0, "peer");
        assert!(mutes[0].1.unwrap_or(0) >= before + 28_700);
        assert_eq!(mutes[1].0, "topic:9");
        assert!(mutes[1].1.unwrap_or(0) >= before + 3_500);
    }
    assert!(
        app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == CHAT)
            .expect("dm dialog")
            .muted
    );
    let topic = &app.client.snapshot_ref().notify_settings.topic_alerts
        [&(crangram_client::ChatId::Channel(FORUM), 9)];
    assert_eq!(topic.show_previews, Some(false));
    assert_eq!(topic.sound, Some(NotifySound::None));
    // Subsequent message from muted CHAT must NOT raise a new OS notification.
    lock(&alerts.posted).clear();
    app.deliver(
        types::UpdateShortMessage {
            id: 202,
            user_id: CHAT.stable_key(),
            message: "Muted follow-up".into(),
            date: 1_700_000_220,
            pts: 202,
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
    );
    assert!(lock(&alerts.posted).is_empty());
    let _ = FORUM;
}
