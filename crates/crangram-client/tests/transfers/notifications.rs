//! Notification delivery through the public client and the in-memory data center.

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, NotificationLink};
#[path = "../support/forum.rs"]
mod forum;
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, functions, types},
};
use cranpose_services::{Notifier, NotifyRequest, clear_platform_notifier, set_platform_notifier};
use forum::FORUM;

use super::support::{CHAT, Reply, SignedIn, blobs::lock, calls};

#[derive(Default)]
struct Alerts(Mutex<Vec<NotifyRequest>>);

impl Notifier for Alerts {
    fn allowed(&self) -> bool {
        true
    }
    fn request_permission(&self) {}
    fn notify(&self, request: NotifyRequest) {
        lock(&self.0).push(request);
    }
    fn cancel(&self, id: &str) {
        lock(&self.0).retain(|request| request.id != id);
    }
}

struct NotificationHost;
impl Drop for NotificationHost {
    fn drop(&mut self) {
        clear_platform_notifier();
    }
}

fn deliver(app: &mut SignedIn) {
    app.client.dispatch(ClientCommand::PinDialog {
        chat: CHAT,
        pinned: true,
    });
    app.client.tick();
}

fn message(id: i32) -> Vec<u8> {
    let user_id = CHAT.stable_key();
    types::UpdateShortMessage {
        id,
        user_id,
        message: format!("Example {id}"),
        date: id,
        pts: id,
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
    .to_bytes()
}

fn settings(mute_until: i32) -> types::PeerNotifySettings {
    types::PeerNotifySettings {
        mute_until: Some(mute_until),
        show_previews: None,
        silent: None,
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

fn remote_mute(until: i32) -> Vec<u8> {
    types::UpdateShort {
        update: enums::Update::NotifySettings(types::UpdateNotifySettings {
            peer: enums::NotifyPeer::NotifyPeer(types::NotifyPeer {
                peer: enums::Peer::User(types::PeerUser {
                    user_id: CHAT.stable_key(),
                }),
            }),
            notify_settings: settings(until),
        }),
        date: 0,
    }
    .to_bytes()
}

#[test]
fn muted_and_replayed_messages_still_reach_history_without_an_alert() {
    let mut incoming = [
        message(11),
        message(12),
        message(13),
        message(13),
        remote_mute(i32::MAX),
        message(14),
        remote_mute(0),
        message(15),
    ]
    .into_iter();
    let mut app = SignedIn::new(move |query| {
        if calls::<functions::messages::ToggleDialogPin>(query) {
            return Reply::Update(incoming.next().expect("one live update"));
        }
        Reply::Silence
    });
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;

    deliver(&mut app);
    assert_eq!(app.client.snapshot().active_messages.len(), 1);
    assert!(lock(&alerts.0).is_empty());
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.dispatch(ClientCommand::MuteDialog {
        chat: CHAT,
        muted: true,
    });
    deliver(&mut app);
    let snapshot = app.client.snapshot();
    assert!(snapshot.dialogs[0].muted);
    assert_eq!(snapshot.dialogs[0].unread_count, 1);
    assert!(lock(&alerts.0).is_empty(), "muted messages cannot alert");
    app.client.dispatch(ClientCommand::MuteDialog {
        chat: CHAT,
        muted: false,
    });
    deliver(&mut app);
    deliver(&mut app);
    assert_eq!(lock(&alerts.0).len(), 1);
    let alert = lock(&alerts.0).pop().expect("a single alert");
    assert_eq!(alert.body, "Example 13");
    let uri = alert.deeplink.expect("message tap");
    let mut profile = app.client.snapshot().profile.expect("signed in");
    let link = NotificationLink::for_profile(&uri, &profile).expect("current account");
    assert_eq!(link.to_string(), uri);
    assert_eq!(alert.id, uri);
    profile.user_id += 1;
    assert!(NotificationLink::for_profile(&uri, &profile).is_none());

    deliver(&mut app);
    assert!(app.client.snapshot().dialogs[0].muted);
    deliver(&mut app);
    assert!(lock(&alerts.0).is_empty());
    deliver(&mut app);
    assert!(!app.client.snapshot().dialogs[0].muted);
    deliver(&mut app);
    assert_eq!(lock(&alerts.0).len(), 1);
    assert_ne!(lock(&alerts.0)[0].id, uri);
    app.client.dispatch(ClientCommand::OpenNotification(link));
    app.client.tick();
    let snapshot = app.client.snapshot();
    assert_eq!(snapshot.active_chat, Some(CHAT));
    assert_eq!(snapshot.jump_target_message_id, Some(13));
    assert_eq!(snapshot.active_messages.len(), 5);
}

fn forum_peer() -> enums::Peer {
    enums::Peer::Channel(types::PeerChannel { channel_id: FORUM })
}

fn archived_forum() -> Vec<u8> {
    let mut wire = TlWriter::new();
    wire.write_u32(types::Channel::CONSTRUCTOR_ID);
    // A forum supergroup with an access hash.
    wire.write_u32((1 << 30) | (1 << 8) | (1 << 13));
    wire.write_u32(0);
    wire.write_i64(FORUM);
    wire.write_i64(123);
    wire.write_str("Forum");
    types::ChatPhotoEmpty.serialize_boxed(&mut wire);
    wire.write_i32(1);
    let dialog = types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: forum_peer(),
        top_message: 40,
        read_inbox_max_id: 39,
        read_outbox_max_id: 39,
        unread_count: 1,
        unread_mentions_count: 0,
        unread_reactions_count: 0,
        unread_poll_votes_count: 0,
        notify_settings: settings(0),
        pts: None,
        draft: None,
        folder_id: Some(1),
        ttl_period: None,
    };
    types::messages::Dialogs {
        topics: None,
        dialogs: vec![enums::Dialog::Dialog(Box::new(dialog))],
        messages: vec![forum::message(40, 40, "History", Some(9))],
        users: vec![],
        chats: vec![enums::Chat::from_bytes(wire.as_slice()).expect("forum")],
    }
    .to_bytes()
}

fn topic_message(id: i32, topic: Option<i32>) -> Vec<u8> {
    types::UpdateShort {
        update: enums::Update::NewChannelMessage(types::UpdateNewChannelMessage {
            message: forum::message(id, id, "New message", topic),
            pts: id,
            pts_count: 1,
        }),
        date: id,
    }
    .to_bytes()
}

fn topic_mute(until: i32) -> Vec<u8> {
    types::UpdateShort {
        update: enums::Update::NotifySettings(types::UpdateNotifySettings {
            peer: enums::NotifyPeer::NotifyForumTopic(types::NotifyForumTopic {
                peer: forum_peer(),
                top_msg_id: 1,
            }),
            notify_settings: settings(until),
        }),
        date: 0,
    }
    .to_bytes()
}

#[test]
fn cold_tap_waits_for_archived_forum_and_live_tap_opens_general() {
    let mut incoming = [
        topic_message(41, Some(9)),
        topic_mute(i32::MAX),
        topic_message(42, None),
        topic_mute(0),
        topic_message(43, None),
    ]
    .into_iter();
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query) {
            return Reply::Result(if req.folder_id == Some(1) {
                archived_forum()
            } else {
                types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }
                .to_bytes()
            });
        }
        if calls::<functions::messages::ToggleDialogPin>(query) {
            return Reply::Update(incoming.next().expect("a forum event"));
        }
        Reply::Silence
    });
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    let profile = app.client.snapshot().profile.expect("current profile");
    let base = format!(
        "crangram://notification/production/{}/channel/{FORUM}",
        profile.user_id
    );
    let link =
        NotificationLink::for_profile(&format!("{base}/40/9"), &profile).expect("forum reply");
    for tail in ["0/1", "41/0", "41/9/1", "2147483648", "41/9?send=1"] {
        assert!(NotificationLink::for_profile(&format!("{base}/{tail}"), &profile).is_none());
    }
    assert!(app.client.snapshot().dialogs.is_empty());
    app.client.dispatch(ClientCommand::OpenNotification(link));
    app.client.tick();
    let opened = app.client.snapshot();
    assert_eq!(opened.active_chat, Some(ChatId::Channel(FORUM)));
    assert_eq!(opened.active_forum_topic_id, Some(9));
    assert!(opened.status_banner.is_none());
    deliver(&mut app);
    deliver(&mut app);
    deliver(&mut app);
    assert!(
        lock(&alerts.0).is_empty(),
        "history, visible topic, muted General"
    );
    deliver(&mut app);
    deliver(&mut app);
    let alert = lock(&alerts.0).pop().expect("unmuted General");
    assert_eq!(alert.id, format!("{base}/43/1"));
    let link = NotificationLink::for_profile(&alert.id, &profile).expect("General");
    app.client.dispatch(ClientCommand::OpenNotification(link));
    app.client.tick();
    assert_eq!(app.client.snapshot().active_forum_topic_id, Some(1));
}
