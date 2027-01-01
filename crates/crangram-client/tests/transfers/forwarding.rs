//! Exercises multi-destination forwarding, optional comments, author/caption toggles,
//! album grouping preservation, and partial failure reporting through `FakeDc`.

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand, ForwardBatch, ForwardOptions};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn};

const DEST_A: ChatId = ChatId::User(88);
const DEST_B: ChatId = ChatId::User(89);

fn user(id: i64, first_name: &str) -> enums::User {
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
        access_hash: Some(id * 17),
        first_name: Some(first_name.to_owned()),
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

fn dialog_for(user_id: i64, top_message: i32) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer: enums::Peer::User(types::PeerUser { user_id }),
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
        folder_id: Some(0),
        ttl_period: None,
    }))
}

fn make_message(
    id: i32,
    text: &str,
    grouped_id: Option<i64>,
    media: Option<enums::MessageMedia>,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: false,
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
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: 77 })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_000 + id,
        message: text.to_owned(),
        media,
        reply_markup: None,
        entities: None,
        views: None,
        forwards: None,
        replies: None,
        edit_date: None,
        post_author: None,
        grouped_id,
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
        guestchat_via_from: None,
        rich_message: None,
    }))
}

fn photo_media(photo_id: i64) -> enums::MessageMedia {
    enums::MessageMedia::Photo(types::MessageMediaPhoto {
        spoiler: false,
        live_photo: false,
        photo: Some(enums::Photo::Photo(Box::new(types::Photo {
            has_stickers: false,
            id: photo_id,
            access_hash: photo_id * 3,
            file_reference: vec![1, 2, 3],
            date: 1_700_000_000,
            sizes: vec![enums::PhotoSize::PhotoSize(Box::new(types::PhotoSize {
                r#type: "m".to_owned(),
                w: 320,
                h: 240,
                size: 1024,
            }))],
            video_sizes: None,
            dc_id: 2,
        }))),
        video: None,
        ttl_seconds: None,
    })
}

fn poll_media(poll_id: i64) -> enums::MessageMedia {
    enums::MessageMedia::Poll(Box::new(types::MessageMediaPoll {
        poll: types::Poll {
            id: poll_id,
            closed: false,
            public_voters: false,
            multiple_choice: false,
            quiz: false,
            open_answers: false,
            revoting_disabled: false,
            shuffle_answers: false,
            hide_results_until_close: false,
            creator: false,
            subscribers_only: false,
            question: types::TextWithEntities {
                text: "Vote?".to_owned(),
                entities: Vec::new(),
            },
            answers: vec![enums::PollAnswer::PollAnswer(Box::new(types::PollAnswer {
                text: types::TextWithEntities {
                    text: "Yes".to_owned(),
                    entities: Vec::new(),
                },
                option: b"0".to_vec(),
                media: None,
                added_by: None,
                date: None,
            }))],
            close_period: None,
            close_date: None,
            countries_iso2: None,
            hash: 0,
        },
        results: Box::new(types::PollResults {
            min: false,
            has_unread_votes: false,
            can_view_stats: false,
            results: None,
            total_voters: Some(0),
            recent_voters: None,
            solution: None,
            solution_entities: None,
            solution_media: None,
        }),
        attached_media: None,
    }))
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

pub(super) fn dialogs_reply() -> Vec<u8> {
    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
        dialogs: vec![dialog_for(77, 21), dialog_for(88, 1), dialog_for(89, 1)],
        messages: vec![
            make_message(21, "Latest", None, None),
            make_message(1, "Hi", None, None),
        ],
        topics: None,
        chats: Vec::new(),
        users: vec![
            user(5, "Me"),
            user(77, "Source"),
            user(88, "Alice"),
            user(89, "Bob"),
        ],
    }))
    .to_bytes()
}

fn history_reply() -> Vec<u8> {
    enums::messages::Messages::Messages(Box::new(types::messages::Messages {
        messages: vec![
            make_message(10, "Sunset", Some(999), Some(photo_media(1))),
            make_message(11, "", Some(999), Some(photo_media(2))),
            make_message(12, "", Some(999), Some(photo_media(3))),
            make_message(20, "", None, Some(poll_media(777))),
            make_message(21, "Plain text", None, None),
        ],
        topics: Vec::new(),
        chats: Vec::new(),
        users: vec![user(5, "Me"), user(77, "Source")],
    }))
    .to_bytes()
}

fn input_peer_user_id(peer: &enums::InputPeer) -> Option<i64> {
    match peer {
        enums::InputPeer::User(u) => Some(u.user_id),
        _ => None,
    }
}

#[test]
fn multi_destination_forward_sends_comment_options_and_preserves_albums() {
    let comments = Arc::new(Mutex::new(Vec::<(Option<i64>, String, usize)>::new()));
    let comments_dc = Arc::clone(&comments);
    let forwards = Arc::new(Mutex::new(Vec::<(Option<i64>, Vec<i32>, bool, bool)>::new()));
    let forwards_dc = Arc::clone(&forwards);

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
            return Reply::Result(dialogs_reply());
        }
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(history_reply());
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(body) {
            comments_dc.lock().expect("lock").push((
                input_peer_user_id(&req.peer),
                req.message,
                req.entities.as_ref().map_or(0, Vec::len),
            ));
            return Reply::Result(empty_updates());
        }
        if let Ok(req) = functions::messages::ForwardMessages::from_bytes(body) {
            forwards_dc.lock().expect("lock").push((
                input_peer_user_id(&req.to_peer),
                req.id,
                req.drop_author,
                req.drop_media_captions,
            ));
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        let snap = c.snapshot();
        snap.dialogs.len() >= 3 && snap.active_messages.len() >= 5
    }));

    // Select only message 10 from the 3-photo album; pass duplicate + secret chat destinations;
    // request drop_media_captions without drop_author to verify normalization.
    app.client
        .dispatch(ClientCommand::ForwardBatch(ForwardBatch {
            source: CHAT,
            message_ids: vec![10],
            destinations: vec![DEST_A, ChatId::Secret(4), DEST_B, DEST_A],
            comment: "**Check** these photos".into(),
            options: ForwardOptions {
                drop_author: false,
                drop_media_captions: true,
                preserve_albums: true,
            },
        }));

    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b == "Forwarded 3 messages to 2 chats")
    }));

    let sent_comments = comments.lock().expect("lock");
    assert_eq!(sent_comments.len(), 2);
    assert_eq!(sent_comments[0], (Some(88), "Check these photos".into(), 1));
    assert_eq!(sent_comments[1], (Some(89), "Check these photos".into(), 1));

    let sent_forwards = forwards.lock().expect("lock");
    assert_eq!(sent_forwards.len(), 2);
    assert_eq!(sent_forwards[0], (Some(88), vec![10, 11, 12], true, true));
    assert_eq!(sent_forwards[1], (Some(89), vec![10, 11, 12], true, true));
}

#[test]
fn forward_respects_author_caption_permissions_and_partial_failure_summary() {
    let forwards = Arc::new(Mutex::new(Vec::<(Option<i64>, Vec<i32>, bool, bool)>::new()));
    let forwards_dc = Arc::clone(&forwards);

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
            return Reply::Result(dialogs_reply());
        }
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(history_reply());
        }
        if let Ok(req) = functions::messages::ForwardMessages::from_bytes(body) {
            let target = input_peer_user_id(&req.to_peer);
            forwards_dc.lock().expect("lock").push((
                target,
                req.id,
                req.drop_author,
                req.drop_media_captions,
            ));
            if target == Some(89) {
                return Reply::Error(403, "CHAT_WRITE_FORBIDDEN".to_owned());
            }
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        let snap = c.snapshot();
        snap.dialogs.len() >= 3 && snap.active_messages.len() >= 5
    }));

    // Poll forward strips disallowed drop_author / drop_media_captions flags.
    app.client
        .dispatch(ClientCommand::ForwardBatch(ForwardBatch {
            source: CHAT,
            message_ids: vec![20],
            destinations: vec![DEST_A],
            comment: String::new(),
            options: ForwardOptions {
                drop_author: true,
                drop_media_captions: true,
                preserve_albums: true,
            },
        }));
    assert!(app.tick_until(|c| c.snapshot().status_banner.as_deref() == Some("Message forwarded")));

    // Plain text forward allows drop_author, strips drop_media_captions, and summarizes partial failure.
    app.client.dispatch(ClientCommand::DismissBanner);
    app.client.tick();
    app.client
        .dispatch(ClientCommand::ForwardBatch(ForwardBatch {
            source: CHAT,
            message_ids: vec![21],
            destinations: vec![DEST_A, DEST_B],
            comment: String::new(),
            options: ForwardOptions {
                drop_author: true,
                drop_media_captions: true,
                preserve_albums: true,
            },
        }));
    assert!(app.tick_until(|c| {
        c.snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b == "Forwarded to 1 of 2 chats (1 failed)")
    }));

    let sent = forwards.lock().expect("lock");
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], (Some(88), vec![20], false, false));
    assert_eq!(sent[1], (Some(88), vec![21], true, false));
    assert_eq!(sent[2], (Some(89), vec![21], true, false));
}

mod recovery;

fn selected_passage() -> crangram_client::SelectedQuote {
    let rich = crangram_client::parse_markdown("🦀 цитата **цитата**");
    let excerpt = crangram_client::MessageQuote::selected(
        &rich.text,
        &rich.entities,
        "🦀 цитата ".len(),
        rich.text.len(),
    )
    .expect("second occurrence");
    crangram_client::SelectedQuote {
        source: CHAT,
        message_id: 42,
        excerpt,
    }
}

fn quoted_message() -> enums::Message {
    let mut original = make_message(42, "🦀 цитата цитата", None, None);
    if let enums::Message::Message(row) = &mut original {
        row.entities = Some(vec![enums::MessageEntity::Bold(types::MessageEntityBold {
            offset: 10,
            length: 6,
        })]);
    }
    original
}

fn quote_client(sent: Arc<Mutex<Vec<functions::messages::SendMessage>>>) -> SignedIn {
    quoted_history(move |req| {
        sent.lock().expect("send log").push(req);
        Reply::Result(empty_updates())
    })
}

fn quoted_history(
    mut send: impl FnMut(functions::messages::SendMessage) -> Reply + Send + 'static,
) -> SignedIn {
    quote_server(move |body| {
        if let Ok(req) = functions::messages::SendMessage::from_bytes(body) {
            return send(req);
        }
        Reply::Silence
    })
}

fn quote_server(mut respond: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(body)
            && req.folder_id != Some(1)
        {
            return Reply::Result(dialogs_reply());
        }
        if let Ok(req) = functions::messages::GetMessages::from_bytes(body)
            && matches!(req.id.as_slice(), [enums::InputMessage::Id(id)] if id.id == 42)
        {
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![quoted_message()],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::GetHistory::from_bytes(body)
            && input_peer_user_id(&req.peer) == Some(77)
        {
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![quoted_message()],
                    topics: Vec::new(),
                    chats: Vec::new(),
                    users: vec![user(77, "Source")],
                }
                .to_bytes(),
            );
        }
        assert!(functions::messages::ForwardMessages::from_bytes(body).is_err());
        respond(body)
    });
    assert!(app.tick_until(|client| {
        let snapshot = client.snapshot_ref();
        snapshot.dialogs.len() >= 3 && snapshot.active_messages.iter().any(|m| m.id == 42)
    }));
    app
}

fn cross_chat_reply(destination: ChatId) -> ClientCommand {
    ClientCommand::ReplyInChat {
        selection: selected_passage(),
        destination,
        response: crangram_client::parse_markdown("**Answer**"),
    }
}

fn restore_external_quote(app: &mut SignedIn) -> crangram_client::client::DraftTarget {
    let target = crangram_client::client::DraftTarget {
        chat: DEST_A,
        topic_id: None,
    };
    let mut update = super::drafts::quoted_update(5, None);
    update.peer = enums::Peer::User(types::PeerUser { user_id: 88 });
    let enums::DraftMessage::DraftMessage(body) = &mut update.draft else {
        panic!("draft")
    };
    let Some(enums::InputReplyTo::Message(header)) = &mut body.reply_to else {
        panic!("reply")
    };
    header.reply_to_peer_id = Some(enums::InputPeer::User(types::InputPeerUser {
        user_id: 77,
        access_hash: 1,
    }));
    header.reply_to_msg_id = 42;
    header.quote_text = Some("цитата".into());
    header.quote_offset = Some(10);
    header.quote_entities = Some(vec![enums::MessageEntity::Bold(types::MessageEntityBold {
        offset: 0,
        length: 6,
    })]);
    app.client.dispatch(ClientCommand::OpenChat(Some(DEST_A)));
    super::drafts::deliver_draft(app, update);
    assert_eq!(
        app.client.snapshot_ref().active_draft_external,
        Some(selected_passage())
    );
    target
}

#[test]
fn sending_a_restored_external_quote_verifies_the_selection_and_consumes_only_its_draft() {
    use crangram_client::{SendDeliveryMode, client::DispatchFeedback};
    let sent = Arc::new(Mutex::new(Vec::new()));
    let mut app = quote_client(Arc::clone(&sent));
    app.client.dispatch(ClientCommand::SaveDraft {
        chat: CHAT,
        text: "Source edit".into(),
    });
    let target = restore_external_quote(&mut app);
    let submit = |selection| ClientCommand::SendDraftQuote {
        target,
        selection,
        response: crangram_client::parse_markdown("**Answer**"),
        preview: crangram_client::LinkPreview::Hidden,
        delivery_mode: SendDeliveryMode::Normal,
    };
    let mut stale = selected_passage();
    stale.message_id += 1;
    assert_eq!(
        app.client.dispatch_with_feedback(submit(stale)),
        DispatchFeedback::KeepDraft
    );
    assert_eq!(
        app.client
            .dispatch_with_feedback(submit(selected_passage())),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|_| !sent.lock().expect("sends").is_empty()));
    let requests = sent.lock().expect("sends");
    let [request] = requests.as_slice() else {
        panic!("one send")
    };
    assert!(request.clear_draft);
    assert_eq!(input_peer_user_id(&request.peer), Some(88));
    assert_eq!(request.message, "Answer");
    let Some(enums::InputReplyTo::Message(header)) = &request.reply_to else {
        panic!("missing source")
    };
    assert_eq!(
        header
            .reply_to_peer_id
            .as_ref()
            .and_then(input_peer_user_id),
        Some(77)
    );
    assert_eq!(
        (header.reply_to_msg_id, header.quote_offset),
        (42, Some(10))
    );
    assert_eq!(header.quote_text.as_deref(), Some("цитата"));
    assert!(
        matches!(header.quote_entities.as_deref(), Some([enums::MessageEntity::Bold(span)]) if span.offset == 0 && span.length == 6)
    );
    let snap = app.client.snapshot_ref();
    assert!(snap.active_draft_external.is_none());
    for (chat, text) in [(CHAT, Some("Source edit")), (DEST_A, None)] {
        assert_eq!(
            snap.dialogs
                .iter()
                .find(|d| d.id == chat)
                .expect("dialog")
                .draft
                .as_deref(),
            text
        );
    }
}

#[test]
fn opening_a_restored_external_quote_visits_the_original_and_preserves_the_answer() {
    let mut app = quote_client(Arc::new(Mutex::new(Vec::new())));
    let target = restore_external_quote(&mut app);
    app.client.dispatch(ClientCommand::OpenDraftQuote {
        target,
        selection: selected_passage(),
    });
    app.client.tick();
    let snapshot = app.client.snapshot_ref();
    assert_eq!(snapshot.active_chat, Some(CHAT));
    assert!(snapshot.active_messages.iter().any(|m| m.id == 42));
    assert_eq!(
        snapshot
            .dialogs
            .iter()
            .find(|d| d.id == DEST_A)
            .expect("dialog")
            .draft
            .as_deref(),
        Some("A draft")
    );
}

#[test]
fn external_reply_preserves_the_source_and_both_drafts() {
    use crangram_client::client::DispatchFeedback;

    let sent = Arc::new(Mutex::new(Vec::new()));
    let mut app = quote_client(Arc::clone(&sent));
    for (chat, draft) in [(CHAT, "Source draft"), (DEST_A, "Destination draft")] {
        app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
        app.client.dispatch(ClientCommand::SaveDraft {
            chat,
            text: draft.into(),
        });
    }
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    assert_eq!(
        app.client.dispatch_with_feedback(cross_chat_reply(DEST_A)),
        DispatchFeedback::Handled
    );
    assert!(app.tick_until(|_| !sent.lock().expect("log").is_empty()));
    let requests = sent.lock().expect("log");
    let [request] = requests.as_slice() else {
        panic!("expected one reply")
    };
    assert_eq!(input_peer_user_id(&request.peer), Some(88));
    assert!(!request.clear_draft);
    assert_eq!(request.message, "Answer");
    assert!(matches!(
        request.entities.as_deref(),
        Some([enums::MessageEntity::Bold(_)])
    ));
    let Some(enums::InputReplyTo::Message(header)) = &request.reply_to else {
        panic!("missing source")
    };
    assert_eq!(
        header
            .reply_to_peer_id
            .as_ref()
            .and_then(input_peer_user_id),
        Some(77)
    );
    assert_eq!(header.reply_to_msg_id, 42);
    assert_eq!(header.top_msg_id, None);
    assert_eq!(header.quote_text.as_deref(), Some("цитата"));
    assert_eq!(header.quote_offset, Some(10));
    assert!(
        matches!(header.quote_entities.as_deref(), Some([enums::MessageEntity::Bold(span)]) if span.offset == 0 && span.length == 6)
    );
    let local_id = request.random_id;
    drop(requests);
    let snap = app.client.snapshot_ref();
    assert!(snap.active_messages.iter().all(|m| m.id != local_id));
    for (chat, draft) in [(CHAT, "Source draft"), (DEST_A, "Destination draft")] {
        let dialog = snap.dialogs.iter().find(|d| d.id == chat).expect("dialog");
        assert_eq!(dialog.draft.as_deref(), Some(draft));
    }
    app.client.dispatch(ClientCommand::OpenChat(Some(DEST_A)));
    app.client.tick();
    let row = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.id == local_id)
        .expect("optimistic reply");
    assert_eq!(row.reply_to_id, None);
    let preview = row.reply_preview.as_ref().expect("reply");
    assert_eq!(&*preview.text, "цитата");
    let source = preview.source.as_ref().expect("attribution");
    assert_eq!(source.chat, CHAT);
    assert_eq!(source.message_id, Some(42));
    assert_eq!(source.author, "Source");
}

#[test]
fn external_reply_rechecks_text_entities_protection_and_removal_before_sending() {
    use crangram_client::client::DispatchFeedback;

    let sent = Arc::new(Mutex::new(Vec::new()));
    let mut app = quote_client(Arc::clone(&sent));
    for destination in [CHAT, ChatId::User(90), ChatId::Secret(1)] {
        assert_eq!(
            app.client
                .dispatch_with_feedback(cross_chat_reply(destination)),
            DispatchFeedback::KeepDraft
        );
    }
    let mut protected = quoted_message();
    if let enums::Message::Message(row) = &mut protected {
        row.noforwards = true;
    }
    for (pts, original) in [
        (1, make_message(42, "🦀 цитата цитата", None, None)),
        (2, make_message(42, "🦀 цитата другая", None, None)),
        (3, protected),
    ] {
        app.deliver(
            types::UpdateShort {
                update: enums::Update::EditMessage(types::UpdateEditMessage {
                    message: original,
                    pts,
                    pts_count: 1,
                }),
                date: 10,
            }
            .to_bytes(),
        );
        assert_eq!(
            app.client.dispatch_with_feedback(cross_chat_reply(DEST_A)),
            DispatchFeedback::KeepDraft
        );
    }
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteMessages(types::UpdateDeleteMessages {
                messages: vec![42],
                pts: 4,
                pts_count: 1,
            }),
            date: 10,
        }
        .to_bytes(),
    );
    assert!(
        !app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == 42)
    );
    assert_eq!(
        app.client.dispatch_with_feedback(cross_chat_reply(DEST_A)),
        DispatchFeedback::KeepDraft
    );
    app.client.tick();
    assert!(sent.lock().expect("log").is_empty());
}

#[test]
fn external_reply_cannot_retry_after_deletion_but_can_be_dismissed() {
    use crangram_client::{DeliveryState, MessageRecovery};
    let sent = Arc::new(Mutex::new(Vec::new()));
    let mut app = quote_client(Arc::clone(&sent));
    app.client.dispatch(cross_chat_reply(DEST_A));
    assert!(app.tick_until(|_| !sent.lock().expect("log").is_empty()));
    let random_id = sent.lock().expect("log")[0].random_id;
    app.client.dispatch(ClientCommand::OpenChat(Some(DEST_A)));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == random_id && m.delivery == DeliveryState::Unconfirmed)
    }));
    app.deliver(
        types::UpdateShort {
            update: enums::Update::DeleteMessages(types::UpdateDeleteMessages {
                messages: vec![42],
                pts: 1,
                pts_count: 1,
            }),
            date: 10,
        }
        .to_bytes(),
    );
    let recover = |action| ClientCommand::RecoverMessage {
        chat: DEST_A,
        random_id,
        action,
    };
    app.client.dispatch(recover(MessageRecovery::Retry));
    app.client.tick();
    assert_eq!(sent.lock().expect("log").len(), 1);
    assert!(
        app.client
            .snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|s| s.contains("original"))
    );
    app.client.dispatch(recover(MessageRecovery::Dismiss));
    app.client.tick();
    assert!(
        !app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|m| m.id == random_id)
    );
}

mod attachments;

fn priced_chat(mut answer: impl FnMut(&[u8]) -> Reply + Send + 'static) -> SignedIn {
    SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(body) {
            if req.folder_id == Some(1) {
                return Reply::Silence;
            }
            let mut dialogs =
                types::messages::Dialogs::from_bytes(&dialogs_reply()).expect("dialogs");
            for user in &mut dialogs.users {
                if let enums::User::User(u) = user
                    && u.id == 88
                {
                    u.send_paid_messages_stars = Some(16);
                }
            }
            return Reply::Result(dialogs.to_bytes());
        }
        if functions::messages::GetHistory::from_bytes(body).is_ok() {
            return Reply::Result(history_reply());
        }
        if let Ok(req) = functions::users::GetFullUser::from_bytes(body) {
            assert!(matches!(req.id,enums::InputUser::InputUser(uid) if uid.user_id==88));
            let mut full_user =
                super::extended_profile::sample_user_full(88, None, None, None, None, 0);
            full_user.send_paid_messages_stars = Some(11);
            return Reply::Result(
                types::users::UserFull {
                    full_user,
                    users: vec![],
                    chats: vec![],
                }
                .to_bytes(),
            );
        }
        answer(body)
    })
}

#[test]
fn a_priced_forward_reviews_album_expansion_and_charges_only_the_private_destination() {
    let forwards = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&forwards);
    let mut app = priced_chat(move |body| {
        if let Ok(req) = functions::messages::ForwardMessages::from_bytes(body) {
            assert_eq!(req.id, [10, 11, 12]);
            captured
                .lock()
                .expect("forwards")
                .push((input_peer_user_id(&req.to_peer), req.allow_paid_stars));
            let updates = req
                .random_id
                .into_iter()
                .enumerate()
                .map(|(i, random_id)| {
                    enums::Update::MessageId(types::UpdateMessageId {
                        id: 100 + i32::try_from(i).expect("index"),
                        random_id,
                    })
                })
                .collect();
            return Reply::Result(
                types::Updates {
                    updates,
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_090,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    assert!(app.tick_until(
        |c| c.snapshot_ref().dialogs.len() >= 3 && c.snapshot_ref().active_messages.len() >= 5
    ));
    let forward = || {
        ClientCommand::ForwardBatch(ForwardBatch {
            source: CHAT,
            message_ids: vec![10],
            destinations: vec![DEST_A, DEST_B, DEST_A],
            comment: String::new(),
            options: ForwardOptions::default(),
        })
    };
    app.client.dispatch(forward());
    assert!(app.tick_until(|c| c.snapshot_ref().forward_payment.is_some()));
    let review = app
        .client
        .snapshot_ref()
        .forward_payment
        .as_ref()
        .expect("review");
    assert_eq!(review.amount(), "33 Stars");
    assert_eq!(review.message_count, 3);
    let first = review.id;
    app.client
        .dispatch(ClientCommand::CancelForwardPayment(first));
    app.client
        .dispatch(ClientCommand::ConfirmForwardPayment(first));
    app.client.tick();
    assert!(app.client.snapshot_ref().forward_payment.is_none());
    assert!(forwards.lock().expect("forwards").is_empty());
    app.client.dispatch(forward());
    app.client.tick();
    let id = app
        .client
        .snapshot_ref()
        .forward_payment
        .as_ref()
        .expect("second review")
        .id;
    assert_ne!(id, first);
    app.client
        .dispatch(ClientCommand::ConfirmForwardPayment(id));
    app.client
        .dispatch(ClientCommand::ConfirmForwardPayment(id));
    assert!(
        app.tick_until(|c| c.snapshot_ref().status_banner.as_deref()
            == Some("Forwarded 3 messages to 2 chats"))
    );
    assert_eq!(
        *forwards.lock().expect("forwards"),
        [(Some(88), Some(33)), (Some(89), None)]
    );
}

#[test]
fn a_priced_comment_and_album_are_separate_charges_and_need_every_receipt() {
    let mut app = priced_chat(|body| {
        if let Ok(req) = functions::messages::SendMessage::from_bytes(body) {
            assert_eq!(req.allow_paid_stars, Some(11));
            assert_eq!(input_peer_user_id(&req.peer), Some(88));
            assert_eq!(req.message, "Check these");
            return Reply::Result(
                types::Updates {
                    updates: vec![enums::Update::MessageId(types::UpdateMessageId {
                        id: 9,
                        random_id: req.random_id,
                    })],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_090,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::ForwardMessages::from_bytes(body) {
            assert_eq!(req.allow_paid_stars, Some(33));
            assert_eq!(req.id, [10, 11, 12]);
            return Reply::Result(empty_updates());
        }
        Reply::Silence
    });
    assert!(app.tick_until(
        |c| c.snapshot_ref().dialogs.len() >= 3 && c.snapshot_ref().active_messages.len() >= 5
    ));
    app.client
        .dispatch(ClientCommand::ForwardBatch(ForwardBatch {
            source: CHAT,
            message_ids: vec![11],
            destinations: vec![DEST_A],
            comment: "**Check these**".into(),
            options: ForwardOptions::default(),
        }));
    assert!(app.tick_until(|c| c.snapshot_ref().forward_payment.is_some()));
    let review = app
        .client
        .snapshot_ref()
        .forward_payment
        .as_ref()
        .expect("review");
    assert_eq!(review.amount(), "44 Stars");
    assert_eq!(review.comment, "**Check these**");
    app.client
        .dispatch(ClientCommand::ConfirmForwardPayment(review.id));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .status_banner
            .as_deref()
            .is_some_and(|s| s.contains("did not confirm every paid message"))
    }));
    assert!(app.client.snapshot_ref().forward_payment.is_none());
}

#[test]
fn leaving_the_source_chat_expires_paid_forward_consent() {
    let mut app = priced_chat(|body| {
        assert!(functions::messages::ForwardMessages::from_bytes(body).is_err());
        Reply::Silence
    });
    assert!(app.tick_until(
        |c| c.snapshot_ref().dialogs.len() >= 3 && c.snapshot_ref().active_messages.len() >= 5
    ));
    app.client.dispatch(ClientCommand::ForwardMessage {
        source: CHAT,
        message_id: 21,
        destination: DEST_A,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().forward_payment.is_some()));
    let id = app
        .client
        .snapshot_ref()
        .forward_payment
        .as_ref()
        .expect("review")
        .id;
    app.client.dispatch(ClientCommand::OpenChat(None));
    app.client
        .dispatch(ClientCommand::ConfirmForwardPayment(id));
    app.client.tick();
    assert!(app.client.snapshot_ref().forward_payment.is_none());
}
