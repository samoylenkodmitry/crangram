//! A forum command must not change its sibling topics or the selected thread.

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, TopicAction, TopicHistory};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::{
    dialogs::forum_dialogs,
    forum::{FORUM, page, topic},
    support::{Reply, SignedIn, blobs::lock, calls},
};

const CHAT: ChatId = ChatId::Channel(FORUM);
const GENERAL: i32 = TopicHistory::GENERAL;
const GROUP: i32 = 42;

fn open(mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    forum_with(move |query| {
        assert!(!calls::<functions::channels::ReadHistory>(query));
        answer(query)
    })
}

pub(super) fn forum_with(mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut data = forum_dialogs();
            if let enums::Dialog::Dialog(d) = &mut data.dialogs[0] {
                d.folder_id = None;
                d.unread_count = 4;
            }
            return Reply::Result(data.to_bytes());
        }
        if calls::<functions::messages::GetForumTopics>(query) {
            return Reply::Result(
                page(
                    2,
                    vec![
                        topic(GENERAL, "General", 70, 0),
                        topic(GROUP, "Projects", 90, 0),
                    ],
                )
                .to_bytes(),
            );
        }
        answer(query)
    });
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().forum_topics.len(), 2);
    app
}

fn perform(app: &mut SignedIn, topic_id: i32, action: TopicAction) {
    app.client.dispatch(ClientCommand::TopicAction {
        chat: CHAT,
        topic_id,
        action,
    });
    app.client.tick();
    assert_eq!(app.client.snapshot_ref().active_forum_topic_id, None);
}

#[test]
fn forum_topic_mutes_use_the_topic_peer_and_leave_the_rest_of_the_chat_alone() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&log);
    let mut app = open(move |query| {
        if let Ok(req) = functions::account::UpdateNotifySettings::from_bytes(query) {
            let enums::InputNotifyPeer::InputNotifyForumTopic(dst) = req.peer else {
                panic!("missing topic peer")
            };
            assert!(
                matches!(dst.peer,enums::InputPeer::Channel(channel) if channel.channel_id==FORUM)
            );
            lock(&sent).push((dst.top_msg_id, req.settings.mute_until));
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    for (id, action, muted) in [
        (GROUP, TopicAction::Mute, true),
        (GROUP, TopicAction::Unmute, false),
        (GENERAL, TopicAction::Mute, true),
    ] {
        perform(&mut app, id, action);
        let state = app.client.snapshot_ref();
        assert!(
            state
                .forum_topics
                .iter()
                .all(|r| r.muted == (muted && r.id == id))
        );
        assert!(!state.dialogs[0].muted);
    }
    assert_eq!(
        *lock(&log),
        [
            (GROUP, Some(i32::MAX)),
            (GROUP, Some(0)),
            (GENERAL, Some(i32::MAX))
        ]
    );
}

#[test]
fn timed_mutes_update_only_the_acknowledged_topic_and_restore_group_settings() {
    use crangram_client::SnoozeDuration;
    use cranpose_services::unix_time_secs;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&sent);
    let mut app = open(move |query| {
        if let Ok(req) = functions::account::UpdateNotifySettings::from_bytes(query) {
            let enums::InputNotifyPeer::InputNotifyForumTopic(topic) = req.peer else {
                panic!("topic snooze changed the whole forum");
            };
            assert_eq!(topic.top_msg_id, GROUP);
            assert!(
                matches!(topic.peer, enums::InputPeer::Channel(peer) if peer.channel_id == FORUM)
            );
            let mut log = lock(&recorded);
            log.push(req.settings.mute_until);
            // The second edit is refused. The first deadline must survive.
            return Reply::Result((log.len() != 2).to_bytes());
        }
        Reply::Silence
    });
    let mut accepted = None;
    for (index, duration) in [
        SnoozeDuration::OneHour,
        SnoozeDuration::TwoDays,
        SnoozeDuration::EightHours,
        SnoozeDuration::Custom(crangram_client::MuteInterval::from_minutes(45).expect("45 min")),
    ]
    .into_iter()
    .enumerate()
    {
        let earliest = duration.mute_until(unix_time_secs() as i32);
        perform(&mut app, GROUP, TopicAction::Snooze(duration));
        let latest = duration.mute_until(unix_time_secs() as i32);
        let until = lock(&sent)[index].expect("timed request");
        assert!((earliest..=latest).contains(&until));
        if index != 1 {
            accepted = Some(until);
        }
        let state = app.client.snapshot_ref();
        assert!(!state.dialogs[0].muted);
        for row in &state.forum_topics {
            assert_eq!(row.muted, row.id == GROUP);
            assert_eq!(
                row.snooze_until,
                if row.id == GROUP { accepted } else { None }
            );
        }
    }
    perform(&mut app, GROUP, TopicAction::UseGroupSettings);
    assert_eq!(lock(&sent).last(), Some(&None));
    assert!(
        app.client
            .snapshot_ref()
            .forum_topics
            .iter()
            .all(|row| !row.muted && !row.mute_override && row.snooze_until.is_none())
    );
}

#[test]
fn topic_rows_inherit_the_actual_parent_alert_policy_after_a_reset() {
    let mut app = open(|query| {
        if calls::<functions::account::UpdateNotifySettings>(query) {
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    let mut settings = super::dialogs::settings(0);
    settings.mute_until = None;
    settings.silent = Some(true);
    app.deliver(
        types::UpdateShort {
            update: enums::Update::NotifySettings(types::UpdateNotifySettings {
                peer: enums::NotifyPeer::NotifyPeer(types::NotifyPeer {
                    peer: super::dialogs::forum_peer(),
                }),
                notify_settings: settings,
            }),
            date: 0,
        }
        .to_bytes(),
    );
    assert!(app.client.snapshot_ref().dialogs[0].muted);
    perform(&mut app, GROUP, TopicAction::Unmute);
    let rows = &app.client.snapshot_ref().forum_topics;
    assert!(rows.iter().any(|row| row.id == GROUP && !row.muted));
    assert!(
        rows.iter().any(|row| row.id == GENERAL && row.muted),
        "a sibling must inherit silent alerts"
    );
    perform(&mut app, GROUP, TopicAction::UseGroupSettings);
    assert!(
        app.client
            .snapshot_ref()
            .forum_topics
            .iter()
            .all(|row| row.muted && !row.mute_override)
    );
}

#[test]
fn a_topic_read_and_a_remote_general_read_decrement_the_forum_once_each() {
    let mut app = open(|query| {
        if let Ok(req) = functions::messages::ReadDiscussion::from_bytes(query) {
            assert_eq!((req.msg_id, req.read_max_id), (GROUP, 90));
            assert!(matches!(req.peer,enums::InputPeer::Channel(peer) if peer.channel_id==FORUM));
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });
    perform(&mut app, GROUP, TopicAction::MarkRead);
    let state = app.client.snapshot_ref();
    assert_eq!(state.dialogs[0].unread_count, 2);
    assert!(
        state
            .forum_topics
            .iter()
            .all(|row| (row.unread_count == 0) == (row.id == GROUP))
    );
    app.deliver(
        types::UpdateShort {
            update: enums::Update::ReadChannelDiscussionInbox(Box::new(
                types::UpdateReadChannelDiscussionInbox {
                    channel_id: FORUM,
                    top_msg_id: GENERAL,
                    read_max_id: 70,
                    broadcast_id: None,
                    broadcast_post: None,
                },
            )),
            date: 1,
        }
        .to_bytes(),
    );
    let state = app.client.snapshot_ref();
    assert_eq!(state.dialogs[0].unread_count, 0);
    assert!(state.forum_topics.iter().all(|row| row.unread_count == 0));
}

#[test]
fn a_rejected_topic_action_keeps_its_badge_and_alerts() {
    let mut app = open(|query| {
        if calls::<functions::messages::ReadDiscussion>(query)
            || calls::<functions::account::UpdateNotifySettings>(query)
        {
            return Reply::Result(false.to_bytes());
        }
        Reply::Silence
    });
    perform(&mut app, GROUP, TopicAction::MarkRead);
    perform(&mut app, GROUP, TopicAction::Mute);
    let state = app.client.snapshot_ref();
    assert!(state.status_banner.is_some());
    assert!(
        state
            .forum_topics
            .iter()
            .all(|row| !row.muted && row.unread_count == 2)
    );
}

#[test]
fn marking_the_whole_forum_read_clears_every_cached_topic() {
    let receipts = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&receipts);
    let mut app = forum_with(move |query| {
        if let Ok(req) = functions::channels::ReadHistory::from_bytes(query) {
            lock(&sent).push(req.max_id);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::MarkDialogRead(CHAT));
    app.client.tick();
    let snapshot = app.client.snapshot_ref();
    assert_eq!(*lock(&receipts), [0]);
    assert_eq!(snapshot.dialogs[0].unread_count, 0);
    assert!(
        snapshot
            .forum_topics
            .iter()
            .all(|r| r.read_max_id == r.top_message && r.unread_count == 0)
    );
}

#[test]
fn scheduled_rows_and_actions_follow_the_open_topic_including_general() {
    use crangram_client::{OutboxStatus, ScheduledAction};

    use super::forum::message;
    let mut app = forum_with(|query| {
        if let Ok(req) = functions::messages::GetScheduledHistory::from_bytes(query) {
            assert!(matches!(req.peer,enums::InputPeer::Channel(peer) if peer.channel_id==FORUM));
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![
                        message(12, 200, "Projects", Some(GROUP)),
                        message(11, 100, "General", None),
                    ],
                    topics: vec![],
                    users: vec![],
                    chats: vec![],
                }
                .to_bytes(),
            );
        }
        assert!(!calls::<functions::messages::DeleteScheduledMessages>(
            query
        ));
        Reply::Silence
    });
    let mut general = None;
    for (topic_id, expected) in [
        (Some(GENERAL), vec![11]),
        (Some(GROUP), vec![12]),
        (None, vec![11, 12]),
    ] {
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat: CHAT,
            topic_id,
        });
        app.client.tick();
        assert!(app.client.snapshot_ref().outbox.is_none());
        app.client
            .dispatch(ClientCommand::Scheduled(CHAT, ScheduledAction::Open));
        app.client.tick();
        let state = app.client.snapshot_ref();
        assert_eq!(state.active_forum_topic_id, topic_id);
        let queue = state.outbox.as_ref().expect("forum schedule");
        assert_eq!(queue.status, OutboxStatus::Ready);
        assert_eq!(
            queue.messages.iter().map(|r| r.id.0).collect::<Vec<_>>(),
            expected
        );
        if topic_id == Some(GENERAL) {
            general = Some(queue.messages[0].clone());
        }
        if topic_id == Some(GROUP) {
            app.client.dispatch(ClientCommand::Scheduled(
                CHAT,
                ScheduledAction::Delete(general.take().expect("reviewed General message")),
            ));
            app.client.tick();
            assert_eq!(
                app.client
                    .snapshot_ref()
                    .outbox
                    .as_ref()
                    .expect("open")
                    .status,
                OutboxStatus::Ready
            );
        }
    }
}

#[test]
fn restoring_group_alerts_removes_the_exception_only_after_confirmation() {
    let mut responses = [true, false, true].into_iter();
    let mut app = forum_with(move |query| {
        if let Ok(req) = functions::account::UpdateNotifySettings::from_bytes(query)
            && let enums::InputNotifyPeer::InputNotifyForumTopic(dst) = req.peer
        {
            assert_eq!(dst.top_msg_id, GROUP);
            assert_eq!(req.settings.mute_until, (responses.len() == 3).then_some(0));
            return Reply::Result(responses.next().expect("one request per change").to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::MuteDialog {
        chat: CHAT,
        muted: true,
    });
    perform(&mut app, GROUP, TopicAction::Unmute);
    for restored in [false, true] {
        perform(&mut app, GROUP, TopicAction::UseGroupSettings);
        let state = app.client.snapshot_ref();
        assert!(state.dialogs[0].muted);
        for row in &state.forum_topics {
            assert_eq!(row.mute_override, row.id == GROUP && !restored);
            assert_eq!(row.muted, row.id != GROUP || restored);
        }
    }
    app.client.dispatch(ClientCommand::MuteDialog {
        chat: CHAT,
        muted: false,
    });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .forum_topics
            .iter()
            .all(|r| !r.muted && !r.mute_override)
    );
}

#[test]
fn moving_a_scheduled_message_between_topics_removes_the_previous_row() {
    use crangram_client::ScheduledOutbox;
    let mut projects = ScheduledOutbox::open_for(CHAT, Some(GROUP)).expect("topic");
    let mut general = ScheduledOutbox::open_for(CHAT, Some(GENERAL)).expect("General");
    let mut all = ScheduledOutbox::open(CHAT).expect("All");
    for topic_id in [Some(GROUP), None] {
        let update = enums::Update::NewScheduledMessage(types::UpdateNewScheduledMessage {
            message: super::forum::message(10, 300, "Meeting", topic_id),
        });
        for view in [&mut projects, &mut general, &mut all] {
            view.apply_update(&update);
        }
        assert_eq!(projects.messages.is_empty(), topic_id.is_none());
        assert_eq!(general.messages.is_empty(), topic_id.is_some());
        assert_eq!(all.messages.len(), 1);
    }
    assert!(ScheduledOutbox::open_for(CHAT, Some(0)).is_none());
    assert!(ScheduledOutbox::open_for(ChatId::User(1), Some(GROUP)).is_none());
}

fn schedule(app: &mut SignedIn) {
    use crangram_client::{SendDeliveryMode, schedule_now};
    let at = i32::try_from(schedule_now() + 3600).expect("date");
    app.client.dispatch(ClientCommand::SendText {
        chat: CHAT,
        text: "Reminder".into(),
        entities: vec![],
        reply_to_id: None,
        quote: None,
        preview: crangram_client::LinkPreview::Automatic,
        delivery_mode: SendDeliveryMode::Scheduled(at),
    });
}

#[test]
fn a_late_scheduled_send_only_completes_its_own_composer() {
    use crangram_client::ScheduledSend;
    for (switch, destination, replacement, expected) in [
        (false, Some(GROUP), None, ScheduledSend::Confirmed),
        (false, None, None, ScheduledSend::Failed),
        (true, Some(GROUP), None, ScheduledSend::Idle),
        (
            false,
            Some(GROUP),
            Some("**Reminder**"),
            ScheduledSend::ConfirmedWithNewDraft,
        ),
        (
            false,
            Some(GROUP),
            Some("Reminder"),
            ScheduledSend::ConfirmedWithNewDraft,
        ),
    ] {
        let mut app = forum_with(move |query| {
            if let Ok(req) = functions::messages::SendMessage::from_bytes(query) {
                assert!(
                    matches!(req.reply_to,Some(enums::InputReplyTo::Message(root)) if root.reply_to_msg_id == GROUP)
                );
                let date = req.schedule_date.expect("delivery date");
                return Reply::Result(
                    types::UpdateShort {
                        update: enums::Update::NewScheduledMessage(
                            types::UpdateNewScheduledMessage {
                                message: super::forum::message(13, date, &req.message, destination),
                            },
                        ),
                        date,
                    }
                    .to_bytes(),
                );
            }
            Reply::Silence
        });
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat: CHAT,
            topic_id: Some(GROUP),
        });
        app.client.tick();
        let save = |app: &mut SignedIn, text: &str| {
            app.client.dispatch(ClientCommand::SaveTopicDraft {
                chat: CHAT,
                topic_id: GROUP,
                text: text.into(),
            });
        };
        save(&mut app, "Reminder");
        schedule(&mut app);
        if let Some(text) = replacement {
            save(&mut app, "");
            save(&mut app, text);
        }
        if switch {
            app.client.dispatch(ClientCommand::SelectForumTopic {
                chat: CHAT,
                topic_id: Some(GENERAL),
            });
        }
        app.client.tick();
        let snapshot = app.client.snapshot_ref();
        assert_eq!(snapshot.scheduled_send, expected);
        let topic = snapshot
            .forum_topics
            .iter()
            .find(|t| t.id == GROUP)
            .expect("topic");
        let retained = if destination.is_none() {
            Some("Reminder")
        } else {
            replacement
        };
        assert_eq!(topic.draft.as_deref(), retained);
    }
}

#[test]
fn scheduling_only_clears_the_submitted_topic_draft_and_honors_sibling_updates() {
    use crangram_client::ScheduledSend;
    for (local, remote, retained, expected) in [
        (
            "Another draft",
            None,
            Some("Another draft"),
            ScheduledSend::ConfirmedWithNewDraft,
        ),
        ("Reminder", None, None, ScheduledSend::Confirmed),
        (
            "Reminder",
            Some("From tablet"),
            Some("From tablet"),
            ScheduledSend::ConfirmedWithNewDraft,
        ),
    ] {
        let mut app = forum_with(move |query| {
            let Ok(req) = functions::messages::SendMessage::from_bytes(query) else {
                return Reply::Silence;
            };
            let date = req.schedule_date.expect("date");
            assert_eq!(req.clear_draft, local == req.message);
            let mut updates = vec![enums::Update::NewScheduledMessage(
                types::UpdateNewScheduledMessage {
                    message: super::forum::message(13, date, &req.message, Some(GROUP)),
                },
            )];
            if req.clear_draft {
                updates.push(enums::Update::DraftMessage(Box::new(
                    super::drafts::incoming(date, remote, Some(GROUP)),
                )));
            }
            Reply::Result(
                types::Updates {
                    updates,
                    date,
                    chats: vec![],
                    users: vec![],
                    seq: 1,
                }
                .to_bytes(),
            )
        });
        app.client.dispatch(ClientCommand::SelectForumTopic {
            chat: CHAT,
            topic_id: Some(GROUP),
        });
        app.client.tick();
        app.client.dispatch(ClientCommand::SaveTopicDraft {
            chat: CHAT,
            topic_id: GROUP,
            text: local.to_owned(),
        });
        schedule(&mut app);
        assert!(app.tick_until(|c| c.snapshot_ref().scheduled_send == expected));
        let topic = app
            .client
            .snapshot_ref()
            .forum_topics
            .iter()
            .find(|row| row.id == GROUP)
            .expect("selected topic");
        assert_eq!(topic.draft.as_deref(), retained);
    }
}
