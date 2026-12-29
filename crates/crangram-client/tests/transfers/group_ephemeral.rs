//! End-to-end client tests for group welcome messages, temporary ephemeral posts,
//! live ephemeral updates, and interactive ephemeral callback buttons (`G12`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, EphemeralButton, EphemeralButtonAction, EphemeralMessageRole,
    EphemeralPostDraft,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use crate::support::{Reply, SignedIn};

const GROUP_ID: i64 = 8_200;

fn sample_group() -> enums::Chat {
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
        id: GROUP_ID,
        access_hash: Some(82_000),
        title: "Rust Builders".into(),
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_760_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(50),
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

fn sample_ephemeral(id: i32, welcome_template: bool, text: &str) -> types::EphemeralMessage {
    types::EphemeralMessage {
        out: true,
        welcome_template,
        invert_media: false,
        noforwards: false,
        id,
        from_id: enums::Peer::User(types::PeerUser { user_id: 5 }),
        peer_id: Some(enums::Peer::Channel(types::PeerChannel {
            channel_id: GROUP_ID,
        })),
        receiver_id: 5,
        top_msg_id: None,
        date: 1_760_000_100,
        message: text.into(),
        entities: None,
        media: None,
        reply_markup: Some(enums::ReplyMarkup::ReplyInlineMarkup(
            types::ReplyInlineMarkup {
                force_reply: false,
                rows: vec![types::KeyboardInlineButtonRow {
                    buttons: vec![types::KeyboardInlineButton {
                        style: None,
                        text: "Accept Rules".into(),
                        r#type: enums::InlineButtonType::Callback(
                            types::InlineButtonTypeCallback {
                                requires_password: false,
                                data: b"accept_rules".to_vec(),
                            },
                        ),
                    }],
                }],
            },
        )),
        reply_to: None,
        rich_message: None,
        chat_instance: None,
        anchor_msg_id: None,
    }
}

#[test]
fn group_welcome_and_ephemeral_posts_full_lifecycle_and_callback_answer() {
    let seen_send = Arc::new(Mutex::new(None::<(bool, String, usize)>));
    let seen_edit = Arc::new(Mutex::new(None::<(i32, bool, String)>));
    let seen_cb = Arc::new(Mutex::new(None::<(i32, Vec<u8>)>));
    let send_slot = Arc::clone(&seen_send);
    let edit_slot = Arc::clone(&seen_edit);
    let cb_slot = Arc::clone(&seen_cb);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(data) {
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
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: enums::Peer::Channel(types::PeerChannel {
                            channel_id: GROUP_ID,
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
                        folder_id: Some(0),
                        ttl_period: None,
                    }))],
                    messages: vec![],
                    chats: vec![sample_group()],
                    users: vec![],
                    topics: None,
                }))
                .to_bytes(),
            );
        }
        if functions::ephemeral::GetWelcomeMessages::from_bytes(data).is_ok() {
            return Reply::Result(
                enums::ephemeral::WelcomeMessages::WelcomeMessages(
                    types::ephemeral::WelcomeMessages {
                        hash: 42,
                        messages: vec![sample_ephemeral(10, true, "Welcome to Rust Builders!")],
                    },
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::ephemeral::SendMessage::from_bytes(data) {
            let btns = match req.reply_markup {
                Some(enums::ReplyMarkup::ReplyInlineMarkup(m)) => m.rows.len(),
                _ => 0,
            };
            *send_slot.lock().expect("lock") = Some((req.welcome, req.message.clone(), btns));
            let created = sample_ephemeral(11, req.welcome, &req.message);
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::NewEphemeralMessage(
                        types::UpdateNewEphemeralMessage { message: created },
                    )],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_200,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::ephemeral::EditMessage::from_bytes(data) {
            let body_text = req.message.unwrap_or_default();
            *edit_slot.lock().expect("lock") = Some((req.id, req.welcome, body_text.clone()));
            let edited = sample_ephemeral(req.id, req.welcome, &body_text);
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![enums::Update::EditEphemeralMessage(
                        types::UpdateEditEphemeralMessage { message: edited },
                    )],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_250,
                    seq: 2,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::ephemeral::GetCallbackAnswer::from_bytes(data) {
            *cb_slot.lock().expect("lock") = Some((req.id, req.data.unwrap_or_default()));
            return Reply::Result(
                types::messages::BotCallbackAnswer {
                    alert: false,
                    has_url: false,
                    native_ui: false,
                    message: Some("Rules accepted!".into()),
                    url: None,
                    cache_time: 5,
                }
                .to_bytes(),
            );
        }
        if functions::ephemeral::DeleteWelcomeMessage::from_bytes(data).is_ok()
            || functions::ephemeral::DeleteAllWelcomeMessages::from_bytes(data).is_ok()
            || functions::ephemeral::DeleteMessage::from_bytes(data).is_ok()
        {
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    let group = ChatId::Channel(GROUP_ID);
    assert!(app.tick_until(|c| c.snapshot().dialogs.iter().any(|d| d.id == group)));

    app.client
        .dispatch(ClientCommand::OpenGroupEphemeralPanel { chat: group });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot().group_ephemeral.welcome_messages.is_empty()));
    assert_eq!(
        app.client.snapshot().group_ephemeral.welcome_messages[0].text,
        "Welcome to Rust Builders!"
    );
    assert_eq!(
        app.client.snapshot().group_ephemeral.welcome_messages[0]
            .buttons
            .len(),
        1
    );

    // Send a temporary ephemeral group post with an interactive callback button.
    app.client
        .dispatch(ClientCommand::SendEphemeralPost(EphemeralPostDraft {
            chat: group,
            role: EphemeralMessageRole::TemporaryPost,
            receiver_user_id: None,
            text: "Standup starts in 5 minutes".into(),
            buttons: vec![EphemeralButton {
                label: "Join Queue".into(),
                action: EphemeralButtonAction::Callback(b"join_q".to_vec()),
            }],
        }));
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot().group_ephemeral.temporary_posts.is_empty()));
    assert_eq!(
        seen_send.lock().expect("lock").clone(),
        Some((false, "Standup starts in 5 minutes".into(), 1))
    );

    // Invoke interactive callback button on the temporary ephemeral post.
    app.client.dispatch(ClientCommand::InvokeEphemeralCallback {
        chat: group,
        msg_id: 11,
        data: b"join_q".to_vec(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().group_ephemeral.callback_feedback.is_some()));
    assert_eq!(
        app.client
            .snapshot()
            .group_ephemeral
            .callback_feedback
            .expect("feedback")
            .message
            .as_deref(),
        Some("Rules accepted!")
    );
    assert_eq!(
        seen_cb.lock().expect("lock").clone(),
        Some((11, b"join_q".to_vec()))
    );

    // Edit welcome template #10, then delete it and clear all.
    app.client.dispatch(ClientCommand::EditEphemeralPost {
        msg_id: 10,
        draft: EphemeralPostDraft {
            chat: group,
            role: EphemeralMessageRole::WelcomeTemplate,
            receiver_user_id: None,
            text: "Welcome v2!".into(),
            buttons: vec![],
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot()
            .group_ephemeral
            .welcome_messages
            .iter()
            .any(|m| m.id == 10 && m.text == "Welcome v2!")
    }));
    assert_eq!(
        seen_edit.lock().expect("lock").clone(),
        Some((10, true, "Welcome v2!".into()))
    );

    app.client.dispatch(ClientCommand::DeleteWelcomeMessage {
        chat: group,
        msg_id: 10,
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().group_ephemeral.welcome_messages.is_empty()));

    app.client
        .dispatch(ClientCommand::DeleteTemporaryEphemeralPost {
            chat: group,
            msg_id: 11,
            receiver_user_id: Some(5),
        });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().group_ephemeral.temporary_posts.is_empty()));
}
