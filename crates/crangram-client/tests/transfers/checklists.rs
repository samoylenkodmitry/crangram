//! Collaborative checklists (`inputMediaTodo`, `messageMediaToDo`,
//! `messages.toggleTodoCompleted`, `messages.appendTodoList`, `messages.editMessage`, `B06`)
//! exercised through public `TelegramClient` commands.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ChecklistDraft, ChecklistEditDraft, ClientCommand, MessageAttachment,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::messages::{
            AppendTodoList, EditMessage, GetDialogs, GetHistory, SendMedia, ToggleTodoCompleted,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, access_hash: i64, first: &str) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
        mutual_contact: true,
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
        access_hash: Some(access_hash),
        first_name: Some(first.into()),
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

fn sample_channel(id: i64, access_hash: i64, title: &str, broadcast: bool) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: false,
        left: false,
        broadcast,
        verified: false,
        megagroup: !broadcast,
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
        access_hash: Some(access_hash),
        title: title.into(),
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

fn sample_dialog(peer: enums::Peer, top_message: i32) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer,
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
        folder_id: None,
        ttl_period: None,
    }))
}

fn text_with_entities(text: &str) -> types::TextWithEntities {
    types::TextWithEntities {
        text: text.to_owned(),
        entities: vec![],
    }
}

fn todo_media(
    title: &str,
    items: &[(i32, &str)],
    completions: Vec<types::TodoCompletion>,
    others_can_append: bool,
    others_can_complete: bool,
) -> enums::MessageMedia {
    enums::MessageMedia::ToDo(types::MessageMediaToDo {
        todo: types::TodoList {
            others_can_append,
            others_can_complete,
            title: text_with_entities(title),
            list: items
                .iter()
                .map(|&(id, label)| types::TodoItem {
                    id,
                    title: text_with_entities(label),
                })
                .collect(),
        },
        completions: (!completions.is_empty()).then_some(completions),
    })
}

fn message_with_media(
    id: i32,
    peer: enums::Peer,
    from: Option<enums::Peer>,
    out: bool,
    media: enums::MessageMedia,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out,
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
        from_id: from,
        guestchat_via_from: None,
        from_boosts_applied: None,
        from_rank: None,
        peer_id: peer,
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_000 + id,
        message: String::new(),
        media: Some(media),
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
        rich_message: None,
    }))
}

fn service_message(id: i32, peer: enums::Peer, action: enums::MessageAction) -> enums::Message {
    enums::Message::Service(Box::new(types::MessageService {
        out: false,
        mentioned: false,
        media_unread: false,
        reactions_are_possible: false,
        silent: false,
        post: false,
        legacy: false,
        id,
        from_id: None,
        peer_id: peer,
        saved_peer_id: None,
        reply_to: None,
        date: 1_700_000_000 + id,
        action,
        reactions: None,
        ttl_period: None,
    }))
}

fn updates_for_message(msg: enums::Message, edited: bool) -> Vec<u8> {
    let update = if edited {
        enums::Update::EditMessage(types::UpdateEditMessage {
            message: msg,
            pts: 50,
            pts_count: 1,
        })
    } else {
        enums::Update::NewMessage(types::UpdateNewMessage {
            message: msg,
            pts: 50,
            pts_count: 1,
        })
    };
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![update],
        users: vec![],
        chats: vec![],
        date: 1_700_000_200,
        seq: 0,
    }))
    .to_bytes()
}

#[test]
fn checklist_create_decode_toggle_append_edit_and_service_actions() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 401 });
    let created_media = Arc::new(Mutex::new(Vec::<types::TodoList>::new()));
    let toggled_calls = Arc::new(Mutex::new(Vec::<(i32, Vec<i32>, Vec<i32>)>::new()));
    let appended_calls = Arc::new(Mutex::new(Vec::<(i32, Vec<(i32, String)>)>::new()));
    let edited_calls = Arc::new(Mutex::new(Vec::<(i32, types::TodoList)>::new()));
    let corrupt_next_edit = Arc::new(Mutex::new(false));

    let created_srv = Arc::clone(&created_media);
    let toggled_srv = Arc::clone(&toggled_calls);
    let appended_srv = Arc::clone(&appended_calls);
    let edited_srv = Arc::clone(&edited_calls);
    let corrupt_srv = Arc::clone(&corrupt_next_edit);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(alice_peer.clone(), 12)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(401, 1001, "Alice")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let initial_todo = todo_media(
                "Launch prep",
                &[(1, "Tag release"), (5, "Verify iOS")],
                vec![types::TodoCompletion {
                    id: 1,
                    completed_by: alice_peer.clone(),
                    date: 1_700_000_050,
                }],
                true,
                true,
            );
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![
                    message_with_media(10, alice_peer.clone(), None, true, initial_todo),
                    service_message(
                        11,
                        alice_peer.clone(),
                        enums::MessageAction::TodoCompletions(
                            types::MessageActionTodoCompletions {
                                completed: vec![1],
                                incompleted: vec![],
                            },
                        ),
                    ),
                    service_message(
                        12,
                        alice_peer.clone(),
                        enums::MessageAction::TodoAppendTasks(
                            types::MessageActionTodoAppendTasks {
                                list: vec![types::TodoItem {
                                    id: 5,
                                    title: text_with_entities("Verify iOS"),
                                }],
                            },
                        ),
                    ),
                ],
                topics: vec![],
                chats: vec![],
                users: vec![sample_user(401, 1001, "Alice")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if let Ok(req) = SendMedia::from_bytes(query)
            && let enums::InputMedia::Todo(todo) = req.media
        {
            lock(&created_srv).push(todo.todo.clone());
            let media = enums::MessageMedia::ToDo(types::MessageMediaToDo {
                todo: todo.todo,
                completions: None,
            });
            let msg = message_with_media(20, alice_peer.clone(), None, true, media);
            return Reply::Result(updates_for_message(msg, false));
        }

        if let Ok(req) = ToggleTodoCompleted::from_bytes(query) {
            lock(&toggled_srv).push((req.msg_id, req.completed.clone(), req.incompleted.clone()));
            let completions = if req.completed.contains(&5) {
                vec![
                    types::TodoCompletion {
                        id: 1,
                        completed_by: alice_peer.clone(),
                        date: 1_700_000_050,
                    },
                    types::TodoCompletion {
                        id: 5,
                        completed_by: alice_peer.clone(),
                        date: 1_700_000_090,
                    },
                ]
            } else {
                vec![]
            };
            let media = todo_media(
                "Launch prep",
                &[(1, "Tag release"), (5, "Verify iOS")],
                completions,
                true,
                true,
            );
            let msg = message_with_media(req.msg_id, alice_peer.clone(), None, true, media);
            return Reply::Result(updates_for_message(msg, true));
        }

        if let Ok(req) = AppendTodoList::from_bytes(query) {
            let items: Vec<(i32, String)> = req
                .list
                .iter()
                .map(|i| (i.id, i.title.text.clone()))
                .collect();
            lock(&appended_srv).push((req.msg_id, items));
            let media = todo_media(
                "Launch prep",
                &[
                    (1, "Tag release"),
                    (5, "Verify iOS"),
                    (6, "Ship Android"),
                    (7, "Write notes"),
                ],
                vec![],
                true,
                true,
            );
            let msg = message_with_media(req.msg_id, alice_peer.clone(), None, true, media);
            return Reply::Result(updates_for_message(msg, true));
        }

        if let Ok(req) = EditMessage::from_bytes(query)
            && let Some(enums::InputMedia::Todo(todo)) = req.media
        {
            if *lock(&corrupt_srv) {
                *lock(&corrupt_srv) = false;
                return Reply::Result(vec![0xde, 0xad, 0xbe, 0xef]);
            }
            lock(&edited_srv).push((req.id, todo.todo.clone()));
            let media = enums::MessageMedia::ToDo(types::MessageMediaToDo {
                todo: todo.todo,
                completions: None,
            });
            let msg = message_with_media(req.id, alice_peer.clone(), None, true, media);
            return Reply::Result(updates_for_message(msg, true));
        }

        Reply::Silence
    });

    let alice = ChatId::User(401);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));
    app.client.dispatch(ClientCommand::OpenChat(Some(alice)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() >= 3));

    // Verify decoded checklist + completer attribution + service message labels.
    {
        let snap = app.client.snapshot_ref();
        let msg = snap.active_messages.iter().find(|m| m.id == 10).unwrap();
        let Some(MessageAttachment::Checklist {
            title,
            items,
            others_can_append,
            others_can_complete,
        }) = msg.attachment.as_ref()
        else {
            panic!("expected checklist attachment");
        };
        assert_eq!(title, "Launch prep");
        assert!(*others_can_append);
        assert!(*others_can_complete);
        assert_eq!(items.len(), 2);
        assert!(items[0].completed);
        assert_eq!(items[0].completed_by_name.as_deref(), Some("Alice"));
        assert!(!items[1].completed);

        let svc_done = snap.active_messages.iter().find(|m| m.id == 11).unwrap();
        assert_eq!(svc_done.text, "Completed 1 checklist task");
        let svc_add = snap.active_messages.iter().find(|m| m.id == 12).unwrap();
        assert_eq!(svc_add.text, "Added 1 checklist task");
    }

    // Invalid drafts fail locally with 0 RPCs.
    app.client
        .dispatch(ClientCommand::CreateChecklist(ChecklistDraft {
            chat: alice,
            title: "   ".into(),
            items: vec!["One".into()],
            others_can_append: true,
            others_can_complete: true,
            reply_to_id: None,
        }));
    app.client.tick();
    assert!(lock(&created_media).is_empty());
    assert!(app.client.snapshot_ref().status_banner.is_some());

    app.client
        .dispatch(ClientCommand::CreateChecklist(ChecklistDraft {
            chat: alice,
            title: "Too many".into(),
            items: (1..=31).map(|i| format!("Task {i}")).collect(),
            others_can_append: true,
            others_can_complete: true,
            reply_to_id: None,
        }));
    app.client.tick();
    assert!(lock(&created_media).is_empty());

    // Valid CreateChecklist sends InputMediaTodo and ingests returned Updates.
    app.client
        .dispatch(ClientCommand::CreateChecklist(ChecklistDraft {
            chat: alice,
            title: "Sprint".into(),
            items: vec!["Design".into(), "Ship".into()],
            others_can_append: false,
            others_can_complete: true,
            reply_to_id: None,
        }));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 20)));
    {
        let created = lock(&created_media);
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].title.text, "Sprint");
        assert!(!created[0].others_can_append);
        assert!(created[0].others_can_complete);
        assert_eq!(created[0].list.len(), 2);
        assert_eq!(created[0].list[0].id, 1);
        assert_eq!(created[0].list[1].id, 2);
    }

    // Toggle completion + busy guard rejecting overlapping mutation on same (chat, msg_id).
    app.client.dispatch(ClientCommand::ToggleChecklistItem {
        chat: alice,
        message_id: 10,
        item_id: 5,
        completed: true,
    });
    app.client.dispatch(ClientCommand::ToggleChecklistItem {
        chat: alice,
        message_id: 10,
        item_id: 1,
        completed: false,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .find(|m| m.id == 10)
            .and_then(|m| match m.attachment.as_ref() {
                Some(MessageAttachment::Checklist { items, .. }) => {
                    Some(items.iter().filter(|i| i.completed).count() == 2)
                }
                _ => None,
            })
            .unwrap_or(false)
    }));
    assert_eq!(lock(&toggled_calls).len(), 1);
    assert_eq!(lock(&toggled_calls)[0], (10, vec![5], vec![]));

    // Append tasks assigns fresh sequential IDs past max existing ID (5 -> 6, 7).
    app.client.dispatch(ClientCommand::AppendChecklistItems {
        chat: alice,
        message_id: 10,
        items: vec!["Ship Android".into(), "Write notes".into()],
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .find(|m| m.id == 10)
            .and_then(|m| match m.attachment.as_ref() {
                Some(MessageAttachment::Checklist { items, .. }) => Some(items.len() == 4),
                _ => None,
            })
            .unwrap_or(false)
    }));
    assert_eq!(
        lock(&appended_calls)[0],
        (
            10,
            vec![(6, "Ship Android".into()), (7, "Write notes".into())]
        )
    );

    // Edit checklist preserves existing IDs and reserves deleted base IDs (6, 7 -> 8).
    app.client
        .dispatch(ClientCommand::EditChecklist(ChecklistEditDraft {
            chat: alice,
            message_id: 10,
            title: "Launch prep v2".into(),
            items: vec![
                (1, "Tag release".into()),
                (5, "Verify iOS".into()),
                (0, "Publish notes".into()),
            ],
            base_items: vec![
                (1, "Tag release".into()),
                (5, "Verify iOS".into()),
                (6, "Ship Android".into()),
                (7, "Write notes".into()),
            ],
            others_can_append: false,
            others_can_complete: true,
        }));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .find(|m| m.id == 10)
            .and_then(|m| match m.attachment.as_ref() {
                Some(MessageAttachment::Checklist { title, .. }) => Some(title == "Launch prep v2"),
                _ => None,
            })
            .unwrap_or(false)
    }));
    {
        let edited = lock(&edited_calls);
        assert_eq!(edited.len(), 1);
        assert_eq!(edited[0].0, 10);
        let ids: Vec<i32> = edited[0].1.list.iter().map(|i| i.id).collect();
        assert_eq!(ids, vec![1, 5, 8]);
    }

    // Undecodable Updates payload reports an error cleanly.
    *lock(&corrupt_next_edit) = true;
    app.client
        .dispatch(ClientCommand::EditChecklist(ChecklistEditDraft {
            chat: alice,
            message_id: 10,
            title: "Corrupt reply test".into(),
            items: vec![(1, "Keep".into())],
            base_items: vec![
                (1, "Tag release".into()),
                (5, "Verify iOS".into()),
                (8, "Publish notes".into()),
            ],
            others_can_append: true,
            others_can_complete: true,
        }));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("unexpected reply"))
    }));
}

#[test]
fn checklist_enforces_incoming_permissions_and_channel_rights() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 501 });
    let broadcast_peer = enums::Peer::Channel(types::PeerChannel { channel_id: 502 });
    let rpc_count = Arc::new(Mutex::new(0u32));
    let rpc_srv = Arc::clone(&rpc_count);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![
                    sample_dialog(alice_peer.clone(), 31),
                    sample_dialog(broadcast_peer.clone(), 1),
                ],
                messages: vec![],
                chats: vec![sample_channel(502, 2002, "Read-Only Broadcast", true)],
                users: vec![sample_user(501, 1002, "Alice")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let locked_todo = todo_media("Locked", &[(1, "Private task")], vec![], false, false);
            let open_todo = todo_media("Shared", &[(1, "Shared task")], vec![], true, true);
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![
                    message_with_media(
                        30,
                        alice_peer.clone(),
                        Some(alice_peer.clone()),
                        false,
                        locked_todo,
                    ),
                    message_with_media(
                        31,
                        alice_peer.clone(),
                        Some(alice_peer.clone()),
                        false,
                        open_todo,
                    ),
                ],
                topics: vec![],
                chats: vec![],
                users: vec![sample_user(501, 1002, "Alice")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if SendMedia::from_bytes(query).is_ok()
            || ToggleTodoCompleted::from_bytes(query).is_ok()
            || AppendTodoList::from_bytes(query).is_ok()
            || EditMessage::from_bytes(query).is_ok()
        {
            *lock(&rpc_srv) += 1;
            let media = todo_media(
                "Shared",
                &[(1, "Shared task"), (2, "Extra")],
                vec![],
                true,
                true,
            );
            let msg = message_with_media(
                31,
                alice_peer.clone(),
                Some(alice_peer.clone()),
                false,
                media,
            );
            return Reply::Result(updates_for_message(msg, true));
        }

        Reply::Silence
    });

    let alice = ChatId::User(501);
    let broadcast = ChatId::Channel(502);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() == 2));
    app.client.dispatch(ClientCommand::OpenChat(Some(alice)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));

    // Locked incoming checklist (id 30): toggle, append, and edit ALL blocked with 0 RPCs.
    app.client.dispatch(ClientCommand::ToggleChecklistItem {
        chat: alice,
        message_id: 30,
        item_id: 1,
        completed: true,
    });
    app.client.dispatch(ClientCommand::AppendChecklistItems {
        chat: alice,
        message_id: 30,
        items: vec!["Blocked".into()],
    });
    app.client
        .dispatch(ClientCommand::EditChecklist(ChecklistEditDraft {
            chat: alice,
            message_id: 30,
            title: "Hijack".into(),
            items: vec![(1, "Hijack".into())],
            base_items: vec![(1, "Private task".into())],
            others_can_append: true,
            others_can_complete: true,
        }));
    // Read-only broadcast channel: create blocked with 0 RPCs.
    app.client
        .dispatch(ClientCommand::CreateChecklist(ChecklistDraft {
            chat: broadcast,
            title: "No perms".into(),
            items: vec!["One".into()],
            others_can_append: true,
            others_can_complete: true,
            reply_to_id: None,
        }));
    // Open incoming checklist (id 31): edit STILL blocked (not outgoing), 0 RPCs.
    app.client
        .dispatch(ClientCommand::EditChecklist(ChecklistEditDraft {
            chat: alice,
            message_id: 31,
            title: "Not mine".into(),
            items: vec![(1, "Shared task".into())],
            base_items: vec![(1, "Shared task".into())],
            others_can_append: true,
            others_can_complete: true,
        }));
    for _ in 0..6 {
        app.client.tick();
    }
    assert_eq!(*lock(&rpc_count), 0);

    // Open incoming checklist (id 31): toggle IS allowed!
    app.client.dispatch(ClientCommand::ToggleChecklistItem {
        chat: alice,
        message_id: 31,
        item_id: 1,
        completed: true,
    });
    assert!(app.tick_until(|_| *lock(&rpc_count) == 1));

    // Open incoming checklist (id 31): append IS allowed!
    app.client.dispatch(ClientCommand::AppendChecklistItems {
        chat: alice,
        message_id: 31,
        items: vec!["Extra".into()],
    });
    assert!(app.tick_until(|_| *lock(&rpc_count) == 2));
}

#[test]
fn checklist_edit_rejects_concurrent_append_reserves_deleted_ids_and_guards_overflow() {
    let alice_peer = enums::Peer::User(types::PeerUser { user_id: 601 });
    let edited_calls = Arc::new(Mutex::new(Vec::<(i32, types::TodoList)>::new()));
    let append_calls = Arc::new(Mutex::new(0u32));
    let edited_srv = Arc::clone(&edited_calls);
    let append_srv = Arc::clone(&append_calls);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = GetDialogs::from_bytes(query) {
            if req.folder_id == Some(1) {
                let empty = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    topics: None,
                }));
                return Reply::Result(empty.to_bytes());
            }
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(alice_peer.clone(), 42)],
                messages: vec![],
                chats: vec![],
                users: vec![sample_user(601, 1003, "Alice")],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if GetHistory::from_bytes(query).is_ok() {
            let live_todo = todo_media(
                "Shared sprint",
                &[(1, "Alpha"), (5, "Beta")],
                vec![],
                true,
                true,
            );
            let maxed_todo = todo_media("Maxed IDs", &[(i32::MAX, "Ceiling")], vec![], true, true);
            let slice = enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                messages: vec![
                    message_with_media(41, alice_peer.clone(), None, true, live_todo),
                    message_with_media(42, alice_peer.clone(), None, true, maxed_todo),
                ],
                topics: vec![],
                chats: vec![],
                users: vec![sample_user(601, 1003, "Alice")],
            }));
            return Reply::Result(slice.to_bytes());
        }

        if let Ok(req) = AppendTodoList::from_bytes(query) {
            *lock(&append_srv) += 1;
            let media = todo_media(
                "Shared sprint",
                &[(1, "Alpha"), (5, "Beta"), (6, "Remote task")],
                vec![],
                true,
                true,
            );
            let msg = message_with_media(req.msg_id, alice_peer.clone(), None, true, media);
            return Reply::Result(updates_for_message(msg, true));
        }

        if let Ok(req) = EditMessage::from_bytes(query)
            && let Some(enums::InputMedia::Todo(todo)) = req.media
        {
            lock(&edited_srv).push((req.id, todo.todo.clone()));
            let media = enums::MessageMedia::ToDo(types::MessageMediaToDo {
                todo: todo.todo,
                completions: None,
            });
            let msg = message_with_media(req.id, alice_peer.clone(), None, true, media);
            return Reply::Result(updates_for_message(msg, true));
        }

        Reply::Silence
    });

    let alice = ChatId::User(601);
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == alice)));
    app.client.dispatch(ClientCommand::OpenChat(Some(alice)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 2));

    // 1. Capture base_items at [(1, "Alpha"), (5, "Beta")], then a concurrent append adds (6, "Remote task").
    let stale_base = vec![(1, "Alpha".into()), (5, "Beta".into())];
    app.client.dispatch(ClientCommand::AppendChecklistItems {
        chat: alice,
        message_id: 41,
        items: vec!["Remote task".into()],
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .find(|m| m.id == 41)
            .and_then(|m| match m.attachment.as_ref() {
                Some(MessageAttachment::Checklist { items, .. }) => Some(items.len() == 3),
                _ => None,
            })
            .unwrap_or(false)
    }));

    // Submitting an edit against the stale base_items fails locally with Conflict and 0 EditMessage RPCs.
    app.client
        .dispatch(ClientCommand::EditChecklist(ChecklistEditDraft {
            chat: alice,
            message_id: 41,
            title: "Stale edit".into(),
            items: vec![(1, "Alpha".into()), (0, "Local addition".into())],
            base_items: stale_base,
            others_can_append: true,
            others_can_complete: true,
        }));
    app.client.tick();
    assert!(lock(&edited_calls).is_empty());
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("changed while you were editing"))
    );

    // 2. Deleting the highest-ID item (6) and adding a replacement assigns 7, never reusing 6.
    app.client
        .dispatch(ClientCommand::EditChecklist(ChecklistEditDraft {
            chat: alice,
            message_id: 41,
            title: "Fresh IDs".into(),
            items: vec![
                (1, "Alpha".into()),
                (5, "Beta".into()),
                (0, "Replacement".into()),
            ],
            base_items: vec![
                (1, "Alpha".into()),
                (5, "Beta".into()),
                (6, "Remote task".into()),
            ],
            others_can_append: true,
            others_can_complete: true,
        }));
    assert!(app.tick_until(|_| lock(&edited_calls).len() == 1));
    let ids: Vec<i32> = lock(&edited_calls)[0].1.list.iter().map(|i| i.id).collect();
    assert_eq!(ids, vec![1, 5, 7]);

    // 3. Checklist at i32::MAX rejects both append and edit-add locally with IdOverflow (0 extra RPCs).
    let appends_before = *lock(&append_calls);
    app.client.dispatch(ClientCommand::AppendChecklistItems {
        chat: alice,
        message_id: 42,
        items: vec!["Overflow append".into()],
    });
    app.client.tick();
    assert_eq!(*lock(&append_calls), appends_before);
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("maximum limit"))
    );

    app.client
        .dispatch(ClientCommand::EditChecklist(ChecklistEditDraft {
            chat: alice,
            message_id: 42,
            title: "Overflow edit".into(),
            items: vec![(i32::MAX, "Ceiling".into()), (0, "Overflow row".into())],
            base_items: vec![(i32::MAX, "Ceiling".into())],
            others_can_append: true,
            others_can_complete: true,
        }));
    app.client.tick();
    assert_eq!(lock(&edited_calls).len(), 1);
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("maximum limit"))
    );
}
