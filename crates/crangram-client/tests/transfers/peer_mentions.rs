//! Exercises peer-backed user mentions (`inputMessageEntityMentionName` / `messageEntityMentionName`)
//! across non-contact chat participants, drafts, sends, and message edits (`M19`).

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, SendDeliveryMode, TextStyleKind, parse_markdown};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn};

fn user_without_username(id: i64, first_name: &str, last_name: &str) -> enums::User {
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
        access_hash: Some(id * 100 + 7),
        first_name: Some(first_name.to_owned()),
        last_name: Some(last_name.to_owned()),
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

fn megagroup_chat(id: i64, title: &str) -> enums::Chat {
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
        access_hash: Some(id * 41),
        title: title.to_owned(),
        username: None,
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

fn mention_message(
    group_id: i64,
    id: i32,
    text: &str,
    offset: i32,
    length: i32,
    uid: i64,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: true,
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
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: 5 })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::Channel(types::PeerChannel {
            channel_id: group_id,
        }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_100 + id,
        message: text.to_owned(),
        media: None,
        reply_markup: None,
        entities: Some(vec![enums::MessageEntity::MentionName(
            types::MessageEntityMentionName {
                offset,
                length,
                user_id: uid,
            },
        )]),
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
}

fn extract_input_mention(
    entities: &Option<Vec<enums::MessageEntity>>,
) -> Option<(i32, i32, i64, i64)> {
    entities.as_ref()?.iter().find_map(|e| match e {
        enums::MessageEntity::InputMessageEntityMentionName(m) => match &m.user_id {
            enums::InputUser::InputUser(u) => Some((m.offset, m.length, u.user_id, u.access_hash)),
            _ => None,
        },
        _ => None,
    })
}

#[test]
fn peer_backed_mention_round_trips_through_participants_drafts_sends_and_edits() {
    const GROUP_ID: i64 = 850;
    const NADIA_ID: i64 = 901;
    let group_chat = ChatId::Channel(GROUP_ID);

    let draft_reqs = Arc::new(Mutex::new(
        Vec::<(String, Option<(i32, i32, i64, i64)>)>::new(),
    ));
    let send_reqs = Arc::new(Mutex::new(
        Vec::<(String, Option<(i32, i32, i64, i64)>)>::new(),
    ));
    let edit_reqs = Arc::new(Mutex::new(
        Vec::<(String, Option<(i32, i32, i64, i64)>)>::new(),
    ));
    let draft_dc = Arc::clone(&draft_reqs);
    let send_dc = Arc::clone(&send_reqs);
    let edit_dc = Arc::clone(&edit_reqs);

    let chats = vec![megagroup_chat(GROUP_ID, "Rust Builders")];

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetHistory::from_bytes(body) {
            if matches!(req.peer, enums::InputPeer::Channel(_)) {
                return Reply::Result(
                    types::messages::ChannelMessages {
                        inexact: false,
                        pts: 1,
                        count: 1,
                        offset_id_offset: None,
                        messages: vec![mention_message(
                            GROUP_ID,
                            100,
                            "Hi Nadia K. today",
                            3,
                            8,
                            NADIA_ID,
                        )],
                        topics: Vec::new(),
                        chats: chats.clone(),
                        users: Vec::new(),
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::Messages {
                    messages: Vec::new(),
                    topics: Vec::new(),
                    chats: chats.clone(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if functions::channels::GetParticipants::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                    types::channels::ChannelParticipants {
                        count: 1,
                        participants: vec![enums::ChannelParticipant::ChannelParticipant(
                            Box::new(types::ChannelParticipant {
                                user_id: NADIA_ID,
                                date: 1_700_000_000,
                                subscription_until_date: None,
                                rank: None,
                            }),
                        )],
                        chats: Vec::new(),
                        users: vec![user_without_username(NADIA_ID, "Nadia", "K.")],
                    },
                ))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::SaveDraft::from_bytes(body) {
            draft_dc
                .lock()
                .expect("lock")
                .push((req.message, extract_input_mention(&req.entities)));
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(body) {
            send_dc
                .lock()
                .expect("lock")
                .push((req.message, extract_input_mention(&req.entities)));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: Vec::new(),
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_700_000_200,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::EditMessage::from_bytes(body) {
            edit_dc.lock().expect("lock").push((
                req.message.unwrap_or_default(),
                extract_input_mention(&req.entities),
            ));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: Vec::new(),
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_700_000_250,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_chat == Some(CHAT)));
    app.client
        .dispatch(ClientCommand::OpenChat(Some(group_chat)));
    assert!(app.tick_until(|c| {
        c.snapshot().active_chat == Some(group_chat) && c.snapshot().active_messages.len() == 1
    }));

    // Verify incoming MessageEntity::MentionName decoded to TextStyleKind::MentionName.
    assert!(
        app.client.snapshot().active_messages[0]
            .entities
            .iter()
            .any(|s| s.kind == TextStyleKind::MentionName(NADIA_ID))
    );

    // Fetch current chat participant without username outside the contact list.
    app.client.dispatch(ClientCommand::LoadMentionCandidates {
        chat: group_chat,
        query: "nad".to_owned(),
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .active_chat_participants
            .iter()
            .any(|p| p.user_id == NADIA_ID && p.username.is_none() && p.display_name == "Nadia K.")
    }));

    // 1. Draft sync sends plain message + InputMessageEntityMentionName.
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: group_chat,
        text: format!("Ping [Nadia K.](tg://user?id={NADIA_ID}) later"),
    });
    assert!(app.tick_until(|_| !draft_reqs.lock().expect("lock").is_empty()));
    assert_eq!(
        *draft_reqs.lock().expect("lock"),
        vec![(
            "Ping Nadia K. later".to_owned(),
            Some((5, 8, NADIA_ID, NADIA_ID * 100 + 7)),
        )]
    );

    // 2. Sending encodes InputMessageEntityMentionName and drops unknown user without access_hash.
    let known = parse_markdown(&format!("Hi [Nadia K.](tg://user?id={NADIA_ID})!"));
    app.client.dispatch(ClientCommand::SendText {
        chat: group_chat,
        text: known.text,
        entities: known.entities,
        reply_to_id: None,
        quote: None,
        preview: crangram_client::LinkPreview::default(),
        delivery_mode: SendDeliveryMode::Normal,
    });
    let ghost = parse_markdown("Hello [Ghost](tg://user?id=99999)");
    app.client.dispatch(ClientCommand::SendText {
        chat: group_chat,
        text: ghost.text,
        entities: ghost.entities,
        reply_to_id: None,
        quote: None,
        preview: crangram_client::LinkPreview::default(),
        delivery_mode: SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|_| send_reqs.lock().expect("lock").len() == 2));
    assert_eq!(
        *send_reqs.lock().expect("lock"),
        vec![
            (
                "Hi Nadia K.!".to_owned(),
                Some((3, 8, NADIA_ID, NADIA_ID * 100 + 7)),
            ),
            ("Hello Ghost".to_owned(), None),
        ]
    );

    // 3. Editing with Markdown token AND plain-text edit both preserve InputMessageEntityMentionName.
    app.client.dispatch(ClientCommand::EditMessage {
        chat: group_chat,
        message_id: 100,
        text: format!("Updated [Nadia K.](tg://user?id={NADIA_ID}) soon"),
        preview: crangram_client::LinkPreview::default(),
    });
    app.client.dispatch(ClientCommand::EditMessage {
        chat: group_chat,
        message_id: 100,
        text: "Please ping Nadia K. now".to_owned(),
        preview: crangram_client::LinkPreview::default(),
    });
    assert!(app.tick_until(|_| edit_reqs.lock().expect("lock").len() == 2));
    assert_eq!(
        *edit_reqs.lock().expect("lock"),
        vec![
            (
                "Updated Nadia K. soon".to_owned(),
                Some((8, 8, NADIA_ID, NADIA_ID * 100 + 7)),
            ),
            (
                "Please ping Nadia K. now".to_owned(),
                Some((12, 8, NADIA_ID, NADIA_ID * 100 + 7)),
            ),
        ]
    );
}
