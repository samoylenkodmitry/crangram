//! Offline integration tests for one-time voice/video messages and view-once / timed photos (`M21`):
//! `ttl_seconds` send/receive, `messages.readMessageContents`, RAM-only loading with zero disk
//! caching, export/forward blocking, timed expiry, playback finish, and cross-device sync.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, EphemeralMediaKind, EphemeralMediaLifecycle, EphemeralMediaMode,
    EphemeralMediaSend, EphemeralVideoShape, MessageAttachment, VIEW_ONCE_TTL_SECONDS,
    storage::load_media,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::{ForwardMessages, GetDialogs, GetHistory, ReadMessageContents, SendMedia},
            upload::{GetFile, SaveFilePart},
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

const PEER_USER_ID: i64 = 7_700_111;
const PEER_ACCESS_HASH: i64 = 99_111;
const GROUP_CHAT_ID: i64 = 8_800_222;
const VIEW_ONCE_PHOTO_MSG: i32 = 101;
const ONE_TIME_VOICE_MSG: i32 = 102;
const ONE_TIME_ROUND_VIDEO_MSG: i32 = 103;
const OUTGOING_VIEW_ONCE_MSG: i32 = 104;
const TIMED_PHOTO_MSG: i32 = 105;

fn peer_user(id: i64, access_hash: i64, name: &str) -> enums::User {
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
        first_name: Some(name.into()),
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
    }))
}

fn sample_group_chat(id: i64) -> enums::Chat {
    enums::Chat::Chat(Box::new(types::Chat {
        creator: true,
        left: false,
        deactivated: false,
        call_active: false,
        call_not_empty: false,
        noforwards: false,
        id,
        title: "Team Chat".into(),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        participants_count: 5,
        date: 1_700_000_000,
        version: 1,
        migrated_to: None,
        admin_rights: None,
        default_banned_rights: None,
    }))
}

fn base_message(
    id: i32,
    out: bool,
    media_unread: bool,
    text: &str,
    media: enums::MessageMedia,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out,
        mentioned: false,
        media_unread,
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
        id,
        from_id: Some(enums::Peer::User(types::PeerUser {
            user_id: if out { 1 } else { PEER_USER_ID },
        })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::User(types::PeerUser {
            user_id: PEER_USER_ID,
        }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        guestchat_via_from: None,
        reply_to: None,
        date: 1_700_000_100 + id,
        message: text.into(),
        media: Some(media),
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
    }))
}

fn photo_media(photo_id: i64, ttl_seconds: Option<i32>) -> enums::MessageMedia {
    enums::MessageMedia::Photo(types::MessageMediaPhoto {
        spoiler: false,
        live_photo: false,
        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
            has_stickers: false,
            id: photo_id,
            access_hash: 505,
            file_reference: vec![1, 2, 3],
            date: 1_700_000_100,
            sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                r#type: "x".into(),
                w: 320,
                h: 240,
                size: 64,
            }))],
            video_sizes: None,
            dc_id: 2,
        }))),
        ttl_seconds,
        video: None,
    })
}

fn voice_media(doc_id: i64, ttl_seconds: Option<i32>) -> enums::MessageMedia {
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: false,
        round: false,
        voice: true,
        document: Some(enums::Document::Document(Box::new(types::Document {
            id: doc_id,
            access_hash: 606,
            file_reference: vec![4, 5, 6],
            date: 1_700_000_100,
            mime_type: "audio/ogg".into(),
            size: 48,
            thumbs: None,
            video_thumbs: None,
            dc_id: 2,
            attributes: vec![enums::DocumentAttribute::Audio(Box::new(
                types::DocumentAttributeAudio {
                    voice: true,
                    duration: 12,
                    title: None,
                    performer: None,
                    waveform: Some(vec![0x55; 16]),
                },
            ))],
        }))),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds,
    }))
}

fn round_video_media(doc_id: i64, ttl_seconds: Option<i32>) -> enums::MessageMedia {
    enums::MessageMedia::Document(Box::new(types::MessageMediaDocument {
        nopremium: false,
        spoiler: false,
        video: true,
        round: true,
        voice: false,
        document: Some(enums::Document::Document(Box::new(types::Document {
            id: doc_id,
            access_hash: 707,
            file_reference: vec![7, 8, 9],
            date: 1_700_000_100,
            mime_type: "video/mp4".into(),
            size: 64,
            thumbs: None,
            video_thumbs: None,
            dc_id: 2,
            attributes: vec![enums::DocumentAttribute::Video(Box::new(
                types::DocumentAttributeVideo {
                    round_message: true,
                    supports_streaming: false,
                    nosound: false,
                    duration: 8.0,
                    w: 240,
                    h: 240,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                },
            ))],
        }))),
        alt_documents: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds,
    }))
}

fn empty_notify_settings() -> types::PeerNotifySettings {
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
}

fn dialogs_reply(top_message: i32) -> Reply {
    Reply::Result(
        enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
            dialogs: vec![
                enums::Dialog::Dialog(Box::new(types::Dialog {
                    pinned: false,
                    unread_mark: false,
                    view_forum_as_messages: false,
                    spam: false,
                    peer: enums::Peer::User(types::PeerUser {
                        user_id: PEER_USER_ID,
                    }),
                    top_message,
                    read_inbox_max_id: 0,
                    read_outbox_max_id: 0,
                    unread_count: 1,
                    unread_mentions_count: 0,
                    unread_reactions_count: 0,
                    unread_poll_votes_count: 0,
                    notify_settings: empty_notify_settings(),
                    pts: None,
                    draft: None,
                    folder_id: None,
                    ttl_period: None,
                })),
                enums::Dialog::Dialog(Box::new(types::Dialog {
                    pinned: false,
                    unread_mark: false,
                    view_forum_as_messages: false,
                    spam: false,
                    peer: enums::Peer::Chat(types::PeerChat {
                        chat_id: GROUP_CHAT_ID,
                    }),
                    top_message: 1,
                    read_inbox_max_id: 0,
                    read_outbox_max_id: 0,
                    unread_count: 0,
                    unread_mentions_count: 0,
                    unread_reactions_count: 0,
                    unread_poll_votes_count: 0,
                    notify_settings: empty_notify_settings(),
                    pts: None,
                    draft: None,
                    folder_id: None,
                    ttl_period: None,
                })),
            ],
            messages: vec![],
            chats: vec![sample_group_chat(GROUP_CHAT_ID)],
            users: vec![peer_user(PEER_USER_ID, PEER_ACCESS_HASH, "Alice")],
            topics: None,
        }))
        .to_bytes(),
    )
}

fn affected_messages_reply() -> Reply {
    Reply::Result(
        types::messages::AffectedMessages {
            pts: 10,
            pts_count: 1,
        }
        .to_bytes(),
    )
}

// An older message can arrive after the recipient has opened it.
fn redeliver(app: &mut SignedIn, id: i32, media: enums::MessageMedia) {
    app.deliver(
        types::UpdateShort {
            update: enums::Update::NewMessage(types::UpdateNewMessage {
                message: base_message(id, false, true, "Earlier copy", media),
                pts: id,
                pts_count: 1,
            }),
            date: 1_700_000_000 + id,
        }
        .to_bytes(),
    );
}

fn assert_expired_after_restart(app: &mut SignedIn, ids: &[i32]) {
    // The server still supplies the older, unopened copies from GetHistory.
    app.client = crangram_client::TelegramClient::new();
    let chat = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == ids.len()));
    for &id in ids {
        let message_id = i64::from(id);
        assert!(app.client.snapshot_ref().active_messages.iter().any(|row| {
            row.id == message_id
                && matches!(
                    &row.attachment, Some(MessageAttachment::EphemeralMedia(summary))
                        if summary.lifecycle == EphemeralMediaLifecycle::Expired
                            && (!row.outgoing || summary.opened_by_recipient)
                )
        }));
        app.client
            .dispatch(ClientCommand::OpenEphemeralMedia { chat, message_id });
        app.client.tick();
        assert!(app.client.snapshot_ref().ephemeral_viewer.is_none());
    }
}

#[test]
fn view_once_photo_read_expire_no_disk_cache_and_export_forward_blocked() {
    let get_file_count = Arc::new(Mutex::new(0usize));
    let read_contents_ids = Arc::new(Mutex::new(Vec::<i32>::new()));
    let forward_count = Arc::new(Mutex::new(0usize));

    let gf_c = Arc::clone(&get_file_count);
    let rc_c = Arc::clone(&read_contents_ids);
    let fw_c = Arc::clone(&forward_count);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return dialogs_reply(VIEW_ONCE_PHOTO_MSG);
        }
        if GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![base_message(
                        VIEW_ONCE_PHOTO_MSG,
                        false,
                        true,
                        "Secret sunset",
                        photo_media(5001, Some(VIEW_ONCE_TTL_SECONDS)),
                    )],
                    topics: vec![],
                    chats: vec![],
                    users: vec![peer_user(PEER_USER_ID, PEER_ACCESS_HASH, "Alice")],
                }))
                .to_bytes(),
            );
        }
        if GetFile::from_bytes(body).is_ok() {
            *lock(&gf_c) += 1;
            return Reply::Result(
                enums::upload::File::File(types::upload::File {
                    r#type: enums::storage::FileType::FileJpeg(types::storage::FileJpeg),
                    mtime: 1_700_000_100,
                    bytes: vec![0xFF, 0xD8, 0xFF, 0xD9, 0x42, 0x43],
                })
                .to_bytes(),
            );
        }
        if let Ok(req) = ReadMessageContents::from_bytes(body) {
            lock(&rc_c).extend(req.id);
            return affected_messages_reply();
        }
        if ForwardMessages::from_bytes(body).is_ok() {
            *lock(&fw_c) += 1;
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_110,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        Reply::unknown()
    });

    let peer = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(ClientCommand::OpenChat(Some(peer)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == i64::from(VIEW_ONCE_PHOTO_MSG))
    }));

    // Incoming view-once photo is protected, unopened, hides caption in bubble, and never auto-downloads.
    {
        let snap = app.client.snapshot_ref();
        let msg = snap
            .active_messages
            .iter()
            .find(|m| m.id == i64::from(VIEW_ONCE_PHOTO_MSG))
            .expect("view-once message loaded");
        assert!(msg.protected);
        assert!(msg.text.is_empty(), "caption must stay hidden before open");
        let Some(MessageAttachment::EphemeralMedia(summary)) = &msg.attachment else {
            panic!("expected EphemeralMedia attachment");
        };
        assert_eq!(summary.kind, EphemeralMediaKind::Photo);
        assert_eq!(summary.mode, EphemeralMediaMode::ViewOnce);
        assert_eq!(summary.lifecycle, EphemeralMediaLifecycle::Unopened);
        assert_eq!(summary.caption, "Secret sunset");
        assert_eq!(
            *lock(&get_file_count),
            0,
            "must not auto-download view-once photo"
        );
    }

    // Export and forward must both be blocked.
    app.client.dispatch(ClientCommand::RequestExportMedia {
        chat: peer,
        message_id: i64::from(VIEW_ONCE_PHOTO_MSG),
    });
    app.client.dispatch(ClientCommand::ForwardMessage {
        source: peer,
        message_id: VIEW_ONCE_PHOTO_MSG,
        destination: ChatId::Group(GROUP_CHAT_ID),
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().pending_export.is_none());
    assert_eq!(*lock(&forward_count), 0);

    // Open view-once photo: downloads into RAM only and fires messages.readMessageContents.
    app.client.dispatch(ClientCommand::OpenEphemeralMedia {
        chat: peer,
        message_id: i64::from(VIEW_ONCE_PHOTO_MSG),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .ephemeral_viewer
            .as_ref()
            .is_some_and(|v| !v.loading && v.media_bytes.is_some())
    }));
    assert!(app.tick_until(|_| lock(&read_contents_ids).contains(&VIEW_ONCE_PHOTO_MSG)));
    assert_eq!(*lock(&get_file_count), 1);

    // Verify ZERO bytes were written to persistent blob_store disk cache.
    let eph_key = format!("ephemeral_{}_{VIEW_ONCE_PHOTO_MSG}", peer.stable_key());
    let cloud_key = format!("cloud_{}_{VIEW_ONCE_PHOTO_MSG}", peer.stable_key());
    let photo_key = format!("photo_{}_{VIEW_ONCE_PHOTO_MSG}_5001_x", peer.stable_key());
    assert_eq!(load_media(&eph_key).unwrap(), None);
    assert_eq!(load_media(&cloud_key).unwrap(), None);
    assert_eq!(load_media(&photo_key).unwrap(), None);

    // Closing the viewer expires the message, purges viewer bytes, and prevents any reopen.
    app.client.dispatch(ClientCommand::CloseEphemeralMedia);
    app.client.tick();
    assert!(app.client.snapshot_ref().ephemeral_viewer.is_none());
    {
        let snap = app.client.snapshot_ref();
        let msg = snap
            .active_messages
            .iter()
            .find(|m| m.id == i64::from(VIEW_ONCE_PHOTO_MSG))
            .expect("message retained");
        let Some(MessageAttachment::EphemeralMedia(summary)) = &msg.attachment else {
            panic!("expected EphemeralMedia attachment");
        };
        assert_eq!(summary.lifecycle, EphemeralMediaLifecycle::Expired);
    }

    redeliver(
        &mut app,
        VIEW_ONCE_PHOTO_MSG,
        photo_media(5001, Some(VIEW_ONCE_TTL_SECONDS)),
    );
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|row| row.id == i64::from(VIEW_ONCE_PHOTO_MSG)
                && matches!(
                    &row.attachment, Some(MessageAttachment::EphemeralMedia(summary))
                    if summary.lifecycle == EphemeralMediaLifecycle::Expired
                ))
    );
    // Attempt to reopen expired view-once photo must fail without another upload.getFile.
    app.client.dispatch(ClientCommand::OpenEphemeralMedia {
        chat: peer,
        message_id: i64::from(VIEW_ONCE_PHOTO_MSG),
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().ephemeral_viewer.is_none());
    assert_expired_after_restart(&mut app, &[VIEW_ONCE_PHOTO_MSG]);
    assert_eq!(*lock(&get_file_count), 1);
}

#[test]
fn one_time_voice_and_round_video_playback_expiry_and_cross_device_sync() {
    let get_file_count = Arc::new(Mutex::new(0usize));
    let gf_c = Arc::clone(&get_file_count);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return dialogs_reply(OUTGOING_VIEW_ONCE_MSG);
        }
        if GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![
                        base_message(
                            ONE_TIME_VOICE_MSG,
                            false,
                            true,
                            "",
                            voice_media(6001, Some(VIEW_ONCE_TTL_SECONDS)),
                        ),
                        base_message(
                            ONE_TIME_ROUND_VIDEO_MSG,
                            false,
                            true,
                            "",
                            round_video_media(6002, Some(VIEW_ONCE_TTL_SECONDS)),
                        ),
                        base_message(
                            OUTGOING_VIEW_ONCE_MSG,
                            true,
                            true,
                            "",
                            photo_media(6003, Some(VIEW_ONCE_TTL_SECONDS)),
                        ),
                    ],
                    topics: vec![],
                    chats: vec![],
                    users: vec![peer_user(PEER_USER_ID, PEER_ACCESS_HASH, "Alice")],
                }))
                .to_bytes(),
            );
        }
        if GetFile::from_bytes(body).is_ok() {
            *lock(&gf_c) += 1;
            return Reply::Result(
                enums::upload::File::File(types::upload::File {
                    r#type: enums::storage::FileType::FileUnknown(types::storage::FileUnknown),
                    mtime: 1_700_000_100,
                    bytes: vec![0x4F, 0x67, 0x67, 0x53, 0x00, 0x02],
                })
                .to_bytes(),
            );
        }
        if ReadMessageContents::from_bytes(body).is_ok() {
            // Deliver UpdateReadMessagesContents echo for the active voice note AND
            // cross-device read for the unopened round video + outgoing photo.
            let update = enums::Updates::Updates(Box::new(types::Updates {
                updates: vec![enums::Update::ReadMessagesContents(Box::new(
                    types::UpdateReadMessagesContents {
                        messages: vec![
                            ONE_TIME_VOICE_MSG,
                            ONE_TIME_ROUND_VIDEO_MSG,
                            OUTGOING_VIEW_ONCE_MSG,
                        ],
                        pts: 12,
                        pts_count: 1,
                        date: Some(1_700_000_200),
                    },
                ))],
                users: vec![],
                chats: vec![],
                date: 1_700_000_200,
                seq: 2,
            }))
            .to_bytes();
            return Reply::UpdateAndResult(
                update,
                types::messages::AffectedMessages {
                    pts: 12,
                    pts_count: 1,
                }
                .to_bytes(),
            );
        }
        Reply::unknown()
    });

    let peer = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(ClientCommand::OpenChat(Some(peer)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 3));

    // Sender cannot reopen their own outgoing view-once photo.
    app.client.dispatch(ClientCommand::OpenEphemeralMedia {
        chat: peer,
        message_id: i64::from(OUTGOING_VIEW_ONCE_MSG),
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().ephemeral_viewer.is_none());

    // Open one-time voice note; echo UpdateReadMessagesContents must NOT interrupt playback,
    // while cross-device read expires the unopened round video and marks outgoing photo Opened.
    app.client.dispatch(ClientCommand::OpenEphemeralMedia {
        chat: peer,
        message_id: i64::from(ONE_TIME_VOICE_MSG),
    });
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        let voice_open = snap.ephemeral_viewer.as_ref().is_some_and(|v| {
            v.message_id == i64::from(ONE_TIME_VOICE_MSG) && v.media_bytes.is_some()
        });
        let round_expired = snap.active_messages.iter().any(|m| {
            m.id == i64::from(ONE_TIME_ROUND_VIDEO_MSG)
                && matches!(
                    &m.attachment,
                    Some(MessageAttachment::EphemeralMedia(s))
                        if s.lifecycle == EphemeralMediaLifecycle::Expired
                )
        });
        let outgoing_opened = snap.active_messages.iter().any(|m| {
            m.id == i64::from(OUTGOING_VIEW_ONCE_MSG)
                && matches!(
                    &m.attachment,
                    Some(MessageAttachment::EphemeralMedia(s))
                        if s.opened_by_recipient && s.lifecycle == EphemeralMediaLifecycle::Expired
                )
        });
        voice_open && round_expired && outgoing_opened
    }));

    redeliver(
        &mut app,
        ONE_TIME_VOICE_MSG,
        voice_media(6001, Some(VIEW_ONCE_TTL_SECONDS)),
    );
    redeliver(
        &mut app,
        ONE_TIME_ROUND_VIDEO_MSG,
        round_video_media(6002, Some(VIEW_ONCE_TTL_SECONDS)),
    );
    for (id, expected) in [
        (ONE_TIME_VOICE_MSG, EphemeralMediaLifecycle::Active),
        (ONE_TIME_ROUND_VIDEO_MSG, EphemeralMediaLifecycle::Expired),
    ] {
        assert!(
            app.client
                .snapshot_ref()
                .active_messages
                .iter()
                .any(|row| row.id == i64::from(id)
                    && matches!(&row.attachment, Some(MessageAttachment::EphemeralMedia(summary))
                if summary.lifecycle == expected))
        );
    }
    // Update playback progress, then finish playback -> expires and purges viewer.
    app.client
        .dispatch(ClientCommand::UpdateEphemeralPlaybackProgress {
            chat: peer,
            message_id: i64::from(ONE_TIME_VOICE_MSG),
            progress: 0.65,
        });
    app.client.tick();
    assert!(
        (app.client
            .snapshot_ref()
            .ephemeral_viewer
            .as_ref()
            .expect("viewer open")
            .playback_progress
            - 0.65)
            .abs()
            < 0.01
    );

    app.client.dispatch(ClientCommand::FinishEphemeralPlayback {
        chat: peer,
        message_id: i64::from(ONE_TIME_VOICE_MSG),
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().ephemeral_viewer.is_none());
    let voice_expired = app.client.snapshot_ref().active_messages.iter().any(|m| {
        m.id == i64::from(ONE_TIME_VOICE_MSG)
            && matches!(
                &m.attachment,
                Some(MessageAttachment::EphemeralMedia(s))
                    if s.lifecycle == EphemeralMediaLifecycle::Expired
            )
    });
    assert!(voice_expired);

    // Zero bytes cached on disk for the voice note.
    let eph_key = format!("ephemeral_{}_{ONE_TIME_VOICE_MSG}", peer.stable_key());
    assert_eq!(load_media(&eph_key).unwrap(), None);
    assert_expired_after_restart(
        &mut app,
        &[
            ONE_TIME_VOICE_MSG,
            ONE_TIME_ROUND_VIDEO_MSG,
            OUTGOING_VIEW_ONCE_MSG,
        ],
    );
    assert_eq!(*lock(&get_file_count), 1);
}

#[derive(Debug, PartialEq, Eq)]
struct SentEphemeralRecord {
    ttl_seconds: Option<i32>,
    round: bool,
    noforwards: bool,
}

#[test]
fn timed_photo_expires_and_outgoing_ephemeral_media_sends_ttl_without_disk_cache() {
    let sent_media: Arc<Mutex<Vec<SentEphemeralRecord>>> = Arc::new(Mutex::new(Vec::new()));
    let sm_c = Arc::clone(&sent_media);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return dialogs_reply(TIMED_PHOTO_MSG);
        }
        if GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![base_message(
                        TIMED_PHOTO_MSG,
                        false,
                        true,
                        "",
                        photo_media(7001, Some(1)),
                    )],
                    topics: vec![],
                    chats: vec![],
                    users: vec![peer_user(PEER_USER_ID, PEER_ACCESS_HASH, "Alice")],
                }))
                .to_bytes(),
            );
        }
        if GetFile::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::upload::File::File(types::upload::File {
                    r#type: enums::storage::FileType::FileJpeg(types::storage::FileJpeg),
                    mtime: 1_700_000_100,
                    bytes: vec![0xFF, 0xD8, 0xFF, 0xD9],
                })
                .to_bytes(),
            );
        }
        if ReadMessageContents::from_bytes(body).is_ok() {
            return affected_messages_reply();
        }
        if SaveFilePart::from_bytes(body).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = SendMedia::from_bytes(body) {
            let (ttl, round) = match &req.media {
                enums::InputMedia::UploadedPhoto(p) => {
                    let Some(enums::InputReplyTo::Message(header)) = &req.reply_to else {
                        panic!("disappearing photo lost its reply")
                    };
                    assert_eq!(header.reply_to_msg_id, 77);
                    assert_eq!(header.quote_offset, Some(3));
                    assert_eq!(header.quote_text.as_deref(), Some("notes"));
                    (p.ttl_seconds, false)
                }
                enums::InputMedia::UploadedDocument(d) => {
                    let is_round = d.attributes.iter().any(
                        |a| matches!(a, enums::DocumentAttribute::Video(v) if v.round_message),
                    );
                    (d.ttl_seconds, is_round)
                }
                _ => (None, false),
            };
            lock(&sm_c).push(SentEphemeralRecord {
                ttl_seconds: ttl,
                round,
                noforwards: req.noforwards,
            });
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_300,
                    seq: 3,
                }))
                .to_bytes(),
            );
        }
        Reply::unknown()
    });

    let peer = ChatId::User(PEER_USER_ID);
    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    app.client.dispatch(ClientCommand::OpenChat(Some(peer)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == i64::from(TIMED_PHOTO_MSG))
    }));

    // Open 1-second self-destructing photo and verify automatic expiry closes viewer.
    app.client.dispatch(ClientCommand::OpenEphemeralMedia {
        chat: peer,
        message_id: i64::from(TIMED_PHOTO_MSG),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .ephemeral_viewer
            .as_ref()
            .is_some_and(|v| !v.loading && v.remaining_secs == Some(1))
    }));
    assert!(
        app.tick_until(|c| c.snapshot_ref().ephemeral_viewer.is_none()),
        "timed photo must automatically expire after 1s"
    );

    // Reject sending view-once media to a group chat (never silently downgrade).
    app.client
        .dispatch(ClientCommand::SendEphemeralMedia(EphemeralMediaSend {
            reply: None,
            chat: ChatId::Group(GROUP_CHAT_ID),
            file_name: "nope.jpg".into(),
            mime_type: "image/jpeg".into(),
            bytes: vec![0xFF, 0xD8, 0xFF, 0xD9],
            caption: String::new(),
            mode: EphemeralMediaMode::ViewOnce,
            video_shape: EphemeralVideoShape::Standard,
        }));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|s| s.contains("private chats"))
    );
    assert!(lock(&sent_media).is_empty());

    for mode in [
        EphemeralMediaMode::ViewOnce,
        EphemeralMediaMode::TimedSecs(30),
    ] {
        app.client
            .dispatch(ClientCommand::SendEphemeralMedia(EphemeralMediaSend {
                reply: Some(crangram_client::AttachmentReply {
                    message_id: 77,
                    quote: crangram_client::MessageQuote::selected("🦀 notes", &[], 5, 10),
                }),
                chat: peer,
                file_name: "once.jpg".into(),
                mime_type: "image/jpeg".into(),
                bytes: vec![0xFF, 0xD8, 0xFF, 0xD9],
                caption: "peek".into(),
                mode,
                video_shape: EphemeralVideoShape::Standard,
            }));
    }
    app.client
        .dispatch(ClientCommand::SendEphemeralMedia(EphemeralMediaSend {
            reply: None,
            chat: peer,
            file_name: "round.mp4".into(),
            mime_type: "video/mp4".into(),
            bytes: vec![0x00, 0x00, 0x00, 0x18],
            caption: String::new(),
            mode: EphemeralMediaMode::ViewOnce,
            video_shape: EphemeralVideoShape::Round,
        }));
    assert!(app.tick_until(|_| lock(&sent_media).len() == 3));

    let recorded = lock(&sent_media);
    assert!(recorded.contains(&SentEphemeralRecord {
        ttl_seconds: Some(30),
        round: false,
        noforwards: true,
    }));
    assert!(recorded.contains(&SentEphemeralRecord {
        ttl_seconds: Some(VIEW_ONCE_TTL_SECONDS),
        round: false,
        noforwards: true,
    }));
    assert!(recorded.contains(&SentEphemeralRecord {
        ttl_seconds: Some(VIEW_ONCE_TTL_SECONDS),
        round: true,
        noforwards: true,
    }));

    // Verify optimistic outgoing ephemeral messages were NOT written to disk cache.
    for msg in &app.client.snapshot_ref().active_messages {
        if msg.outgoing {
            let cloud_key = format!("cloud_{}_{}", peer.stable_key(), msg.id);
            assert_eq!(load_media(&cloud_key).unwrap(), None);
        }
    }
}

#[test]
fn saved_messages_rejects_expiring_uploads_before_creating_a_local_copy() {
    let chat = ChatId::User(super::support::ACCOUNT);
    let mut app = SignedIn::new(|_| Reply::Silence);
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    for mode in [
        EphemeralMediaMode::ViewOnce,
        EphemeralMediaMode::TimedSecs(15),
    ] {
        app.client
            .dispatch(ClientCommand::SendEphemeralMedia(EphemeralMediaSend {
                reply: None,
                chat,
                file_name: "note.jpg".into(),
                mime_type: "image/jpeg".into(),
                bytes: vec![0xff, 0xd8, 0xff, 0xd9],
                caption: String::new(),
                mode,
                video_shape: EphemeralVideoShape::Standard,
            }));
        app.client.tick();
        let view = app.client.snapshot();
        assert!(view.active_messages.is_empty());
        assert!(
            view.status_banner
                .as_deref()
                .is_some_and(|line| line.contains("private chats"))
        );
    }
}
