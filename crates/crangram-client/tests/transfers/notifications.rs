//! Notification delivery through the public client and the in-memory data center.

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, NotificationLink};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};
use cranpose_services::{Notifier, NotifyRequest, clear_platform_notifier, set_platform_notifier};

use super::{
    dialogs::{forum_dialogs, forum_peer, settings},
    forum::{self, FORUM},
    support::{ACCOUNT, CHAT, Reply, SignedIn, blobs::lock},
};

#[derive(Default)]
pub(super) struct Alerts(pub(super) Mutex<Vec<NotifyRequest>>);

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

pub(super) struct NotificationHost;
impl Drop for NotificationHost {
    fn drop(&mut self) {
        clear_platform_notifier();
    }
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
fn a_live_message_and_its_replay_while_history_loads_make_one_row() {
    let mut app = SignedIn::new(|query| {
        if functions::messages::GetHistory::from_bytes(query).is_ok() {
            return Reply::Update(message(11));
        }
        Reply::Silence
    });
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_messages.len(), 1);
    app.deliver(message(11));
    let rows = &app.client.snapshot_ref().active_messages;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, 11);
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
    let mut app = SignedIn::new(|_| Reply::Silence);
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;

    app.deliver(incoming.next().expect("server event"));
    assert_eq!(app.client.snapshot().active_messages.len(), 1);
    assert!(lock(&alerts.0).is_empty());
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.dispatch(ClientCommand::MuteDialog {
        chat: CHAT,
        muted: true,
    });
    app.deliver(incoming.next().expect("server event"));
    let snapshot = app.client.snapshot();
    assert!(snapshot.dialogs[0].muted);
    assert_eq!(snapshot.dialogs[0].unread_count, 1);
    assert!(lock(&alerts.0).is_empty(), "muted messages cannot alert");
    app.client.dispatch(ClientCommand::MuteDialog {
        chat: CHAT,
        muted: false,
    });
    app.deliver(incoming.next().expect("server event"));
    app.deliver(incoming.next().expect("server event"));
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

    app.deliver(incoming.next().expect("server event"));
    assert!(app.client.snapshot().dialogs[0].muted);
    app.deliver(incoming.next().expect("server event"));
    assert!(lock(&alerts.0).is_empty());
    app.deliver(incoming.next().expect("server event"));
    assert!(!app.client.snapshot().dialogs[0].muted);
    app.deliver(incoming.next().expect("server event"));
    assert_eq!(lock(&alerts.0).len(), 1);
    assert_ne!(lock(&alerts.0)[0].id, uri);
    app.client.dispatch(ClientCommand::OpenNotification(link));
    app.client.tick();
    let snapshot = app.client.snapshot();
    assert_eq!(snapshot.active_chat, Some(CHAT));
    assert_eq!(snapshot.jump_target_message_id, Some(13));
    assert_eq!(snapshot.active_messages.len(), 5);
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
fn first_topic_alerts_share_a_privacy_read_before_overriding_a_muted_group() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let lookups = Arc::clone(&requests);
    let mut app = SignedIn::new(move |query| {
        if functions::messages::GetDialogs::from_bytes(query).is_ok() {
            let mut forum = forum_dialogs();
            if let enums::Dialog::Dialog(dialog) = &mut forum.dialogs[0] {
                dialog.folder_id = None;
                dialog.notify_settings = settings(i32::MAX);
                dialog.notify_settings.show_previews = Some(true);
            }
            return Reply::Result(forum.to_bytes());
        }
        if let Ok(query) = functions::account::GetNotifySettings::from_bytes(query) {
            match query.peer {
                enums::InputNotifyPeer::InputNotifyForumTopic(target) => {
                    assert!(
                        matches!(target.peer, enums::InputPeer::Channel(peer) if peer.channel_id == FORUM)
                    );
                    lock(&lookups).push(target.top_msg_id);
                    return Reply::Hold;
                }
                enums::InputNotifyPeer::InputNotifyPeer(_) => {
                    let mut topic = settings(0);
                    topic.show_previews = Some(false);
                    return Reply::FlushOldestHeldResult(topic.to_bytes());
                }
                _ => return Reply::Result(settings(0).to_bytes()),
            }
        }
        Reply::Silence
    });
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .dialogs
            .iter()
            .any(|d| d.id == ChatId::Channel(FORUM) && d.muted)
    }));
    app.deliver(topic_message(41, Some(9)));
    app.deliver(topic_message(42, Some(9)));
    assert!(app.tick_until(|_| !lock(&requests).is_empty()));
    assert!(lock(&alerts.0).is_empty());
    app.client
        .dispatch(ClientCommand::LoadPeerNotifySettings(ChatId::Channel(
            FORUM,
        )));
    assert!(app.tick_until(|_| lock(&alerts.0).len() == 2));
    app.deliver(topic_message(43, Some(9)));
    let posted = lock(&alerts.0);
    assert_eq!(posted.len(), 3);
    assert!(
        posted
            .iter()
            .all(|alert| alert.body.is_empty() && alert.id.ends_with("/9"))
    );
    assert_eq!(&*lock(&requests), &[9]);
}

#[test]
fn a_live_general_mute_supersedes_an_older_topic_read() {
    let mut app = SignedIn::new(move |query| {
        if functions::messages::GetDialogs::from_bytes(query).is_ok() {
            return Reply::Result(forum_dialogs().to_bytes());
        }
        if let Ok(query) = functions::account::GetNotifySettings::from_bytes(query) {
            return match query.peer {
                enums::InputNotifyPeer::InputNotifyForumTopic(topic) => {
                    assert_eq!(topic.top_msg_id, 1);
                    Reply::Hold
                }
                enums::InputNotifyPeer::InputNotifyPeer(_) => {
                    Reply::FlushOldestHeldResult(settings(0).to_bytes())
                }
                _ => Reply::Result(settings(0).to_bytes()),
            };
        }
        Reply::Silence
    });
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .dialogs
            .iter()
            .any(|d| d.id == ChatId::Channel(FORUM))
    }));
    app.deliver(topic_message(41, None));
    assert!(lock(&alerts.0).is_empty());
    app.deliver(topic_mute(i32::MAX));
    app.client
        .dispatch(ClientCommand::LoadPeerNotifySettings(ChatId::Channel(
            FORUM,
        )));
    app.client.tick();
    app.deliver(topic_message(42, None));
    assert!(lock(&alerts.0).is_empty());
    app.deliver(topic_mute(0));
    app.deliver(topic_message(43, None));
    let posted = lock(&alerts.0);
    assert_eq!(posted.len(), 1);
    assert!(posted[0].id.ends_with("/43/1"));
}

#[test]
fn a_deleted_root_cancels_only_its_queued_reply_before_dialogs_arrive() {
    use crangram_client::NotificationQuickAction;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let replies = Arc::clone(&sent);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let deleted = types::UpdateShort {
                    update: enums::Update::DeleteChannelMessages(
                        types::UpdateDeleteChannelMessages {
                            channel_id: FORUM,
                            messages: vec![18],
                            pts: 1,
                            pts_count: 1,
                        }
                        .into(),
                    ),
                    date: 1,
                };
                return Reply::UpdateAndResult(deleted.to_bytes(), forum_dialogs().to_bytes());
            }
            return Reply::Result(
                types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    topics: None,
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(query) {
            let Some(enums::InputReplyTo::Message(parent)) = req.reply_to else {
                panic!("reply lost its parent");
            };
            lock(&replies).push((parent.reply_to_msg_id, parent.top_msg_id));
        }
        Reply::Silence
    });
    let reply = |id, root| {
        let link = NotificationLink::parse(&format!(
            "crangram://notification/production/{ACCOUNT}/channel/{FORUM}/{id}/reply/{root}"
        ))
        .expect("comment");
        ClientCommand::HandleNotificationAction {
            link,
            action: NotificationQuickAction::InlineReply("From the notification".into()),
        }
    };
    assert!(app.client.snapshot().dialogs.is_empty());
    app.client.dispatch(reply(46, 18));
    app.client.dispatch(reply(47, 19));
    assert!(app.tick_until(|_| !lock(&sent).is_empty()));
    assert_eq!(&*lock(&sent), &[(47, Some(19))]);

    app.deliver(
        types::UpdateShort {
            update: enums::Update::ChannelAvailableMessages(
                types::UpdateChannelAvailableMessages {
                    channel_id: FORUM,
                    available_min_id: 21,
                }
                .into(),
            ),
            date: 2,
        }
        .to_bytes(),
    );
    app.client.dispatch(reply(48, 21));
    app.client.dispatch(reply(49, 22));
    assert!(app.tick_until(|_| lock(&sent).len() >= 2));
    assert_eq!(&*lock(&sent), &[(47, Some(19)), (49, Some(22))]);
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
                forum_dialogs().to_bytes()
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
    app.deliver(incoming.next().expect("server event"));
    app.deliver(incoming.next().expect("server event"));
    app.deliver(incoming.next().expect("server event"));
    assert!(
        lock(&alerts.0).is_empty(),
        "history, visible topic, muted General"
    );
    app.deliver(incoming.next().expect("server event"));
    app.deliver(incoming.next().expect("server event"));
    let alert = lock(&alerts.0).pop().expect("unmuted General");
    assert_eq!(alert.id, format!("{base}/43/1"));
    let link = NotificationLink::for_profile(&alert.id, &profile).expect("General");
    app.client.dispatch(ClientCommand::OpenNotification(link));
    app.client.tick();
    assert_eq!(app.client.snapshot().active_forum_topic_id, Some(1));
}

#[test]
fn a_locked_conversation_stays_unread_and_alerts_omit_the_sender_and_message() {
    use crangram_client::{LockAction, LockState};
    use cranpose_services::{
        DeviceAuthAvailability, DeviceAuthOutcome, DeviceAuthRequest, DeviceAuthenticator,
        LifecycleState, current_lifecycle_state, dispatch_lifecycle_state, finish_device_auth,
        set_platform_device_authenticator,
    };
    struct Phone;
    impl DeviceAuthenticator for Phone {
        fn availability(&self) -> DeviceAuthAvailability {
            DeviceAuthAvailability::Biometric
        }
        fn authenticate(&self, request: DeviceAuthRequest, _: &str) {
            finish_device_auth(request, DeviceAuthOutcome::Unlocked);
        }
    }
    let mut app = SignedIn::new(|_| Reply::Silence);
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    let prior = current_lifecycle_state();
    set_platform_device_authenticator(Some(Arc::new(Phone)));
    dispatch_lifecycle_state(LifecycleState::Resumed);
    let gate = app.client.app_lock();
    app.deliver(delivered(saved_item(11, true), 11));
    assert_eq!(
        lock(&alerts.0).first().expect("public reminder").body,
        "Bring notes"
    );
    dispatch_lifecycle_state(LifecycleState::Paused);
    assert!(!cranpose_services::is_screen_capture_protected());
    dispatch_lifecycle_state(LifecycleState::Resumed);
    coroflow::TestScheduler::new()
        .block_on(gate.confirm(LockAction::Enable))
        .expect("system prompt")
        .expect("authorized");
    app.client
        .dispatch(ClientCommand::ProtectNotificationPreviews);
    assert!(
        lock(&alerts.0).is_empty(),
        "enabling the lock withdraws older previews"
    );
    assert!(!cranpose_services::is_screen_capture_protected());
    dispatch_lifecycle_state(LifecycleState::Paused);
    assert!(
        cranpose_services::is_screen_capture_protected(),
        "the OS may snapshot before any UI frame"
    );
    dispatch_lifecycle_state(LifecycleState::Stopped);
    dispatch_lifecycle_state(LifecycleState::Resumed);
    assert!(cranpose_services::is_screen_capture_protected());
    assert_eq!(gate.state().value(), LockState::Locked);
    app.deliver(message(12));
    assert_eq!(
        app.client
            .snapshot()
            .dialogs
            .iter()
            .find(|row| row.id == CHAT)
            .expect("chat")
            .unread_count,
        1
    );
    let request = lock(&alerts.0).pop().expect("a private alert");
    assert_eq!(request.title, "CranGram");
    assert_eq!(request.body, "New message");
    assert!(request.deeplink.is_some());
    app.deliver(delivered(saved_item(13, true), 13));
    let reminder = lock(&alerts.0).pop().expect("a private reminder");
    assert_eq!(reminder.title, "CranGram");
    assert_eq!(reminder.body, "New message");
    let verify = || {
        coroflow::TestScheduler::new()
            .block_on(gate.confirm(LockAction::Unlock))
            .expect("device prompt")
            .expect("unlocked");
    };
    verify();
    assert!(!cranpose_services::is_screen_capture_protected());
    let other = cranpose_services::acquire_screen_protection();
    let visits = gate.visits();
    let before = visits.value().0;
    gate.lock_now();
    gate.lock_now();
    verify();
    assert_eq!(
        visits.value(),
        (before + 1, true),
        "one interruption survives rapid unlock"
    );
    assert!(cranpose_services::is_screen_capture_protected());
    drop(other);
    assert!(!cranpose_services::is_screen_capture_protected());
    dispatch_lifecycle_state(prior);
    set_platform_device_authenticator(None);
}

fn saved_item(id: i32, from_scheduled: bool) -> enums::Message {
    let mut row = forum::message(id, id, "Bring notes", None);
    let enums::Message::Message(m) = &mut row else {
        panic!("message")
    };
    m.peer_id = enums::Peer::User(types::PeerUser { user_id: ACCOUNT });
    m.out = true;
    m.from_scheduled = from_scheduled;
    row
}

fn delivered(message: enums::Message, pts: i32) -> Vec<u8> {
    types::UpdateShort {
        update: enums::Update::NewMessage(types::UpdateNewMessage {
            message,
            pts,
            pts_count: 1,
        }),
        date: pts,
    }
    .to_bytes()
}

#[test]
fn delivered_reminder_alerts_once_and_opens_the_exact_saved_message() {
    let mut app = SignedIn::new(|_| Reply::Silence);
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    let saved = ChatId::User(ACCOUNT);
    app.deliver(delivered(saved_item(10, false), 10));
    app.deliver(
        types::UpdateShort {
            update: enums::Update::NewScheduledMessage(types::UpdateNewScheduledMessage {
                message: saved_item(11, false),
            }),
            date: 11,
        }
        .to_bytes(),
    );
    assert!(lock(&alerts.0).is_empty());
    app.deliver(delivered(saved_item(12, true), 12));
    app.deliver(delivered(saved_item(12, true), 12));
    assert_eq!(lock(&alerts.0).len(), 1);
    let alert = lock(&alerts.0).pop().expect("reminder");
    assert_eq!(alert.title, "Reminder");
    assert_eq!(alert.body, "Bring notes");
    let snapshot = app.client.snapshot();
    let dialog = snapshot
        .dialogs
        .iter()
        .find(|d| d.id == saved)
        .expect("saved");
    assert_eq!(dialog.unread_count, 0);
    let link = NotificationLink::for_profile(
        &alert.deeplink.expect("tap"),
        &snapshot.profile.expect("self"),
    )
    .expect("account");
    app.client.dispatch(ClientCommand::OpenNotification(link));
    app.client.tick();
    let view = app.client.snapshot();
    assert_eq!(view.active_chat, Some(saved));
    assert_eq!(view.jump_target_message_id, Some(12));
    app.deliver(delivered(saved_item(13, true), 13));
    assert!(lock(&alerts.0).is_empty(), "the row is already visible");
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.dispatch(ClientCommand::MuteDialog {
        chat: saved,
        muted: true,
    });
    app.deliver(delivered(saved_item(14, true), 14));
    assert!(lock(&alerts.0).is_empty(), "Saved Messages is muted");
}

#[test]
fn scheduling_a_reminder_targets_self_and_waits_for_delivery_before_notifying() {
    use crangram_client::{LinkPreview, ScheduledSend, SendDeliveryMode, schedule_now};
    let saved = ChatId::User(ACCOUNT);
    let at = i32::try_from(schedule_now() + 3600).expect("future");
    let mut app = SignedIn::new(move |query| {
        let Ok(req) = functions::messages::SendMessage::from_bytes(query) else {
            return Reply::Silence;
        };
        assert!(matches!(req.peer, enums::InputPeer::Self_(_)));
        assert_eq!(req.schedule_date, Some(at));
        let mut message = saved_item(23, false);
        let enums::Message::Message(row) = &mut message else {
            panic!("message")
        };
        row.date = at;
        Reply::Result(
            types::UpdateShort {
                update: enums::Update::NewScheduledMessage(types::UpdateNewScheduledMessage {
                    message,
                }),
                date: at,
            }
            .to_bytes(),
        )
    });
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    app.client.dispatch(ClientCommand::OpenChat(Some(saved)));
    app.client.dispatch(ClientCommand::SendText {
        chat: saved,
        text: "Bring notes".into(),
        entities: vec![],
        reply_to_id: None,
        quote: None,
        preview: LinkPreview::Automatic,
        delivery_mode: SendDeliveryMode::Scheduled(at),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().scheduled_send == ScheduledSend::Confirmed));
    let snapshot = app.client.snapshot();
    assert_eq!(snapshot.status_banner.as_deref(), Some("Reminder set"));
    assert!(snapshot.active_messages.is_empty());
    assert!(lock(&alerts.0).is_empty());
}

#[test]
fn a_story_reaction_waits_for_privacy_settings_and_a_withdrawal_cancels_it() {
    let mut app = SignedIn::new(|data| {
        if functions::account::GetReactionsNotifySettings::from_bytes(data).is_ok() {
            return Reply::Hold;
        }
        if let Ok(query) = functions::account::GetNotifySettings::from_bytes(data)
            && matches!(query.peer, enums::InputNotifyPeer::InputNotifyPeer(_))
        {
            return Reply::FlushOldestHeldResult(
                types::ReactionsNotifySettings {
                    messages_notify_from: None,
                    stories_notify_from: Some(enums::ReactionNotificationsFrom::All(
                        types::ReactionNotificationsFromAll,
                    )),
                    poll_votes_notify_from: None,
                    sound: enums::NotificationSound::Default(types::NotificationSoundDefault),
                    show_previews: false,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _guard = NotificationHost;
    app.client
        .dispatch(ClientCommand::LoadReactionsNotifySettings);
    app.client.tick();
    let reaction = |story_id, added| {
        types::UpdateShort {
            update: enums::Update::NewStoryReaction(types::UpdateNewStoryReaction {
                story_id,
                peer: enums::Peer::User(types::PeerUser {
                    user_id: CHAT.stable_key(),
                }),
                reaction: if added {
                    enums::Reaction::Emoji(types::ReactionEmoji {
                        emoticon: "🔥".into(),
                    })
                } else {
                    enums::Reaction::Empty(types::ReactionEmpty)
                },
            }),
            date: 11,
        }
        .to_bytes()
    };
    app.deliver(reaction(91, true));
    app.deliver(reaction(92, true));
    app.deliver(reaction(91, false));
    assert!(lock(&alerts.0).is_empty());
    app.client
        .dispatch(ClientCommand::LoadPeerNotifySettings(CHAT));
    app.client.tick();
    assert!(app.client.snapshot_ref().notify_settings.reactions_loaded);
    assert_eq!(
        lock(&alerts.0).len(),
        1,
        "delivery does not depend on a replay"
    );
    app.deliver(reaction(92, true));
    {
        let received = lock(&alerts.0);
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].body, "New reaction");
    }
    app.deliver(reaction(92, false));
    assert!(lock(&alerts.0).is_empty());
}
