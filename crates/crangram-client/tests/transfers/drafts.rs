//! Draft updates cross the public command and in-memory Telegram boundary.
use crangram_client::{ChatId, ClientCommand, storage};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions::messages, types},
};

use super::{
    dialogs::{forum_dialogs, forum_peer},
    forum::FORUM,
    support::{Reply, SignedIn, calls},
};

const CHAT: ChatId = ChatId::Channel(FORUM);

pub(super) fn incoming(
    date: i32,
    text: Option<&str>,
    topic: Option<i32>,
) -> types::UpdateDraftMessage {
    let draft = match text {
        None => enums::DraftMessage::Empty(types::DraftMessageEmpty {
            date: Some(date),
            ai_style: None,
        }),
        Some(text) => enums::DraftMessage::DraftMessage(Box::new(types::DraftMessage {
            date,
            message: text.into(),
            invert_media: false,
            no_webpage: false,
            reply_to: None,
            entities: None,
            media: None,
            effect: None,
            suggested_post: None,
            rich_message: None,
            ai_style: None,
        })),
    };
    types::UpdateDraftMessage {
        peer: forum_peer(),
        draft,
        top_msg_id: topic,
        saved_peer_id: None,
    }
}

pub(super) fn deliver_draft(app: &mut SignedIn, update: types::UpdateDraftMessage) {
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DraftMessage(Box::new(update)),
            date: 10,
        }
        .to_bytes(),
    );
}

fn open(save: Option<bool>) -> SignedIn {
    open_with_draft(save, None)
}

fn open_with_draft(save: Option<bool>, initial: Option<enums::DraftMessage>) -> SignedIn {
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut dialogs = forum_dialogs();
            if let enums::Dialog::Dialog(chat) = &mut dialogs.dialogs[0] {
                chat.folder_id = None;
                chat.draft.clone_from(&initial);
            }
            return Reply::Result(dialogs.to_bytes());
        }
        if calls::<messages::SaveDraft>(query) {
            return Reply::Result(save.expect("received draft must never echo").to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client.tick();
    app
}

fn draft(app: &SignedIn) -> Option<&str> {
    app.client
        .snapshot_ref()
        .dialogs
        .iter()
        .find(|d| d.id == CHAT)
        .expect("forum")
        .draft
        .as_deref()
}

#[test]
fn popout_send_targets_captured_topic_preserves_main_draft_and_armed_effect_and_rejects_cleanly() {
    use std::sync::{Arc, Mutex};

    use crangram_client::client::DispatchFeedback;

    const PRIVATE_USER: i64 = 555;
    const PRIVATE_CHAT: ChatId = ChatId::User(PRIVATE_USER);

    let sent_messages = Arc::new(Mutex::new(Vec::<messages::SendMessage>::new()));
    let sent_srv = Arc::clone(&sent_messages);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query) {
            return Reply::Result(if req.folder_id != Some(1) {
                let mut dialogs = forum_dialogs();
                if let enums::Dialog::Dialog(chat) = &mut dialogs.dialogs[0] {
                    chat.folder_id = None;
                }
                dialogs
                    .dialogs
                    .push(enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: enums::Peer::User(types::PeerUser {
                            user_id: PRIVATE_USER,
                        }),
                        top_message: 1,
                        read_inbox_max_id: 1,
                        read_outbox_max_id: 1,
                        unread_count: 0,
                        unread_mentions_count: 0,
                        unread_reactions_count: 0,
                        unread_poll_votes_count: 0,
                        notify_settings: super::dialogs::settings(0),
                        pts: None,
                        draft: None,
                        folder_id: None,
                        ttl_period: None,
                    })));
                dialogs
                    .users
                    .push(super::member_directory::user(PRIVATE_USER));
                dialogs.to_bytes()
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
        if messages::GetForumTopics::from_bytes(query).is_ok() {
            return Reply::Result(
                super::forum::page(
                    2,
                    vec![
                        super::forum::topic(42, "Topic A", 10, 0),
                        super::forum::topic(99, "Topic B", 20, 0),
                    ],
                )
                .to_bytes(),
            );
        }
        if messages::GetHistory::from_bytes(query).is_ok()
            || messages::GetReplies::from_bytes(query).is_ok()
        {
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if messages::SaveDraft::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if messages::GetAvailableEffects::from_bytes(query).is_ok() {
            return Reply::Result(
                enums::messages::AvailableEffects::AvailableEffects(
                    types::messages::AvailableEffects {
                        hash: 1,
                        effects: vec![types::AvailableEffect {
                            premium_required: false,
                            id: 5159385139981059251,
                            emoticon: "❤️".into(),
                            static_icon_id: None,
                            effect_sticker_id: 1001,
                            effect_animation_id: None,
                        }],
                        documents: vec![],
                    },
                )
                .to_bytes(),
            );
        }
        if let Ok(req) = messages::SendMessage::from_bytes(query) {
            sent_srv.lock().expect("lock").push(req);
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_000,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        let dialogs = &c.snapshot_ref().dialogs;
        dialogs.iter().any(|d| d.id == CHAT) && dialogs.iter().any(|d| d.id == PRIVATE_CHAT)
    }));

    // 1. Forum popout: save drafts in main chat & topic 42, switch main pane to topic 99,
    //    then send from a popout captured on topic 42.
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: "Main composer draft".into(),
    });
    app.client.dispatch(ClientCommand::SaveTopicDraft {
        chat: CHAT,
        topic_id: 42,
        text: "Topic 42 composer draft".into(),
    });
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: Some(99),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_forum_topic_id == Some(99)));

    let feedback = app
        .client
        .dispatch_with_feedback(ClientCommand::SendPopoutText {
            chat: CHAT,
            topic_id: Some(42),
            text: "Popout to topic A".into(),
        });
    assert_eq!(feedback, DispatchFeedback::Handled);
    app.client.tick();

    {
        let sent = sent_messages.lock().expect("lock");
        assert_eq!(sent.len(), 1);
        let req = &sent[0];
        assert_eq!(req.message, "Popout to topic A");
        assert!(!req.clear_draft, "popout send must never clear main draft");
        assert_eq!(
            req.effect, None,
            "popout send must never consume armed effect"
        );
        let reply_msg_id = match &req.reply_to {
            Some(enums::InputReplyTo::Message(m)) => (m.reply_to_msg_id, m.top_msg_id),
            other => panic!("expected forum topic reply_to for topic 42, got {other:?}"),
        };
        assert_eq!(reply_msg_id, (42, None));
    }

    assert_eq!(draft(&app), Some("Main composer draft"));
    assert_eq!(
        storage::load_topic_drafts()
            .expect("topics")
            .get(&(CHAT.stable_key(), 42))
            .map(String::as_str),
        Some("Topic 42 composer draft")
    );
    assert!(
        !app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.text == "Popout to topic A"),
        "popout message for topic 42 must not leak into active topic 99 view"
    );

    // 2. Private chat popout: arm an effect & save a main draft, then send from popout.
    //    Popout send must NOT clear the draft and must NOT consume the armed effect!
    app.client
        .dispatch(ClientCommand::OpenChat(Some(PRIVATE_CHAT)));
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: PRIVATE_CHAT,
        text: "Private composer draft".into(),
    });
    app.client.dispatch(ClientCommand::LoadMessageEffects);
    assert!(app.tick_until(|c| {
        !c.snapshot_ref()
            .effects_dice_emoji
            .available_effects
            .is_empty()
    }));
    app.client.dispatch(ClientCommand::SelectMessageEffect(Some(
        5159385139981059251,
    )));
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        Some(5159385139981059251),
        "armed effect must be active on private chat before popout send"
    );

    let private_feedback = app
        .client
        .dispatch_with_feedback(ClientCommand::SendPopoutText {
            chat: PRIVATE_CHAT,
            topic_id: None,
            text: "Popout to private".into(),
        });
    assert_eq!(private_feedback, DispatchFeedback::Handled);
    app.client.tick();

    {
        let sent = sent_messages.lock().expect("lock");
        assert_eq!(sent.len(), 2);
        let req = &sent[1];
        assert_eq!(req.message, "Popout to private");
        assert!(
            !req.clear_draft,
            "private popout send must never clear main draft"
        );
        assert_eq!(
            req.effect, None,
            "private popout send must never consume armed effect"
        );
    }
    assert_eq!(
        app.client
            .snapshot_ref()
            .dialogs
            .iter()
            .find(|d| d.id == PRIVATE_CHAT)
            .and_then(|d| d.draft.as_deref()),
        Some("Private composer draft")
    );
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        Some(5159385139981059251),
        "armed effect must stay armed after private popout send"
    );

    // 3. Invalid topic rejection returns KeepDraft without sending an RPC or clearing drafts/effects.
    let rejected = app
        .client
        .dispatch_with_feedback(ClientCommand::SendPopoutText {
            chat: PRIVATE_CHAT,
            topic_id: Some(42),
            text: "Should stay in popout".into(),
        });
    assert_eq!(rejected, DispatchFeedback::KeepDraft);
    assert_eq!(sent_messages.lock().expect("lock").len(), 2);
    assert_eq!(
        app.client
            .snapshot_ref()
            .effects_dice_emoji
            .selected_effect_id,
        Some(5159385139981059251)
    );
}

#[test]
fn edits_and_clears_follow_the_addressed_thread_and_ignore_stale_or_saved_peer_updates() {
    let mut saved = incoming(8, Some("different folder"), None);
    saved.saved_peer_id = Some(forum_peer());
    let mut app = open(None);
    let second = Some("second 🦀 ");
    for (update, expected) in [
        (incoming(1, Some("first"), None), Some("first")),
        (incoming(2, second, None), second),
        (incoming(1, None, None), second),
        (saved, second),
        (incoming(3, Some("topic draft"), Some(42)), second),
        (incoming(4, None, None), None),
        (incoming(3, Some("late"), None), None),
    ] {
        deliver_draft(&mut app, update);
        assert_eq!(draft(&app), expected);
    }
    let key = CHAT.stable_key();
    assert!(!storage::load_drafts().expect("chats").contains_key(&key));
    assert_eq!(
        storage::load_topic_drafts().expect("topics")[&(key, 42)],
        "topic draft"
    );
}

#[test]
fn another_device_can_replace_a_confirmed_save_but_cannot_erase_a_rejected_edit() {
    for accepted in [false, true] {
        let mut app = open(Some(accepted));
        app.client.dispatch(ClientCommand::SaveDraft {
            chat: CHAT,
            text: "local".into(),
        });
        app.client.tick();
        deliver_draft(&mut app, incoming(6, Some("newer"), None));
        assert_eq!(draft(&app), Some(if accepted { "newer" } else { "local" }));
    }
}

#[test]
fn a_dialog_page_restores_the_preview_before_live_updates_arrive() {
    let mut update = incoming(1, Some("https://example.org/guide"), None);
    let enums::DraftMessage::DraftMessage(body) = &mut update.draft else {
        panic!("expected text draft")
    };
    body.invert_media = true;
    let mut app = open_with_draft(None, Some(update.draft));
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    assert_eq!(draft(&app), Some("https://example.org/guide"));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().active_draft_preview,
        crangram_client::DraftPreviewPreference::MediaAbove
    );
}

#[test]
fn the_active_chat_publishes_preview_only_updates_without_resaving_them() {
    use crangram_client::DraftPreviewPreference as Preference;

    let mut app = open(None);
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    let mut update = incoming(1, Some("https://example.org/guide"), None);
    deliver_draft(&mut app, update.clone());
    assert_eq!(
        app.client.snapshot_ref().active_draft_preview,
        Preference::Automatic
    );
    let enums::DraftMessage::DraftMessage(body) = &mut update.draft else {
        panic!("expected text draft")
    };
    body.date += 1;
    body.no_webpage = true;
    deliver_draft(&mut app, update);
    assert_eq!(
        app.client.snapshot_ref().active_draft_preview,
        Preference::Disabled
    );
    deliver_draft(&mut app, incoming(3, None, None));
    assert_eq!(
        app.client.snapshot_ref().active_draft_preview,
        Preference::Automatic
    );
}

#[test]
fn losing_the_last_link_forgets_the_preview_choice() {
    use crangram_client::{DraftPreviewPreference, client::DraftTarget};

    let mut app = open(Some(true));
    let target = DraftTarget {
        chat: CHAT,
        topic_id: None,
    };
    for replacement in ["Text alone", ""] {
        app.client
            .dispatch(target.command("[guide](https://example.org/guide)".into()));
        app.client
            .dispatch(ClientCommand::SetDraftPreviewPreference {
                target,
                preference: DraftPreviewPreference::Disabled,
            });
        assert_eq!(
            app.client.draft_preview_preference(target),
            DraftPreviewPreference::Disabled
        );
        app.client.dispatch(target.command(replacement.into()));
        assert_eq!(
            app.client.draft_preview_preference(target),
            DraftPreviewPreference::Automatic
        );
    }
}

#[test]
fn rich_draft_entities_and_link_preview_preferences_sync_and_survive_restart() {
    use std::sync::{Arc, Mutex};

    use crangram_client::{DraftPreviewPreference, TelegramClient, client::DraftTarget};

    let recorded = Arc::new(Mutex::new(Vec::<(bool, bool, String, usize)>::new()));
    let seen = Arc::clone(&recorded);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query) {
            return Reply::Result(if req.folder_id != Some(1) {
                unarchived_forum()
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
        if let Ok(req) = messages::SaveDraft::from_bytes(query) {
            seen.lock().expect("lock").push((
                req.no_webpage,
                req.invert_media,
                req.message,
                req.entities.as_ref().map_or(0, Vec::len),
            ));
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));

    let target = DraftTarget {
        chat: CHAT,
        topic_id: None,
    };
    app.client
        .dispatch(ClientCommand::SetDraftPreviewPreference {
            target,
            preference: DraftPreviewPreference::Disabled,
        });
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: "See **bold** and [docs](https://example.org)".into(),
    });
    app.client.tick();

    {
        let calls = recorded.lock().expect("lock");
        let last = calls.last().expect("SaveDraft recorded");
        assert!(last.0, "no_webpage must be true for Disabled preference");
        assert!(
            !last.1,
            "invert_media must be false for Disabled preference"
        );
        assert_eq!(last.2, "See bold and docs");
        assert_eq!(last.3, 2, "bold + link entities must be encoded");
    }

    // Remote device sends a formatted draft with invert_media=true; local client reconstructs Markdown & preference.
    let remote = types::UpdateDraftMessage {
        peer: forum_peer(),
        top_msg_id: None,
        saved_peer_id: None,
        draft: enums::DraftMessage::DraftMessage(Box::new(types::DraftMessage {
            no_webpage: false,
            invert_media: true,
            reply_to: None,
            message: "Hello italic secret".into(),
            entities: Some(vec![
                enums::MessageEntity::Italic(types::MessageEntityItalic {
                    offset: 6,
                    length: 6,
                }),
                enums::MessageEntity::Spoiler(types::MessageEntitySpoiler {
                    offset: 13,
                    length: 6,
                }),
            ]),
            date: 10,
            media: None,
            effect: None,
            suggested_post: None,
            ai_style: None,
            rich_message: None,
        })),
    };
    deliver_draft(&mut app, remote);
    assert_eq!(draft(&app), Some("Hello __italic__ ||secret||"));
    assert_eq!(
        app.client.draft_preview_preference(target),
        DraftPreviewPreference::MediaAbove
    );

    // Restart preserves both the reconstructed Markdown draft and the MediaAbove preference.
    let restarted = TelegramClient::new();
    assert_eq!(
        restarted.draft_preview_preference(target),
        DraftPreviewPreference::MediaAbove
    );
    assert_eq!(
        storage::load_drafts().expect("drafts")[&CHAT.stable_key()],
        "Hello __italic__ ||secret||"
    );
}

fn unarchived_forum() -> Vec<u8> {
    let mut dialogs = forum_dialogs();
    if let enums::Dialog::Dialog(chat) = &mut dialogs.dialogs[0] {
        chat.folder_id = None;
    }
    dialogs.to_bytes()
}

pub(super) fn quoted_update(date: i32, topic: Option<i32>) -> types::UpdateDraftMessage {
    let mut update = incoming(date, Some("A draft"), topic);
    let target = crangram_client::client::DraftTarget {
        chat: CHAT,
        topic_id: topic,
    };
    let enums::DraftMessage::DraftMessage(body) = &mut update.draft else {
        panic!("text draft")
    };
    body.reply_to = target.reply_header(Some(93));
    let Some(enums::InputReplyTo::Message(header)) = &mut body.reply_to else {
        panic!("reply")
    };
    header.quote_text = Some("A🌙".into());
    header.quote_offset = Some(7);
    header.quote_entities = Some(vec![enums::MessageEntity::Bold(types::MessageEntityBold {
        offset: 0,
        length: 3,
    })]);
    update
}

fn external_update(date: i32, topic: Option<i32>) -> types::UpdateDraftMessage {
    let mut external = quoted_update(date, topic);
    let enums::DraftMessage::DraftMessage(body) = &mut external.draft else {
        panic!("draft")
    };
    let Some(enums::InputReplyTo::Message(header)) = &mut body.reply_to else {
        panic!("reply")
    };
    header.reply_to_peer_id = Some(enums::InputPeer::Chat(types::InputPeerChat { chat_id: 11 }));
    external
}

#[test]
fn editing_a_cross_chat_draft_after_restart_preserves_source_and_topic() {
    let (mut app, saved) = capture_drafts();
    deliver_draft(&mut app, external_update(5, Some(42)));
    app.client = crangram_client::TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == CHAT)));
    app.client.dispatch(ClientCommand::SaveTopicDraft {
        chat: CHAT,
        topic_id: 42,
        text: "Edited".into(),
    });
    assert!(app.tick_until(|_| saved.lock().expect("capture").is_some()));
    let req = saved.lock().expect("capture").take().expect("request");
    let Some(enums::InputReplyTo::Message(header)) = req.reply_to else {
        panic!("missing external reply")
    };
    assert!(
        matches!(header.reply_to_peer_id, Some(enums::InputPeer::Chat(peer)) if peer.chat_id == 11)
    );
    assert_eq!((header.reply_to_msg_id, header.top_msg_id), (93, Some(42)));
    assert_eq!(header.quote_text.as_deref(), Some("A🌙"));
    assert_eq!(header.quote_offset, Some(7));
    assert!(
        matches!(header.quote_entities.as_deref(), Some([enums::MessageEntity::Bold(span)]) if span.offset == 0 && span.length == 3)
    );
}

type SavedRequest = std::sync::Arc<std::sync::Mutex<Option<messages::SaveDraft>>>;

fn capture_drafts() -> (SignedIn, SavedRequest) {
    use std::sync::{Arc, Mutex};
    let saved = Arc::new(Mutex::new(None));
    let captured = Arc::clone(&saved);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            return Reply::Result(unarchived_forum());
        }
        if let Ok(req) = messages::SaveDraft::from_bytes(query) {
            *captured.lock().expect("capture") = Some(req);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == CHAT)));
    (app, saved)
}

#[test]
fn editing_a_synced_topic_draft_preserves_parent_excerpt_and_utf16_formatting() {
    let (mut app, saved) = capture_drafts();
    deliver_draft(&mut app, quoted_update(5, Some(42)));
    assert!(saved.lock().expect("capture").is_none());
    app.client.dispatch(ClientCommand::SaveTopicDraft {
        chat: CHAT,
        topic_id: 42,
        text: "Edited".into(),
    });
    assert!(app.tick_until(|_| saved.lock().expect("capture").is_some()));
    let req = saved.lock().expect("capture").take().expect("request");
    let Some(enums::InputReplyTo::Message(reply)) = req.reply_to else {
        panic!("missing reply")
    };
    assert_eq!((reply.reply_to_msg_id, reply.top_msg_id), (93, Some(42)));
    assert_eq!(reply.quote_text.as_deref(), Some("A🌙"));
    assert_eq!(reply.quote_offset, Some(7));
    assert!(
        matches!(reply.quote_entities.as_deref(), Some([enums::MessageEntity::Bold(span)]) if span.offset == 0 && span.length == 3)
    );
}

#[test]
fn dialog_replies_respect_server_order_and_never_retarget_an_external_quote() {
    let mut app = open_with_draft(None, Some(quoted_update(6, None).draft));
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    let reply = app
        .client
        .snapshot_ref()
        .active_draft_reply
        .as_ref()
        .expect("seeded reply");
    assert_eq!(reply.message_id, 93);
    assert_eq!(reply.quote.as_ref().expect("excerpt").offset(), 7);

    deliver_draft(&mut app, incoming(7, Some("A draft"), None));
    deliver_draft(&mut app, quoted_update(6, None));
    assert!(app.client.snapshot_ref().active_draft_reply.is_none());
    deliver_draft(&mut app, quoted_update(8, None));
    assert!(app.client.snapshot_ref().active_draft_reply.is_some());
    deliver_draft(&mut app, external_update(9, None));
    let selection = app
        .client
        .snapshot_ref()
        .active_draft_external
        .as_ref()
        .expect("external draft");
    assert_eq!(
        (selection.source, selection.message_id),
        (ChatId::Group(11), 93)
    );
    assert_eq!(selection.excerpt.text(), "A🌙");
    assert!(app.client.snapshot_ref().active_draft_reply.is_none());
    assert_eq!(draft(&app), Some("A draft"));
}

#[test]
fn selecting_then_cancelling_a_quote_syncs_the_header_without_retyping() {
    use crangram_client::{AttachmentReply, MessageQuote, client::DraftTarget};

    let (mut app, saved) = capture_drafts();
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    deliver_draft(&mut app, incoming(1, Some("Keep me"), None));
    let target = DraftTarget {
        chat: CHAT,
        topic_id: None,
    };
    let excerpt = AttachmentReply {
        message_id: 93,
        quote: MessageQuote::selected("🌙 blue", &[], "🌙 ".len(), "🌙 blue".len()),
    };
    for reply in [Some(excerpt), None] {
        app.client.dispatch(ClientCommand::SetDraftReply {
            target,
            reply: reply.clone(),
        });
        assert!(app.tick_until(|_| saved.lock().expect("capture").is_some()));
        let req = saved.lock().expect("capture").take().expect("request");
        assert_eq!(req.message, "Keep me");
        assert_eq!(app.client.snapshot_ref().active_draft_reply, reply);
        match req.reply_to {
            Some(enums::InputReplyTo::Message(header)) if reply.is_some() => {
                assert_eq!((header.reply_to_msg_id, header.top_msg_id), (93, None));
                assert_eq!(header.quote_text.as_deref(), Some("blue"));
                assert_eq!(header.quote_offset, Some(3));
            }
            None if reply.is_none() => {}
            _ => panic!("wrong reply header"),
        }
    }
}

#[test]
fn a_restarted_client_restores_only_a_matching_cloud_reply() {
    for text in ["A draft", "An independent edit"] {
        let mut app = open_with_draft(None, Some(quoted_update(6, None).draft));
        storage::save_drafts(&[(CHAT.stable_key(), text.to_owned())].into_iter().collect())
            .expect("local draft");
        app.client = crangram_client::TelegramClient::new();
        assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == CHAT)));
        app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
        app.client.tick();
        assert_eq!(draft(&app), Some(text));
        assert_eq!(
            app.client.snapshot_ref().active_draft_reply.is_some(),
            text == "A draft"
        );
    }
}

#[test]
fn a_restart_preserves_the_last_acknowledgement_during_a_conflicting_edit() {
    for accepted in [false, true] {
        let mut app = open(Some(accepted));
        app.client.dispatch(ClientCommand::SaveDraft {
            chat: CHAT,
            text: "local edit".into(),
        });
        app.client.tick();
        assert_eq!(draft(&app), Some("local edit"));
        app.client = crangram_client::TelegramClient::new();
        assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
        deliver_draft(&mut app, incoming(6, Some("newer"), None));
        assert_eq!(
            draft(&app),
            Some(if accepted { "newer" } else { "local edit" }),
            "local save accepted: {accepted}"
        );
    }
}

#[test]
fn an_unconfirmed_clear_survives_restart_and_a_stale_dialog_page() {
    let mut app = open_with_draft(Some(false), Some(incoming(1, Some("older"), None).draft));
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    assert_eq!(draft(&app), Some("older"));
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: String::new(),
    });
    app.client.tick();
    assert_eq!(draft(&app), None);
    app.client = crangram_client::TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    assert_eq!(
        draft(&app),
        None,
        "old dialog page restored a cleared draft"
    );
}

#[test]
fn a_topic_clear_survives_a_restart_without_erasing_the_general_draft() {
    use super::forum::{page, topic};
    let general = crangram_client::TopicHistory::GENERAL;
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            return Reply::Result(unarchived_forum());
        }
        if calls::<messages::GetForumTopics>(query) {
            let mut stale = topic(42, "Projects", 90, 0);
            if let enums::ForumTopic::ForumTopic(body) = &mut stale {
                body.draft = Some(incoming(1, Some("stale"), Some(42)).draft);
            }
            return Reply::Result(
                page(2, vec![topic(general, "General", 70, 0), stale]).to_bytes(),
            );
        }
        if calls::<messages::SaveDraft>(query) {
            return Reply::Result(false.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(app.tick_until(|c| c.snapshot_ref().forum_topics.len() == 2));
    assert_eq!(topic_text(&app, 42), Some("stale"));
    for (topic_id, text) in [(general, "private edit"), (42, "")] {
        app.client.dispatch(ClientCommand::SaveTopicDraft {
            chat: CHAT,
            topic_id,
            text: text.into(),
        });
        app.client.tick();
    }
    app.client = crangram_client::TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert!(app.tick_until(|c| c.snapshot_ref().forum_topics.len() == 2));
    assert_eq!(topic_text(&app, general), Some("private edit"));
    assert_eq!(topic_text(&app, 42), None);
    deliver_draft(&mut app, incoming(2, Some("delayed"), Some(42)));
    assert_eq!(topic_text(&app, 42), None);
    deliver_draft(&mut app, incoming(3, None, Some(42)));
    deliver_draft(&mut app, incoming(4, Some("new"), Some(42)));
    assert_eq!(topic_text(&app, 42), Some("new"));
    assert_eq!(topic_text(&app, general), Some("private edit"));
}

fn topic_text(app: &SignedIn, topic: i32) -> Option<&str> {
    app.client
        .snapshot_ref()
        .forum_topics
        .iter()
        .find(|t| t.id == topic)
        .expect("topic")
        .draft
        .as_deref()
}

#[test]
fn restarting_keeps_the_last_server_date_even_when_a_dialog_has_no_draft() {
    let mut app = open(None);
    deliver_draft(&mut app, incoming(5, Some("first"), None));
    app.client = crangram_client::TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    deliver_draft(&mut app, incoming(4, Some("older"), None));
    assert_eq!(draft(&app), Some("first"));
    deliver_draft(&mut app, incoming(6, Some("newer"), None));
    assert_eq!(draft(&app), Some("newer"));
}

#[test]
fn an_offline_preview_edit_retains_the_cloud_text_when_the_list_is_empty_after_restart() {
    use crangram_client::{DraftPreviewPreference, client::DraftTarget};
    let mut first_page = true;
    let url = "https://example.org/guide";
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut page = forum_dialogs();
            if let enums::Dialog::Dialog(d) = &mut page.dialogs[0] {
                d.folder_id = None;
                if std::mem::take(&mut first_page) {
                    d.draft = Some(incoming(4, Some(url), None).draft);
                }
            }
            return Reply::Result(page.to_bytes());
        }
        if calls::<messages::SaveDraft>(query) {
            return Reply::Result(false.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    assert_eq!(draft(&app), Some(url));
    let target = DraftTarget {
        chat: CHAT,
        topic_id: None,
    };
    app.client
        .dispatch(ClientCommand::SetDraftPreviewPreference {
            target,
            preference: DraftPreviewPreference::Disabled,
        });
    app.client.tick();
    app.client = crangram_client::TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == CHAT)));
    assert_eq!(draft(&app), Some(url));
    assert_eq!(
        app.client.draft_preview_preference(target),
        DraftPreviewPreference::Disabled
    );
}

fn after_restart(page: types::UpdateDraftMessage, local_edit: bool) -> SignedIn {
    use super::forum::{page as topics, topic};
    let topic_id = page.top_msg_id;
    let mut first = true;
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let mut data = forum_dialogs();
            if let enums::Dialog::Dialog(dialog) = &mut data.dialogs[0] {
                dialog.folder_id = None;
                if !std::mem::take(&mut first) && topic_id.is_none() {
                    dialog.draft = Some(page.draft.clone());
                }
            }
            return Reply::Result(data.to_bytes());
        }
        if calls::<messages::GetForumTopics>(query) {
            let mut row = topic(42, "Projects", 90, 0);
            if let enums::ForumTopic::ForumTopic(body) = &mut row
                && topic_id == Some(42)
            {
                body.draft = Some(page.draft.clone());
            }
            return Reply::Result(topics(1, vec![row]).to_bytes());
        }
        if calls::<messages::SaveDraft>(query) {
            assert!(local_edit, "applying the server page echoed an edit");
            return Reply::Result(false.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == CHAT)));
    deliver_draft(&mut app, incoming(5, Some("Last update"), topic_id));
    if local_edit {
        let target = crangram_client::client::DraftTarget {
            chat: CHAT,
            topic_id,
        };
        app.client.dispatch(target.command("Unsent".into()));
        app.client.tick();
    }
    app.client = crangram_client::TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    app
}

#[test]
fn a_remote_spoiler_inside_a_formatted_link_survives_draft_review_and_restart() {
    use crangram_client::{client::DraftChoice, parse_markdown, rich_text::draft_preview};
    for topic_id in [None, Some(42)] {
        let mut page = quoted_update(6, topic_id);
        let enums::DraftMessage::DraftMessage(body) = &mut page.draft else {
            panic!("draft")
        };
        body.message = "📄 Plan 予定".into();
        body.entities = Some(vec![
            enums::MessageEntity::Bold(types::MessageEntityBold {
                offset: 3,
                length: 7,
            }),
            enums::MessageEntity::TextUrl(types::MessageEntityTextUrl {
                offset: 3,
                length: 7,
                url: "https://example.org/plan".into(),
            }),
            enums::MessageEntity::Spoiler(types::MessageEntitySpoiler {
                offset: 8,
                length: 2,
            }),
        ]);
        let mut app = after_restart(page, true);
        if topic_id.is_some() {
            app.client.dispatch(ClientCommand::SelectForumTopic {
                chat: CHAT,
                topic_id,
            });
            app.client.tick();
        }
        let remote = app.client.draft_conflict().expect("offline conflict");
        assert_eq!(draft_preview(&remote.text), "📄 Plan ••");
        assert!(remote.reply.is_some());
        let parsed = parse_markdown(&remote.text);
        assert_eq!(parsed.text, "📄 Plan 予定");
        let entities = crangram_client::encode_entities(&parsed.text, &parsed.entities);
        assert_eq!(entities.len(), 3);
        assert!(entities.iter().any(
            |e| matches!(e, enums::MessageEntity::Spoiler(s) if s.offset == 8 && s.length == 2)
        ));
        app.client.dispatch(ClientCommand::ResolveDraft {
            draft: remote.clone(),
            current: "Unsent".into(),
            choice: DraftChoice::Telegram,
        });
        assert!(app.client.draft_conflict().is_none());
        reopen_chat(&mut app);
        let saved = match topic_id {
            Some(topic) => topic_text(&app, topic),
            None => draft(&app),
        };
        assert_eq!(saved, Some(remote.text.as_str()));
    }
}

#[test]
fn a_newer_dialog_page_restores_the_new_quoted_reply_without_a_live_update() {
    let mut update = quoted_update(6, None);
    let enums::DraftMessage::DraftMessage(body) = &mut update.draft else {
        panic!("draft")
    };
    body.message = "Read https://example.org/guide".into();
    body.invert_media = true;
    let mut app = after_restart(update, false);
    assert_eq!(draft(&app), Some("Read https://example.org/guide"));
    let snap = app.client.snapshot_ref();
    assert_eq!(
        snap.active_draft_preview,
        crangram_client::DraftPreviewPreference::MediaAbove
    );
    let reply = snap.active_draft_reply.as_ref().expect("reply");
    assert_eq!(reply.message_id, 93);
    assert_eq!(reply.quote.as_ref().expect("quote").offset(), 7);
    deliver_draft(&mut app, incoming(5, Some("late live edit"), None));
    assert_eq!(draft(&app), Some("Read https://example.org/guide"));
}

#[test]
fn a_newer_page_can_clear_a_confirmed_draft_but_never_an_offline_edit() {
    for local in [true, false] {
        for topic in [None, Some(42)] {
            let app = after_restart(incoming(6, None, topic), local);
            assert_eq!(
                topic.map_or_else(|| draft(&app), |id| topic_text(&app, id)),
                local.then_some("Unsent")
            );
        }
    }
}

#[test]
fn topic_pages_replace_only_older_confirmed_drafts_after_restart() {
    for (date, local, expected) in [
        (4, false, "Last update"),
        (5, false, "Last update"),
        (6, true, "Unsent"),
        (6, false, "A draft"),
    ] {
        let app = after_restart(quoted_update(date, Some(42)), local);
        assert_eq!(
            topic_text(&app, 42),
            Some(expected),
            "date {date}, local {local}"
        );
        assert_eq!(draft(&app), None);
        assert_eq!(
            storage::load_topic_drafts().expect("storage")[&(CHAT.stable_key(), 42)],
            expected
        );
    }
}

fn reopen_chat(app: &mut SignedIn) {
    app.client = crangram_client::TelegramClient::new();
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|row| row.id == CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
}

#[test]
fn a_rejected_edit_restores_the_local_quote_and_its_utf16_range_after_restart() {
    use crangram_client::{AttachmentReply, MessageQuote, client::DraftTarget};
    let mut app = open_with_draft(Some(false), Some(incoming(1, Some("Keep me"), None).draft));
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.tick();
    let target = DraftTarget {
        chat: CHAT,
        topic_id: None,
    };
    let local = AttachmentReply {
        message_id: 93,
        quote: MessageQuote::selected("🌙 blue", &[], "🌙 ".len(), "🌙 blue".len()),
    };
    app.client.dispatch(ClientCommand::SetDraftReply {
        target,
        reply: Some(local.clone()),
    });
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().active_draft_reply.as_ref(),
        Some(&local)
    );
    reopen_chat(&mut app);
    assert_eq!(draft(&app), Some("Keep me"));
    assert_eq!(
        app.client.snapshot_ref().active_draft_reply.as_ref(),
        Some(&local)
    );
    app.client.dispatch(ClientCommand::SetDraftReply {
        target,
        reply: None,
    });
    app.client.tick();
    reopen_chat(&mut app);
    assert_eq!(draft(&app), Some("Keep me"));
    assert!(app.client.snapshot_ref().active_draft_reply.is_none());
}

#[test]
fn a_topic_quote_keeps_its_formatting_when_reopened_before_the_history() {
    let (mut app, saved) = capture_drafts();
    deliver_draft(&mut app, quoted_update(5, Some(42)));
    reopen_chat(&mut app);
    assert!(app.client.snapshot_ref().active_draft_reply.is_none());
    app.client.dispatch(ClientCommand::SaveTopicDraft {
        chat: CHAT,
        topic_id: 42,
        text: "Reopened".into(),
    });
    assert!(app.tick_until(|_| saved.lock().expect("capture").is_some()));
    let req = saved.lock().expect("capture").take().expect("request");
    let Some(enums::InputReplyTo::Message(header)) = req.reply_to else {
        panic!("no reply")
    };
    assert_eq!((header.reply_to_msg_id, header.top_msg_id), (93, Some(42)));
    assert_eq!(header.quote_text.as_deref(), Some("A🌙"));
    assert_eq!(header.quote_offset, Some(7));
    assert!(
        matches!(header.quote_entities.as_deref(), Some([enums::MessageEntity::Bold(span)]) if span.offset == 0 && span.length == 3)
    );
}

#[test]
fn deleting_the_quoted_message_forgets_only_its_reply_even_without_loaded_history() {
    let mut app = open(None);
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    deliver_draft(&mut app, quoted_update(5, None));
    for channel_id in [FORUM + 1, FORUM] {
        app.deliver(
            types::UpdateShort {
                update: enums::Update::DeleteChannelMessages(Box::new(
                    types::UpdateDeleteChannelMessages {
                        channel_id,
                        messages: vec![93],
                        pts: 6,
                        pts_count: 1,
                    },
                )),
                date: 7,
            }
            .to_bytes(),
        );
        assert_eq!(
            app.client.snapshot_ref().active_draft_reply.is_some(),
            channel_id != FORUM
        );
        assert_eq!(draft(&app), Some("A draft"));
    }
    reopen_chat(&mut app);
    assert!(app.client.snapshot_ref().active_draft_reply.is_none());
    assert_eq!(draft(&app), Some("A draft"));
}

#[test]
fn deleting_the_same_id_in_the_destination_preserves_an_external_quote() {
    let mut app = open(None);
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    let mut update = quoted_update(5, None);
    let enums::DraftMessage::DraftMessage(body) = &mut update.draft else {
        panic!("draft")
    };
    let Some(enums::InputReplyTo::Message(header)) = &mut body.reply_to else {
        panic!("reply")
    };
    header.reply_to_peer_id = Some(enums::InputPeer::Channel(types::InputPeerChannel {
        channel_id: FORUM + 1,
        access_hash: 1,
    }));
    deliver_draft(&mut app, update);
    for channel_id in [FORUM, FORUM + 1] {
        app.deliver(
            types::UpdateShort {
                update: enums::Update::DeleteChannelMessages(Box::new(
                    types::UpdateDeleteChannelMessages {
                        channel_id,
                        messages: vec![93],
                        pts: 6,
                        pts_count: 1,
                    },
                )),
                date: 7,
            }
            .to_bytes(),
        );
        assert_eq!(
            app.client.snapshot_ref().active_draft_external.is_some(),
            channel_id == FORUM
        );
        assert_eq!(draft(&app), Some("A draft"));
    }
    reopen_chat(&mut app);
    assert!(app.client.snapshot_ref().active_draft_external.is_none());
    assert_eq!(draft(&app), Some("A draft"));
}

#[test]
fn enabling_protection_removes_the_saved_excerpt_without_erasing_the_unsent_answer() {
    let mut app = open(None);
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    deliver_draft(&mut app, quoted_update(5, None));
    assert!(app.client.snapshot_ref().active_draft_reply.is_some());
    let mut chats = forum_dialogs().chats;
    let enums::Chat::Channel(channel) = &mut chats[0] else {
        panic!("forum")
    };
    channel.noforwards = true;
    app.deliver(
        types::Updates {
            updates: vec![],
            users: vec![],
            chats,
            date: 7,
            seq: 0,
        }
        .to_bytes(),
    );
    assert!(app.client.snapshot_ref().active_draft_reply.is_none());
    reopen_chat(&mut app);
    assert!(app.client.snapshot_ref().active_draft_reply.is_none());
    assert_eq!(draft(&app), Some("A draft"));
}
