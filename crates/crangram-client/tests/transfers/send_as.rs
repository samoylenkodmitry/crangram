//! Exercises `channels.getSendAs`, `messages.saveDefaultSendAs`, `send_as` wiring
//! on text and media attachments, rollback on error, and premium guards.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, SendDeliveryMode,
    storage::{load_send_as_defaults, save_send_as_defaults},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{Reply, SignedIn};

const GROUP: ChatId = ChatId::Channel(500);
const SELF_USER: ChatId = ChatId::User(5);
const OWN_CHANNEL: ChatId = ChatId::Channel(600);
const PREMIUM_CHANNEL: ChatId = ChatId::Channel(601);

fn user(id: i64, first_name: &str, username: Option<&str>) -> enums::User {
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
        access_hash: Some(id * 11),
        first_name: Some(first_name.to_owned()),
        last_name: None,
        username: username.map(str::to_owned),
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

fn channel(id: i64, title: &str, megagroup: bool, broadcast: bool) -> enums::Chat {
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
        access_hash: Some(id * 29),
        title: title.to_owned(),
        username: Some(format!("chan_{id}")),
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(42),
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

fn dialog_for_channel(cid: i64) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: enums::Peer::Channel(types::PeerChannel { channel_id: cid }),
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
    }))
}

fn input_peer_channel_id(peer: &Option<enums::InputPeer>) -> Option<i64> {
    match peer {
        Some(enums::InputPeer::Channel(c)) => Some(c.channel_id),
        _ => None,
    }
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

#[test]
fn send_as_loads_persists_applies_to_text_and_media_and_guards_premium() {
    let saved_defaults = Arc::new(Mutex::new(Vec::<Option<i64>>::new()));
    let saved_defaults_dc = Arc::clone(&saved_defaults);
    let sent_text_identities = Arc::new(Mutex::new(Vec::<Option<i64>>::new()));
    let sent_text_dc = Arc::clone(&sent_text_identities);
    let sent_media_identities = Arc::new(Mutex::new(Vec::<Option<i64>>::new()));
    let sent_media_dc = Arc::clone(&sent_media_identities);
    let fail_save_once = Arc::new(Mutex::new(true));
    let fail_save_dc = Arc::clone(&fail_save_once);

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
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![dialog_for_channel(500)],
                messages: Vec::new(),
                topics: None,
                chats: vec![channel(500, "Rust Guild", true, false)],
                users: vec![user(5, "Dmitry", Some("dmitry"))],
            }));
            return Reply::Result(dialogs.to_bytes());
        }
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            let empty = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: Vec::new(),
                topics: Vec::new(),
                chats: Vec::new(),
                users: Vec::new(),
            }));
            return Reply::Result(empty.to_bytes());
        }
        if functions::channels::GetSendAs::from_bytes(body).is_ok() {
            let resp = types::channels::SendAsPeers {
                peers: vec![
                    types::SendAsPeer {
                        premium_required: false,
                        peer: enums::Peer::User(types::PeerUser { user_id: 5 }),
                    },
                    types::SendAsPeer {
                        premium_required: false,
                        peer: enums::Peer::Channel(types::PeerChannel { channel_id: 600 }),
                    },
                    types::SendAsPeer {
                        premium_required: true,
                        peer: enums::Peer::Channel(types::PeerChannel { channel_id: 601 }),
                    },
                ],
                chats: vec![
                    channel(600, "Leetcode Daily", false, true),
                    channel(601, "VIP Channel", false, true),
                ],
                users: vec![user(5, "Dmitry", Some("dmitry"))],
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = functions::messages::SaveDefaultSendAs::from_bytes(body) {
            let mut fail = fail_save_dc.lock().expect("lock");
            if *fail {
                *fail = false;
                return Reply::Error(400, "SEND_AS_PEER_INVALID".to_owned());
            }
            saved_defaults_dc
                .lock()
                .expect("lock")
                .push(input_peer_channel_id(&Some(req.send_as)));
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(body) {
            sent_text_dc
                .lock()
                .expect("lock")
                .push(input_peer_channel_id(&req.send_as));
            return Reply::Result(empty_updates());
        }
        if functions::upload::SaveFilePart::from_bytes(body).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::SendMedia::from_bytes(body) {
            sent_media_dc
                .lock()
                .expect("lock")
                .push(input_peer_channel_id(&req.send_as));
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().dialogs.iter().any(|d| d.id == GROUP)));
    app.client.dispatch(ClientCommand::OpenChat(Some(GROUP)));

    // Opening the eligible supergroup triggers channels.getSendAs automatically.
    assert!(app.tick_until(|c| {
        c.snapshot()
            .send_as
            .as_ref()
            .is_some_and(|s| s.chat == GROUP && !s.loading && s.peers.len() == 3)
    }));
    assert_eq!(
        app.client
            .snapshot()
            .send_as
            .as_ref()
            .expect("send_as")
            .selected,
        Some(SELF_USER)
    );

    // Guard: premium_required identity is rejected locally with zero RPCs.
    app.client.dispatch(ClientCommand::SelectSendAs {
        chat: GROUP,
        peer: PREMIUM_CHANNEL,
    });
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot()
            .send_as
            .as_ref()
            .expect("send_as")
            .selected,
        Some(SELF_USER)
    );
    assert!(saved_defaults.lock().expect("lock").is_empty());

    // First save fails -> rolls back to SELF_USER and reports error.
    app.client.dispatch(ClientCommand::SelectSendAs {
        chat: GROUP,
        peer: OWN_CHANNEL,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .send_as
            .as_ref()
            .is_some_and(|s| !s.saving && s.error.is_some())
    }));
    assert_eq!(
        app.client
            .snapshot()
            .send_as
            .as_ref()
            .expect("send_as")
            .selected,
        Some(SELF_USER)
    );

    // Retry succeeds -> updates selected identity and persists default in blob store.
    app.client.dispatch(ClientCommand::SelectSendAs {
        chat: GROUP,
        peer: OWN_CHANNEL,
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .send_as
            .as_ref()
            .is_some_and(|s| !s.saving && s.selected == Some(OWN_CHANNEL) && s.error.is_none())
    }));
    assert_eq!(*saved_defaults.lock().expect("lock"), vec![Some(600)]);
    let stored = load_send_as_defaults().expect("load defaults");
    assert_eq!(stored.get(&GROUP.stable_key()), Some(&OWN_CHANNEL));

    // Sending text and sending a media attachment both carry send_as = Channel(600).
    app.client.dispatch(ClientCommand::SendText {
        chat: GROUP,
        text: "Posting as channel".into(),
        entities: Vec::new(),
        reply_to_id: None,
        quote: None,
        preview: crangram_client::LinkPreview::default(),
        delivery_mode: SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|_| !sent_text_identities.lock().expect("lock").is_empty()));
    assert_eq!(*sent_text_identities.lock().expect("lock"), vec![Some(600)]);

    app.client.dispatch(ClientCommand::SendAttachment {
        target: crangram_client::client::DraftTarget {
            chat: GROUP,
            topic_id: None,
        },
        options: Default::default(),
        file_name: "notes.txt".into(),
        mime_type: "text/plain".into(),
        bytes: b"hello".to_vec(),
        caption: "Attached as channel".into(),
    });
    assert!(app.tick_until(|_| !sent_media_identities.lock().expect("lock").is_empty()));
    assert_eq!(
        *sent_media_identities.lock().expect("lock"),
        vec![Some(600)]
    );

    // Storage round-trip sanity check for arbitrary chat keys.
    save_send_as_defaults(&stored).expect("save defaults");
    assert_eq!(load_send_as_defaults().expect("reload"), stored);
}
