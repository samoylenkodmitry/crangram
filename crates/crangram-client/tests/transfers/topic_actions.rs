//! A forum command must not change its sibling topics or the selected thread.

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, TopicAction, TopicHistory};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::{
    dialogs::{deliver, forum_dialogs},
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
fn a_topic_read_and_a_remote_general_read_decrement_the_forum_once_each() {
    let mut app = open(|query| {
        if let Ok(req) = functions::messages::ReadDiscussion::from_bytes(query) {
            assert_eq!((req.msg_id, req.read_max_id), (GROUP, 90));
            assert!(matches!(req.peer,enums::InputPeer::Channel(peer) if peer.channel_id==FORUM));
            return Reply::Result(true.to_bytes());
        }
        if calls::<functions::messages::ToggleDialogPin>(query) {
            return Reply::Update(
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
    deliver(&mut app);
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
