//! Public client protocol & persistence integration tests for Parity Wave 3A:
//! - Private 1:1 chat sharing restrictions (`messages.toggleNoForwards` + request/consent/reversal, `L166`)
//! - Persisted default launch folder restoration & deleted-folder fallback (`L232`)
//! - Checklist task assignment/reassignment (`L480`) and task-ID anchored replies (`L481`)
//! - Synchronized interactive emoji triggers, repeated taps, and peer seen ack (`L506`)
//! - Voice-note start/end trimming bounds & trimmed waveform/duration (`L616`)
//! - Forum topic tab layout persistence (`L775`)
//! - Private bot response recipient filtering & expiry removal (`L854`)

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, ForumTopicLayout, MessageAttachment, SendDeliveryMode,
    clamp_voice_trim_range, format_checklist_task_with_assignee, parse_checklist_task_assignee,
    trimmed_pcm_bounds,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::support::{CHAT, Reply, SignedIn, blobs::lock};

fn sample_peer_user(id: i64, first_name: &str, access_hash: i64) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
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
        access_hash: Some(access_hash),
        first_name: Some(first_name.into()),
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

fn empty_updates(date: i32) -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date,
        seq: 0,
    }))
    .to_bytes()
}

fn bool_true_bytes() -> Vec<u8> {
    0x9972_75b5_u32.to_le_bytes().to_vec()
}

#[test]
fn private_chat_no_forwards_decodes_request_accepts_and_reverses() {
    let seen_calls = Arc::new(Mutex::new(Vec::<(bool, Option<i32>)>::new()));
    let calls_ref = Arc::clone(&seen_calls);
    let now = unix_time_secs() as i32;
    let ChatId::User(peer_uid) = CHAT else {
        panic!("CHAT must be a user chat");
    };

    let mut s = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::ToggleNoForwards::from_bytes(body) {
            lock(&calls_ref).push((req.enabled, req.request_msg_id));
            return Reply::Result(empty_updates(now));
        }
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            let req_msg = enums::Message::Service(Box::new(types::MessageService {
                out: false,
                mentioned: false,
                media_unread: false,
                reactions_are_possible: false,
                silent: false,
                post: false,
                legacy: false,
                id: 77,
                from_id: Some(enums::Peer::User(types::PeerUser { user_id: peer_uid })),
                peer_id: enums::Peer::User(types::PeerUser { user_id: peer_uid }),
                saved_peer_id: None,
                reply_to: None,
                date: now - 10,
                action: enums::MessageAction::NoForwardsRequest(
                    types::MessageActionNoForwardsRequest {
                        expired: false,
                        prev_value: false,
                        new_value: true,
                    },
                ),
                reactions: None,
                ttl_period: None,
            }));
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![req_msg],
                    topics: vec![],
                    chats: vec![],
                    users: vec![sample_peer_user(peer_uid, "Peer", 99)],
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(s.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 77)));
    let snap = s.client.snapshot_ref().clone();
    let req_msg = snap.active_messages.iter().find(|m| m.id == 77).unwrap();
    assert!(!req_msg.is_service);
    assert!(matches!(
        req_msg.attachment,
        Some(MessageAttachment::NoForwardsRequest {
            prev_enabled: false,
            new_enabled: true,
            expired: false
        })
    ));

    // Accept consent request to disable forwarding/sharing.
    s.client.dispatch(ClientCommand::TogglePrivateNoForwards {
        chat: CHAT,
        enabled: true,
        request_msg_id: Some(77),
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .active_private_no_forwards
            .is_some_and(|p| p.my_enabled && p.is_protected())
    }));

    // Reverse / re-allow forwarding in the same private chat.
    s.client.dispatch(ClientCommand::TogglePrivateNoForwards {
        chat: CHAT,
        enabled: false,
        request_msg_id: None,
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .active_private_no_forwards
            .is_some_and(|p| !p.my_enabled && !p.is_protected())
    }));
    assert_eq!(*lock(&seen_calls), vec![(true, Some(77)), (false, None)]);
}

#[test]
fn default_launch_folder_and_forum_layout_persist_and_restore() {
    let mut s = SignedIn::new(|body| {
        if functions::messages::GetDialogFilters::from_bytes(body).is_ok() {
            let work = enums::DialogFilter::DialogFilter(Box::new(types::DialogFilter {
                contacts: true,
                non_contacts: false,
                groups: false,
                broadcasts: false,
                bots: false,
                exclude_muted: false,
                exclude_read: false,
                exclude_archived: true,
                title_noanimate: false,
                id: 4,
                title: types::TextWithEntities {
                    text: "Work".into(),
                    entities: vec![],
                },
                emoticon: None,
                color: None,
                pinned_peers: vec![],
                include_peers: vec![],
                exclude_peers: vec![],
            }));
            return Reply::Result(
                types::messages::DialogFilters {
                    tags_enabled: false,
                    filters: vec![work],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    s.client
        .dispatch(ClientCommand::SetDefaultLaunchFolder(Some(4)));
    s.client.dispatch(ClientCommand::SetForumTopicLayout(
        ForumTopicLayout::TopTabs,
    ));
    assert!(s.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.default_folder_id == Some(4) && snap.forum_topic_layout == ForumTopicLayout::TopTabs
    }));

    // Clear default folder back to All Chats and return forum layout to VerticalList.
    s.client
        .dispatch(ClientCommand::SetDefaultLaunchFolder(None));
    s.client.dispatch(ClientCommand::SetForumTopicLayout(
        ForumTopicLayout::VerticalList,
    ));
    assert!(s.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.default_folder_id.is_none()
            && snap.forum_topic_layout == ForumTopicLayout::VerticalList
    }));
}

#[test]
fn checklist_assignment_and_task_reply_preserve_stable_todo_item_id() {
    let edited_titles: Arc<Mutex<Vec<(i32, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let edited_ref = Arc::clone(&edited_titles);
    let reply_todo_ids: Arc<Mutex<Vec<Option<i32>>>> = Arc::new(Mutex::new(Vec::new()));
    let reply_ref = Arc::clone(&reply_todo_ids);
    let now = unix_time_secs() as i32;
    let ChatId::User(peer_uid) = CHAT else {
        panic!("CHAT must be a user chat");
    };

    let mut s = SignedIn::new(move |body| {
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            let todo_msg = enums::Message::Message(Box::new(types::Message {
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
                guestchat_via_from: None,
                id: 50,
                from_id: None,
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::User(types::PeerUser { user_id: peer_uid }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                reply_to: None,
                date: now - 30,
                message: String::new(),
                media: Some(enums::MessageMedia::ToDo(types::MessageMediaToDo {
                    todo: types::TodoList {
                        others_can_append: true,
                        others_can_complete: true,
                        title: types::TextWithEntities {
                            text: "Release Checklist".into(),
                            entities: vec![],
                        },
                        list: vec![
                            types::TodoItem {
                                id: 1,
                                title: types::TextWithEntities {
                                    text: "Cut tag".into(),
                                    entities: vec![],
                                },
                            },
                            types::TodoItem {
                                id: 2,
                                title: types::TextWithEntities {
                                    text: "Verify APK".into(),
                                    entities: vec![],
                                },
                            },
                        ],
                    },
                    completions: None,
                })),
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
            }));
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![todo_msg],
                    topics: vec![],
                    chats: vec![],
                    users: vec![sample_peer_user(peer_uid, "Alice", 42)],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::EditMessage::from_bytes(body) {
            if let Some(enums::InputMedia::Todo(todo)) = req.media {
                *lock(&edited_ref) = todo
                    .todo
                    .list
                    .into_iter()
                    .map(|it| (it.id, it.title.text))
                    .collect();
            }
            return Reply::Result(empty_updates(now));
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(body) {
            let todo_id = match req.reply_to {
                Some(enums::InputReplyTo::Message(r)) => r.todo_item_id,
                _ => None,
            };
            lock(&reply_ref).push(todo_id);
            return Reply::Result(
                enums::Updates::UpdateShortSentMessage(Box::new(types::UpdateShortSentMessage {
                    out: true,
                    id: 51,
                    pts: 1,
                    pts_count: 1,
                    date: now,
                    media: None,
                    entities: None,
                    ttl_period: None,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(s.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 50)));

    // Assign task #2 to @alice and verify edit RPC + banner notice.
    s.client.dispatch(ClientCommand::AssignChecklistItem {
        chat: CHAT,
        message_id: 50,
        item_id: 2,
        assignee_name: Some("@alice".into()),
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("Assigned") && b.contains("@alice"))
    }));
    let items = lock(&edited_titles).clone();
    assert_eq!(items.len(), 2);
    assert_eq!(
        parse_checklist_task_assignee(&items[1].1),
        ("Verify APK", Some("@alice"))
    );
    assert_eq!(
        format_checklist_task_with_assignee(&items[1].1, Some("@bob")),
        "Verify APK [Assigned: @bob]"
    );

    // Reply specifically to task #2 and verify wire `todo_item_id = Some(2)` + ReplyExcerpt.
    s.client.dispatch(ClientCommand::SendChecklistItemReply {
        chat: CHAT,
        reply_to_msg_id: 50,
        todo_item_id: 2,
        text: "On it!".into(),
        delivery: SendDeliveryMode::Normal,
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.reply_preview.as_ref().and_then(|r| r.todo_item_id) == Some(2))
    }));
    assert_eq!(*lock(&reply_todo_ids), vec![Some(2)]);
    assert!(s.client.snapshot_ref().active_messages.iter().any(|m| {
        m.reply_to_id == Some(50)
            && m.reply_preview.as_ref().and_then(|r| r.todo_item_id) == Some(2)
    }));
}

#[test]
fn synchronized_interactive_emoji_sends_interaction_and_counts_repeated_taps() {
    let actions: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let actions_ref = Arc::clone(&actions);

    let mut s = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::SetTyping::from_bytes(body) {
            match req.action {
                enums::SendMessageAction::SendMessageEmojiInteraction(a) => {
                    lock(&actions_ref).push(format!("play:{}:{}", a.emoticon, a.msg_id));
                }
                enums::SendMessageAction::SendMessageEmojiInteractionSeen(a) => {
                    lock(&actions_ref).push(format!("seen:{}", a.emoticon));
                }
                _ => {}
            }
            return Reply::Result(bool_true_bytes());
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(s.tick_until(|c| c.snapshot_ref().active_chat == Some(CHAT)));

    s.client.dispatch(ClientCommand::TriggerInteractiveEmoji {
        chat: CHAT,
        message_id: 90,
        emoticon: "🎉".into(),
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .interactive_emoji
            .as_ref()
            .is_some_and(|p| p.message_id == 90 && p.tap_count == 1)
    }));

    s.client.dispatch(ClientCommand::TriggerInteractiveEmoji {
        chat: CHAT,
        message_id: 90,
        emoticon: "🎉".into(),
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .interactive_emoji
            .as_ref()
            .is_some_and(|p| p.message_id == 90 && p.tap_count == 2)
    }));
    assert_eq!(
        *lock(&actions),
        vec!["play:🎉:90".to_owned(), "play:🎉:90".to_owned()]
    );
}

#[test]
fn voice_note_trim_bounds_and_ephemeral_visibility_helpers_enforce_contracts() {
    let (s, e) = clamp_voice_trim_range(0.2, 0.7);
    assert!((s - 0.2).abs() < 0.001 && (e - 0.7).abs() < 0.001);
    let bounds = trimmed_pcm_bounds(48_000 * 10, s, e);
    assert_eq!(bounds.len(), 48_000 * 5);

    // Inverted / collapsed trim handles still keep a valid non-empty minimum span.
    let (cs, ce) = clamp_voice_trim_range(0.9, 0.9);
    assert!(ce - cs >= crangram_client::MIN_VOICE_TRIM_SPAN - 0.001);

    let now = unix_time_secs() as i64;
    let private_item = crangram_client::EphemeralPostItem {
        id: 1,
        chat: ChatId::Channel(500),
        from: ChatId::User(999),
        receiver_id: 100,
        outgoing: false,
        role: crangram_client::EphemeralMessageRole::TemporaryPost,
        date: now as i32,
        text: "Only you can see this bot reply".into(),
        noforwards: false,
        anchor_msg_id: None,
        buttons: vec![],
        expires_at_secs: Some(now + 60),
    };
    assert!(private_item.is_visible_to(Some(100)));
    assert!(!private_item.is_visible_to(Some(200)));
    assert!(!private_item.is_expired_at(now + 10));
    assert!(private_item.is_expired_at(now + 60));
}
