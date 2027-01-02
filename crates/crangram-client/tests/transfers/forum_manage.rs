//! End-to-end client tests for forum topic management (`G01`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, CreateTopicDraft, EditTopicDraft, GeneralTopicVisibility,
    PinnedTopicMove, TOPIC_ICON_COLORS, TopicClosedState, TopicHistory, TopicPinAction,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::{
    dialogs::forum_dialogs,
    forum::{FORUM, page, topic},
    support::{Reply, SignedIn, blobs::lock},
};

const CHAT: ChatId = ChatId::Channel(FORUM);
const GENERAL: i32 = TopicHistory::GENERAL;

fn empty_updates() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date: 1_700_000_100,
        seq: 1,
    }))
    .to_bytes()
}

fn topic_with_flags(
    id: i32,
    title: &str,
    top_message: i32,
    pinned: bool,
    closed: bool,
    hidden: bool,
) -> enums::ForumTopic {
    let mut row = topic(id, title, top_message, 0);
    if let enums::ForumTopic::ForumTopic(t) = &mut row {
        t.pinned = pinned;
        t.closed = closed;
        t.hidden = hidden;
    }
    row
}

#[test]
fn forum_topics_create_edit_close_reopen_hide_restore_general_and_validate_guards() {
    let created = Arc::new(Mutex::new(Vec::<(String, Option<i32>, Option<i64>)>::new()));
    let edited = Arc::new(Mutex::new(Vec::<(
        i32,
        Option<String>,
        Option<i64>,
        Option<bool>,
        Option<bool>,
    )>::new()));
    let topics_on_server = Arc::new(Mutex::new(vec![
        topic_with_flags(GENERAL, "General", 70, false, false, false),
        topic_with_flags(42, "Projects", 90, false, false, false),
    ]));

    let created_srv = Arc::clone(&created);
    let edited_srv = Arc::clone(&edited);
    let topics_srv = Arc::clone(&topics_on_server);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query) {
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
            let mut data = forum_dialogs();
            if let enums::Dialog::Dialog(d) = &mut data.dialogs[0] {
                d.folder_id = None;
            }
            return Reply::Result(data.to_bytes());
        }

        if functions::messages::GetForumTopics::from_bytes(query).is_ok() {
            let list = lock(&topics_srv).clone();
            return Reply::Result(page(list.len() as i32, list).to_bytes());
        }

        if let Ok(req) = functions::messages::CreateForumTopic::from_bytes(query) {
            lock(&created_srv).push((req.title.clone(), req.icon_color, req.icon_emoji_id));
            lock(&topics_srv).push(topic_with_flags(88, &req.title, 120, false, false, false));
            return Reply::Result(empty_updates());
        }

        if let Ok(req) = functions::messages::EditForumTopic::from_bytes(query) {
            lock(&edited_srv).push((
                req.topic_id,
                req.title.clone(),
                req.icon_emoji_id,
                req.closed,
                req.hidden,
            ));
            let mut guard = lock(&topics_srv);
            for item in guard.iter_mut() {
                if let enums::ForumTopic::ForumTopic(t) = item
                    && t.id == req.topic_id
                {
                    if let Some(title) = &req.title {
                        t.title.clone_from(title);
                    }
                    if let Some(closed) = req.closed {
                        t.closed = closed;
                    }
                    if let Some(hidden) = req.hidden {
                        t.hidden = hidden;
                    }
                }
            }
            return Reply::Result(empty_updates());
        }

        if functions::messages::ToggleDialogPin::from_bytes(query).is_ok() {
            let update = types::UpdateShort {
                update: enums::Update::EditForumTopic(Box::new(types::UpdateEditForumTopic {
                    peer: enums::Peer::Channel(types::PeerChannel { channel_id: FORUM }),
                    topic_id: 88,
                    title: Some("Design Live".into()),
                    icon_emoji_id: None,
                    closed: Some(true),
                    hidden: None,
                })),
                date: 1_700_000_200,
            };
            return Reply::Update(update.to_bytes());
        }

        Reply::Silence
    });

    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(app.tick_until(|c| c.snapshot_ref().forum_topics.len() == 2));

    // Empty and overlong titles are rejected locally without issuing RPCs.
    app.client
        .dispatch(ClientCommand::CreateForumTopic(CreateTopicDraft {
            chat: CHAT,
            title: "   ".into(),
            icon_color: Some(TOPIC_ICON_COLORS[0]),
            icon_emoji_id: None,
        }));
    app.client.tick();
    assert!(app.client.snapshot_ref().forum_manage.error.is_some());
    assert!(lock(&created).is_empty());

    // Valid topic creation dispatches messages.createForumTopic and reloads topics.
    app.client
        .dispatch(ClientCommand::CreateForumTopic(CreateTopicDraft {
            chat: CHAT,
            title: "Design".into(),
            icon_color: Some(TOPIC_ICON_COLORS[2]),
            icon_emoji_id: Some(777_001),
        }));
    assert!(app.tick_until(|c| {
        !c.snapshot_ref().forum_manage.busy
            && c.snapshot_ref()
                .forum_topics
                .iter()
                .any(|t| t.id == 88 && t.title == "Design")
    }));
    assert_eq!(
        lock(&created).as_slice(),
        &[("Design".into(), Some(TOPIC_ICON_COLORS[2]), Some(777_001))]
    );

    // Edit title, custom emoji ID, and close topic.
    app.client
        .dispatch(ClientCommand::EditForumTopic(EditTopicDraft {
            chat: CHAT,
            topic_id: 42,
            title: Some("Roadmap".into()),
            icon_emoji_id: Some(0),
            closed: Some(TopicClosedState::Close),
            hidden: None,
        }));
    assert!(app.tick_until(|c| {
        !c.snapshot_ref().forum_manage.busy
            && c.snapshot_ref()
                .forum_topics
                .iter()
                .any(|t| t.id == 42 && t.title == "Roadmap" && t.closed)
    }));

    // Refuses hiding non-General topic locally.
    app.client
        .dispatch(ClientCommand::EditForumTopic(EditTopicDraft {
            chat: CHAT,
            topic_id: 42,
            title: None,
            icon_emoji_id: None,
            closed: None,
            hidden: Some(GeneralTopicVisibility::Hide),
        }));
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .forum_manage
            .error
            .as_deref()
            .is_some_and(|e| e.contains("General"))
    );

    // Select General, then hide General -> clears active topic and flips general_hidden.
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: Some(GENERAL),
    });
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().active_forum_topic_id,
        Some(GENERAL)
    );

    app.client
        .dispatch(ClientCommand::EditForumTopic(EditTopicDraft {
            chat: CHAT,
            topic_id: GENERAL,
            title: None,
            icon_emoji_id: None,
            closed: None,
            hidden: Some(GeneralTopicVisibility::Hide),
        }));
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.forum_manage.busy
            && s.forum_manage.general_hidden
            && s.active_forum_topic_id.is_none()
            && !s.forum_topics.iter().any(|t| t.id == GENERAL)
    }));

    // Restore General -> reloads General into the topic list and clears general_hidden.
    app.client
        .dispatch(ClientCommand::EditForumTopic(EditTopicDraft {
            chat: CHAT,
            topic_id: GENERAL,
            title: None,
            icon_emoji_id: None,
            closed: None,
            hidden: Some(GeneralTopicVisibility::Restore),
        }));
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.forum_manage.busy
            && !s.forum_manage.general_hidden
            && s.forum_topics.iter().any(|t| t.id == GENERAL)
    }));

    // Live UpdateEditForumTopic updates topic 88 in place.
    app.client.dispatch(ClientCommand::PinDialog {
        chat: CHAT,
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .forum_topics
            .iter()
            .any(|t| t.id == 88 && t.title == "Design Live" && t.closed)
    }));
    assert_eq!(lock(&edited).len(), 3);
}

#[test]
fn forum_topics_pin_reorder_paginated_delete_and_home_dc_migration() {
    let pin_calls = Arc::new(Mutex::new(Vec::<(i32, bool)>::new()));
    let reorder_calls = Arc::new(Mutex::new(Vec::<Vec<i32>>::new()));
    let delete_calls = Arc::new(Mutex::new(0usize));
    let migrate_once = Arc::new(Mutex::new(true));

    let pin_srv = Arc::clone(&pin_calls);
    let reorder_srv = Arc::clone(&reorder_calls);
    let delete_srv = Arc::clone(&delete_calls);
    let migrate_srv = Arc::clone(&migrate_once);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query) {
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
            let mut data = forum_dialogs();
            if let enums::Dialog::Dialog(d) = &mut data.dialogs[0] {
                d.folder_id = None;
            }
            return Reply::Result(data.to_bytes());
        }

        if functions::messages::GetForumTopics::from_bytes(query).is_ok() {
            return Reply::Result(
                page(
                    3,
                    vec![
                        topic_with_flags(GENERAL, "General", 70, true, false, false),
                        topic_with_flags(42, "Releases", 95, false, false, false),
                        topic_with_flags(61, "Support", 90, false, false, false),
                    ],
                )
                .to_bytes(),
            );
        }

        if let Ok(req) = functions::messages::UpdatePinnedForumTopic::from_bytes(query) {
            lock(&pin_srv).push((req.topic_id, req.pinned));
            return Reply::Result(empty_updates());
        }

        if let Ok(req) = functions::messages::ReorderPinnedForumTopics::from_bytes(query) {
            lock(&reorder_srv).push(req.order);
            return Reply::Result(empty_updates());
        }

        if functions::messages::DeleteTopicHistory::from_bytes(query).is_ok() {
            let mut count = lock(&delete_srv);
            *count += 1;
            let offset = if *count == 1 { 15 } else { 0 };
            let resp = types::messages::AffectedHistory {
                pts: 50 + *count as i32,
                pts_count: 1,
                offset,
            };
            return Reply::Result(resp.to_bytes());
        }

        if functions::messages::CreateForumTopic::from_bytes(query).is_ok() {
            let mut do_migrate = lock(&migrate_srv);
            if *do_migrate {
                *do_migrate = false;
                return Reply::Error(303, "USER_MIGRATE_3".into());
            }
            return Reply::Result(empty_updates());
        }

        if functions::messages::ToggleDialogPin::from_bytes(query).is_ok() {
            let update = types::UpdateShort {
                update: enums::Update::PinnedForumTopics(types::UpdatePinnedForumTopics {
                    peer: enums::Peer::Channel(types::PeerChannel { channel_id: FORUM }),
                    order: Some(vec![42, GENERAL]),
                }),
                date: 1_700_000_300,
            };
            return Reply::Update(update.to_bytes());
        }

        Reply::Silence
    });

    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(app.tick_until(|c| c.snapshot_ref().forum_topics.len() == 3));

    // Pin topic 42 -> joins pinned section alongside General.
    app.client.dispatch(ClientCommand::PinForumTopic {
        chat: CHAT,
        topic_id: 42,
        action: TopicPinAction::Pin,
    });
    assert!(app.tick_until(|c| {
        !c.snapshot_ref().forum_manage.busy
            && c.snapshot_ref()
                .forum_topics
                .iter()
                .any(|t| t.id == 42 && t.pinned)
    }));

    // Reorder pinned topics: pinning 42 placed [42, 1]; move 42 Down -> [1, 42].
    app.client.dispatch(ClientCommand::MovePinnedForumTopic {
        chat: CHAT,
        topic_id: 42,
        direction: PinnedTopicMove::Down,
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.forum_manage.busy
            && s.forum_topics.len() >= 2
            && s.forum_topics[0].id == GENERAL
            && s.forum_topics[1].id == 42
    }));
    assert_eq!(lock(&reorder_calls).as_slice(), &[vec![GENERAL, 42]]);

    // Live UpdatePinnedForumTopics restores [42, 1] ordering.
    app.client.dispatch(ClientCommand::PinDialog {
        chat: CHAT,
        pinned: true,
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        s.forum_topics[0].id == 42 && s.forum_topics[1].id == GENERAL
    }));

    // Refuses deleting General topic locally without hitting DeleteTopicHistory.
    app.client.dispatch(ClientCommand::DeleteForumTopic {
        chat: CHAT,
        topic_id: GENERAL,
    });
    app.client.tick();
    assert_eq!(*lock(&delete_calls), 0);
    assert!(
        app.client
            .snapshot_ref()
            .forum_manage
            .error
            .as_deref()
            .is_some_and(|e| e.contains("General"))
    );

    // Select topic 61 and delete it: client loops paginated DeleteTopicHistory (offset 15 -> 0)
    // and clears active_forum_topic_id + removes topic 61 from the forum list.
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: Some(61),
    });
    app.client.tick();
    app.client.dispatch(ClientCommand::DeleteForumTopic {
        chat: CHAT,
        topic_id: 61,
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.forum_manage.busy
            && s.active_forum_topic_id.is_none()
            && !s.forum_topics.iter().any(|t| t.id == 61)
    }));
    assert_eq!(*lock(&delete_calls), 2);
    assert_eq!(lock(&pin_calls).as_slice(), &[(42, true)]);

    // Home DC migration clears forum_manage.busy via auth::migrate_home_dc -> forum_manage::on_disconnect.
    app.client
        .dispatch(ClientCommand::CreateForumTopic(CreateTopicDraft {
            chat: CHAT,
            title: "Migrated".into(),
            icon_color: None,
            icon_emoji_id: None,
        }));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_dc_id == 3 && !c.snapshot_ref().forum_manage.busy
    }));
}

#[test]
fn unfinished_topic_deletion_and_partial_topic_list_reorder_are_guarded() {
    let delete_calls = Arc::new(Mutex::new(0usize));
    let delete_srv = Arc::clone(&delete_calls);
    let reorder_calls = Arc::new(Mutex::new(0usize));
    let reorder_srv = Arc::clone(&reorder_calls);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query) {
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
            let mut data = forum_dialogs();
            if let enums::Dialog::Dialog(d) = &mut data.dialogs[0] {
                d.folder_id = None;
            }
            return Reply::Result(data.to_bytes());
        }

        if functions::messages::GetForumTopics::from_bytes(query).is_ok() {
            // Return count=10 with only 2 topics -> partial page (ForumPaging::MoreAvailable).
            return Reply::Result(
                page(
                    10,
                    vec![
                        topic_with_flags(GENERAL, "General", 70, true, false, false),
                        topic_with_flags(42, "Releases", 95, true, false, false),
                    ],
                )
                .to_bytes(),
            );
        }

        if functions::messages::ReorderPinnedForumTopics::from_bytes(query).is_ok() {
            *lock(&reorder_srv) += 1;
            return Reply::Result(empty_updates());
        }

        if functions::messages::DeleteTopicHistory::from_bytes(query).is_ok() {
            let mut count = lock(&delete_srv);
            *count += 1;
            // Always return positive offset so MAX_DELETE_TOPIC_BATCHES is reached without completion.
            let resp = types::messages::AffectedHistory {
                pts: 90 + *count as i32,
                pts_count: 1,
                offset: 100,
            };
            return Reply::Result(resp.to_bytes());
        }

        Reply::Silence
    });

    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(app.tick_until(|c| c.snapshot_ref().forum_topics.len() == 2));

    // Reordering pinned topics on an incomplete page is refused without sending ReorderPinnedForumTopics.
    app.client.dispatch(ClientCommand::MovePinnedForumTopic {
        chat: CHAT,
        topic_id: 42,
        direction: PinnedTopicMove::Up,
    });
    app.client.tick();
    assert_eq!(*lock(&reorder_calls), 0);
    assert!(
        app.client
            .snapshot_ref()
            .forum_manage
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Load all forum topics"))
    );

    // Deleting topic 42 hits MAX_DELETE_TOPIC_BATCHES with offset > 0 -> retains topic 42 and offers retry!
    app.client.dispatch(ClientCommand::DeleteForumTopic {
        chat: CHAT,
        topic_id: 42,
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        *lock(&delete_calls) > 0 && !s.forum_manage.busy && s.forum_manage.error.is_some()
    }));
    assert!(
        app.client
            .snapshot_ref()
            .forum_topics
            .iter()
            .any(|t| t.id == 42),
        "unfinished deletion must retain the topic row for retry"
    );
    assert!(
        app.client
            .snapshot_ref()
            .forum_manage
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Retry")),
        "unfinished deletion must offer retry"
    );
    assert!(
        app.client
            .snapshot_ref()
            .forum_manage
            .status_message
            .is_none()
    );
}

fn topic_access_update(id: i32, closed: bool) -> Vec<u8> {
    types::UpdateShort {
        update: enums::Update::EditForumTopic(Box::new(types::UpdateEditForumTopic {
            peer: enums::Peer::Channel(types::PeerChannel { channel_id: FORUM }),
            topic_id: id,
            title: None,
            icon_emoji_id: None,
            closed: Some(closed),
            hidden: None,
        })),
        date: 1_700_000_200,
    }
    .to_bytes()
}

#[test]
fn a_live_close_during_an_upload_protects_the_destination_until_reopen() {
    use crangram_client::{
        DeliveryState, MessageRecovery,
        client::{DispatchFeedback, DraftTarget},
    };
    let sent = Arc::new(Mutex::new(Vec::new()));
    let deliveries = Arc::clone(&sent);
    let mut first = true;
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut data = forum_dialogs();
            if let enums::Dialog::Dialog(d) = &mut data.dialogs[0] {
                d.folder_id = None;
            }
            return Reply::Result(data.to_bytes());
        }
        if functions::messages::GetForumTopics::from_bytes(query).is_ok() {
            let mut rows = vec![
                topic_with_flags(GENERAL, "General", 70, false, false, true),
                topic_with_flags(42, "Team", 90, false, false, false),
                topic_with_flags(55, "My topic", 91, false, true, false),
                topic_with_flags(66, "Other", 92, false, true, false),
                topic_with_flags(77, "Created here", 93, false, true, false),
            ];
            for row in &mut rows {
                if let enums::ForumTopic::ForumTopic(t) = row {
                    let user_id = if t.id == 77 {
                        super::support::ACCOUNT
                    } else {
                        77
                    };
                    t.from_id = enums::Peer::User(types::PeerUser { user_id });
                    t.my = t.id == 55;
                }
            }
            return Reply::Result(page(5, rows).to_bytes());
        }
        if functions::upload::SaveFilePart::from_bytes(query).is_ok() {
            if std::mem::take(&mut first) {
                return Reply::UpdateAndResult(topic_access_update(42, true), true.to_bytes());
            }
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::SendMedia::from_bytes(query) {
            let Some(enums::InputReplyTo::Message(header)) = req.reply_to else {
                panic!("missing topic")
            };
            lock(&deliveries).push(header.reply_to_msg_id);
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(app.tick_until(|c| c.snapshot_ref().forum_manage.general_hidden));
    assert!(
        app.client
            .snapshot_ref()
            .forum_manage
            .posting_restriction
            .is_some()
    );
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: Some(42),
    });
    app.client
        .dispatch(ClientCommand::ReviewShareForum(Some(CHAT)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .share_forum
            .as_ref()
            .is_some_and(|f| f.paging == crangram_client::ForumPaging::Complete)
    }));
    let available = |app: &SignedIn| {
        app.client
            .snapshot_ref()
            .share_forum
            .as_ref()
            .expect("picker")
            .topics
            .iter()
            .map(|t| t.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(available(&app), [42, 55, 77]);
    let target = DraftTarget {
        chat: CHAT,
        topic_id: Some(42),
    };
    assert_eq!(
        app.client
            .dispatch_with_feedback(ClientCommand::SendSharedAttachment {
                target,
                file_name: "notes.bin".into(),
                mime_type: "application/octet-stream".into(),
                bytes: vec![1, 2, 3],
            }),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.delivery == DeliveryState::UploadPaused)
    }));
    let random_id = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.delivery == DeliveryState::UploadPaused)
        .expect("paused")
        .id;
    assert_eq!(available(&app), [55, 77]);
    assert_eq!(
        app.client
            .dispatch_with_feedback(ClientCommand::SendSharedText {
                target,
                text: "Review".into()
            }),
        DispatchFeedback::KeepDraft
    );
    let retry = || ClientCommand::RecoverMessage {
        chat: CHAT,
        random_id,
        action: MessageRecovery::Retry,
    };
    app.client.dispatch(retry());
    app.client.tick();
    assert!(lock(&sent).is_empty());
    app.deliver(topic_access_update(42, false));
    assert_eq!(available(&app), [42, 55, 77]);
    app.client.dispatch(retry());
    assert!(app.tick_until(|_| lock(&sent).as_slice() == [42]));
}
