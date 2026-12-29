//! Exercises multi-destination forwarding, optional comments, author/caption toggles,
//! album grouping preservation, and partial failure reporting through `FakeDc`.

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, ForwardBatch, ForwardOptions};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn};

const DEST_A: ChatId = ChatId::User(88);
const DEST_B: ChatId = ChatId::User(89);

fn user(id: i64, first_name: &str) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: id == 5,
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
        access_hash: Some(id * 17),
        first_name: Some(first_name.to_owned()),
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

fn dialog_for(user_id: i64, top_message: i32) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: enums::Peer::User(types::PeerUser { user_id }),
        top_message,
        read_inbox_max_id: top_message,
        read_outbox_max_id: top_message,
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
        folder_id: Some(0),
        ttl_period: None,
    }))
}

fn make_message(
    id: i32,
    text: &str,
    grouped_id: Option<i64>,
    media: Option<enums::MessageMedia>,
) -> enums::Message {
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
        noforwards: false,
        invert_media: false,
        offline: false,
        video_processing_pending: false,
        paid_suggested_post_stars: false,
        paid_suggested_post_ton: false,
        id,
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: 77 })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_000 + id,
        message: text.to_owned(),
        media,
        reply_markup: None,
        entities: None,
        views: None,
        forwards: None,
        replies: None,
        edit_date: None,
        post_author: None,
        grouped_id,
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
}

fn photo_media(photo_id: i64) -> enums::MessageMedia {
    enums::MessageMedia::Photo(types::MessageMediaPhoto {
        spoiler: false,
        live_photo: false,
        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
            has_stickers: false,
            id: photo_id,
            access_hash: photo_id * 3,
            file_reference: vec![1, 2, 3],
            date: 1_700_000_000,
            sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                r#type: "m".to_owned(),
                w: 320,
                h: 240,
                size: 1024,
            }))],
            video_sizes: None,
            dc_id: 2,
        }))),
        video: None,
        ttl_seconds: None,
    })
}

fn poll_media(poll_id: i64) -> enums::MessageMedia {
    enums::MessageMedia::Poll(Box::new(types::MessageMediaPoll {
        poll: types::Poll {
            id: poll_id,
            closed: false,
            public_voters: false,
            multiple_choice: false,
            quiz: false,
            open_answers: false,
            revoting_disabled: false,
            shuffle_answers: false,
            hide_results_until_close: false,
            creator: false,
            subscribers_only: false,
            question: types::TextWithEntities {
                text: "Vote?".to_owned(),
                entities: Vec::new(),
            },
            answers: vec![enums::PollAnswer::PollAnswer(Box::new(types::PollAnswer {
                text: types::TextWithEntities {
                    text: "Yes".to_owned(),
                    entities: Vec::new(),
                },
                option: b"0".to_vec(),
                media: None,
                added_by: None,
                date: None,
            }))],
            close_period: None,
            close_date: None,
            countries_iso2: None,
            hash: 0,
        },
        results: Box::new(types::PollResults {
            min: false,
            has_unread_votes: false,
            can_view_stats: false,
            results: None,
            total_voters: Some(0),
            recent_voters: None,
            solution: None,
            solution_entities: None,
            solution_media: None,
        }),
        attached_media: None,
    }))
}

fn empty_updates() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: Vec::new(),
        users: Vec::new(),
        chats: Vec::new(),
        date: 1_700_000_500,
        seq: 1,
    }))
    .to_bytes()
}

fn dialogs_reply() -> Vec<u8> {
    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
        dialogs: vec![dialog_for(77, 21), dialog_for(88, 1), dialog_for(89, 1)],
        messages: vec![
            make_message(21, "Latest", None, None),
            make_message(1, "Hi", None, None),
        ],
        topics: None,
        chats: Vec::new(),
        users: vec![
            user(5, "Me"),
            user(77, "Source"),
            user(88, "Alice"),
            user(89, "Bob"),
        ],
    }))
    .to_bytes()
}

fn history_reply() -> Vec<u8> {
    enums::messages::Messages::Messages(Box::new(types::messages::Messages {
        messages: vec![
            make_message(10, "Sunset", Some(999), Some(photo_media(1))),
            make_message(11, "", Some(999), Some(photo_media(2))),
            make_message(12, "", Some(999), Some(photo_media(3))),
            make_message(20, "", None, Some(poll_media(777))),
            make_message(21, "Plain text", None, None),
        ],
        topics: Vec::new(),
        chats: Vec::new(),
        users: vec![user(5, "Me"), user(77, "Source")],
    }))
    .to_bytes()
}

fn input_peer_user_id(peer: &enums::InputPeer) -> Option<i64> {
    match peer {
        enums::InputPeer::User(u) => Some(u.user_id),
        _ => None,
    }
}

#[test]
fn multi_destination_forward_sends_comment_options_and_preserves_albums() {
    let comments = Arc::new(Mutex::new(Vec::<(Option<i64>, String, usize)>::new()));
    let comments_dc = Arc::clone(&comments);
    let forwards = Arc::new(Mutex::new(Vec::<(Option<i64>, Vec<i32>, bool, bool)>::new()));
    let forwards_dc = Arc::clone(&forwards);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: Vec::new(),
                    messages: Vec::new(),
                    topics: None,
                    chats: Vec::new(),
                    users: Vec::new(),
                }));
                return Reply::Result(empty.to_bytes());
            }
            return Reply::Result(dialogs_reply());
        }
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(history_reply());
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(body) {
            comments_dc.lock().expect("lock").push((
                input_peer_user_id(&req.peer),
                req.message,
                req.entities.as_ref().map_or(0, Vec::len),
            ));
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = functions::messages::ForwardMessages::from_bytes(body) {
            forwards_dc.lock().expect("lock").push((
                input_peer_user_id(&req.to_peer),
                req.id,
                req.drop_author,
                req.drop_media_captions,
            ));
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        let snap = c.snapshot();
        snap.dialogs.len() >= 3 && snap.active_messages.len() >= 5
    }));

    // Select only message 10 from the 3-photo album; pass duplicate + secret chat destinations;
    // request drop_media_captions without drop_author to verify normalization.
    app.client
        .dispatch(ClientCommand::ForwardBatch(ForwardBatch {
            source: CHAT,
            message_ids: vec![10],
            destinations: vec![DEST_A, ChatId::Secret(4), DEST_B, DEST_A],
            comment: "**Check** these photos".into(),
            options: ForwardOptions {
                drop_author: false,
                drop_media_captions: true,
                preserve_albums: true,
            },
        }));

    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b == "Forwarded 3 messages to 2 chats")
    }));

    let sent_comments = comments.lock().expect("lock");
    assert_eq!(sent_comments.len(), 2);
    assert_eq!(sent_comments[0], (Some(88), "Check these photos".into(), 1));
    assert_eq!(sent_comments[1], (Some(89), "Check these photos".into(), 1));

    let sent_forwards = forwards.lock().expect("lock");
    assert_eq!(sent_forwards.len(), 2);
    assert_eq!(sent_forwards[0], (Some(88), vec![10, 11, 12], true, true));
    assert_eq!(sent_forwards[1], (Some(89), vec![10, 11, 12], true, true));
}

#[test]
fn forward_respects_author_caption_permissions_and_partial_failure_summary() {
    let forwards = Arc::new(Mutex::new(Vec::<(Option<i64>, Vec<i32>, bool, bool)>::new()));
    let forwards_dc = Arc::clone(&forwards);

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: Vec::new(),
                    messages: Vec::new(),
                    topics: None,
                    chats: Vec::new(),
                    users: Vec::new(),
                }));
                return Reply::Result(empty.to_bytes());
            }
            return Reply::Result(dialogs_reply());
        }
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(history_reply());
        }
        if let Ok(req) = functions::messages::ForwardMessages::from_bytes(body) {
            let target = input_peer_user_id(&req.to_peer);
            forwards_dc.lock().expect("lock").push((
                target,
                req.id,
                req.drop_author,
                req.drop_media_captions,
            ));
            if target == Some(89) {
                return Reply::Error(403, "CHAT_WRITE_FORBIDDEN".to_owned());
            }
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        let snap = c.snapshot();
        snap.dialogs.len() >= 3 && snap.active_messages.len() >= 5
    }));

    // Poll forward strips disallowed drop_author / drop_media_captions flags.
    app.client
        .dispatch(ClientCommand::ForwardBatch(ForwardBatch {
            source: CHAT,
            message_ids: vec![20],
            destinations: vec![DEST_A],
            comment: String::new(),
            options: ForwardOptions {
                drop_author: true,
                drop_media_captions: true,
                preserve_albums: true,
            },
        }));
    assert!(app.tick_until(|c| c.snapshot().status_banner.as_deref() == Some("Message forwarded")));

    // Plain text forward allows drop_author, strips drop_media_captions, and summarizes partial failure.
    app.client.dispatch(ClientCommand::DismissBanner);
    app.client.tick();
    app.client
        .dispatch(ClientCommand::ForwardBatch(ForwardBatch {
            source: CHAT,
            message_ids: vec![21],
            destinations: vec![DEST_A, DEST_B],
            comment: String::new(),
            options: ForwardOptions {
                drop_author: true,
                drop_media_captions: true,
                preserve_albums: true,
            },
        }));
    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b == "Forwarded to 1 of 2 chats (1 failed)")
    }));

    let sent = forwards.lock().expect("lock");
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], (Some(88), vec![20], false, false));
    assert_eq!(sent[1], (Some(88), vec![21], true, false));
    assert_eq!(sent[2], (Some(89), vec![21], true, false));
}
