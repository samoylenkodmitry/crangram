//! Integration tests for CranGram's Watch Companion wire codec, sync snapshot
//! generation, and watch-to-phone reply / mark-read / sync-request handling.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, WATCH_PATH_MARK_READ, WATCH_PATH_REPLY, WATCH_PATH_REQUEST_SYNC,
    WatchChatSummary, WatchLinkAvailability, WatchPeerSummary, WatchSyncMode, WatchSyncPayload,
    decode_watch_command, decode_watch_sync, encode_watch_mark_read, encode_watch_reply,
    encode_watch_sync,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{GetDialogs, ReadHistory, SendMessage},
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

#[test]
fn watch_companion_wire_round_trips_and_handles_reply_mark_read_and_sync() {
    // 1. Verify binary codec round-trip for sync snapshot and commands.
    let sample = WatchSyncPayload {
        total_unread: 4,
        synced_at_secs: 1_770_000_000,
        chats: vec![WatchChatSummary {
            chat: ChatId::User(42),
            title: "Alice".into(),
            preview: "Are you free?".into(),
            unread_count: 2,
            last_message_id: 101,
            muted: false,
            timestamp_label: "14:20".into(),
        }],
        quick_replies: vec!["On my way".into(), "OK 👍".into()],
    };
    let encoded = encode_watch_sync(&sample);
    let decoded = decode_watch_sync(&encoded).expect("valid sync packet");
    assert_eq!(decoded, sample);
    assert!(decode_watch_sync(b"bad").is_err());

    let reply_bytes = encode_watch_reply(ChatId::User(42), "  On my way  ");
    assert_eq!(
        decode_watch_command(WATCH_PATH_REPLY, &reply_bytes).expect("valid reply"),
        crangram_client::WatchCommand::Reply {
            chat: ChatId::User(42),
            text: "On my way".into(),
        }
    );
    let read_bytes = encode_watch_mark_read(ChatId::User(42), 101);
    assert_eq!(
        decode_watch_command(WATCH_PATH_MARK_READ, &read_bytes).expect("valid mark read"),
        crangram_client::WatchCommand::MarkRead {
            chat: ChatId::User(42),
            max_id: 101,
        }
    );

    // 2. Verify live TelegramClient builds sync snapshot and dispatches watch RPCs.
    let sent_texts = Arc::new(Mutex::new(Vec::<String>::new()));
    let read_max_ids = Arc::new(Mutex::new(Vec::<i32>::new()));
    let sent_dc = Arc::clone(&sent_texts);
    let read_dc = Arc::clone(&read_max_ids);

    let mut s = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: Vec::new(),
                        messages: Vec::new(),
                        topics: None,
                        chats: Vec::new(),
                        users: Vec::new(),
                    }))
                    .to_bytes(),
                );
            }
            let user = enums::User::User(Box::new(types::User {
                self_: false,
                contact: true,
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
                stories_unavailable: true,
                contact_require_premium: false,
                bot_business: false,
                bot_has_main_app: false,
                bot_forum_view: false,
                bot_forum_can_manage_topics: false,
                bot_can_manage_bots: false,
                bot_guestchat: false,
                bot_guard: false,
                bot_forum_sidebar: false,
                id: 42,
                access_hash: Some(777),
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
            }));
            let msg = enums::Message::Message(Box::new(types::Message {
                out: false,
                mentioned: false,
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
                id: 101,
                from_id: Some(enums::Peer::User(types::PeerUser { user_id: 42 })),
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::User(types::PeerUser { user_id: 42 }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                reply_to: None,
                date: 1_770_000_000,
                message: "Ping from Alice".into(),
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
            }));
            let dialog = enums::Dialog::Dialog(Box::new(types::Dialog {
                pinned: false,
                unread_mark: false,
                view_forum_as_messages: false,
                spam: false,
                peer: enums::Peer::User(types::PeerUser { user_id: 42 }),
                top_message: 101,
                read_inbox_max_id: 100,
                read_outbox_max_id: 0,
                unread_count: 1,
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
            }));
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![dialog],
                    messages: vec![msg],
                    topics: None,
                    chats: Vec::new(),
                    users: vec![user],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = SendMessage::from_bytes(query) {
            lock(&sent_dc).push(req.message);
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: Vec::new(),
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_770_000_005,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = ReadHistory::from_bytes(query) {
            lock(&read_dc).push(req.max_id);
            return Reply::Result(
                types::messages::AffectedMessages {
                    pts: 1,
                    pts_count: 1,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::RefreshDialogs);
    assert!(s.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));

    s.client.dispatch(ClientCommand::UpdateWatchCompanionPeers {
        availability: WatchLinkAvailability::Available,
        peers: vec![WatchPeerSummary {
            id: "watch-1".into(),
            name: "Pixel Watch 3".into(),
            has_app: true,
        }],
    });
    s.client
        .dispatch(ClientCommand::SetWatchSyncMode(WatchSyncMode::Enabled));
    s.client.dispatch(ClientCommand::SyncWatchCompanion);
    assert!(s.tick_until(|c| c.snapshot_ref().watch_companion.pending_push.is_some()));
    let push = s
        .client
        .snapshot_ref()
        .watch_companion
        .pending_push
        .clone()
        .expect("queued watch sync");
    let decoded_push = decode_watch_sync(push.payload_bytes.as_slice()).expect("valid queued sync");
    assert_eq!(decoded_push.total_unread, 1);
    assert_eq!(decoded_push.chats.len(), 1);
    assert_eq!(decoded_push.chats[0].title, "Alice");

    // Incoming quick reply from watch sends Telegram SendMessage RPC.
    s.client.dispatch(ClientCommand::HandleWatchIncoming {
        peer: "watch-1".into(),
        path: WATCH_PATH_REPLY.into(),
        data: encode_watch_reply(ChatId::User(42), "On my way"),
    });
    assert!(s.tick_until(|_| lock(&sent_texts).iter().any(|t| t == "On my way")));

    // Incoming mark-read from watch sends Telegram ReadHistory RPC.
    s.client.dispatch(ClientCommand::HandleWatchIncoming {
        peer: "watch-1".into(),
        path: WATCH_PATH_MARK_READ.into(),
        data: encode_watch_mark_read(ChatId::User(42), 101),
    });
    assert!(s.tick_until(|_| lock(&read_max_ids).contains(&101)));

    // Incoming sync request queues a targeted refresh for that watch peer.
    s.client.dispatch(ClientCommand::HandleWatchIncoming {
        peer: "watch-1".into(),
        path: WATCH_PATH_REQUEST_SYNC.into(),
        data: Vec::new(),
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .watch_companion
            .pending_push
            .as_ref()
            .is_some_and(|p| p.target_peer.as_deref() == Some("watch-1"))
    }));
}
