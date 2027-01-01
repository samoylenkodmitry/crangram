//! Expandable Telegram quotes through public rich text, wire and store APIs.
use std::collections::HashMap;

use crangram_client::{
    RichText, TextStyleKind, encode_entities, parse_clipboard_html, parse_markdown,
    storage::{StoredSecretMessage, load_secret_messages, save_secret_messages},
    updates::{extract_chat_message, parse_entities},
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn, history};

fn page() -> types::messages::Messages {
    let item = enums::MessageMedia::Empty(types::MessageMediaEmpty {});
    types::messages::Messages::from_bytes(&history(&[(7, item)])).expect("history")
}

fn excerpt(body: &RichText) -> &str {
    let span = body
        .entities
        .iter()
        .find(|s| s.kind == TextStyleKind::ExpandableBlockquote)
        .expect("expandable quote");
    &body.text[span.start..span.end]
}

#[test]
fn nested_styles_and_the_quote_flag_survive_the_wire_and_store() {
    let _dc = SignedIn::new(|_| Reply::Silence);
    let body = parse_clipboard_html("🦀<blockquote expandable>Привет <b>world</b></blockquote>End");
    assert_eq!(excerpt(&body), "Привет world");
    let wire = encode_entities(&body.text, &body.entities);
    assert!(wire.iter().any(|e|matches!(e,enums::MessageEntity::Blockquote(q) if q.collapsed && q.offset==3 && q.length==12)));
    let mut fixture = page().messages.remove(0);
    let enums::Message::Message(raw) = &mut fixture else {
        panic!("missing fixture")
    };
    raw.message = body.text;
    raw.entities = Some(wire);
    let item =
        extract_chat_message(&fixture, &HashMap::new(), &HashMap::new(), 0).expect("message");
    assert!(
        item.message
            .entities
            .iter()
            .any(|s| s.kind == TextStyleKind::ExpandableBlockquote)
    );
    assert!(
        item.message
            .entities
            .iter()
            .any(|s| s.kind == TextStyleKind::Bold)
    );
    let stored = StoredSecretMessage {
        message: item.message,
        expires_at_ms: None,
    };
    save_secret_messages(40, std::slice::from_ref(&stored)).expect("store message");
    let rows = load_secret_messages(40).expect("read message");
    assert_eq!(rows[0].message.entities, stored.message.entities);
}

#[test]
fn ordinary_quotes_keep_their_original_tag() {
    let body =
        parse_clipboard_html(r#"<blockquote title="not expandable here">plain</blockquote>"#);
    let wire = encode_entities(&body.text, &body.entities);
    assert!(matches!(wire.as_slice(),[enums::MessageEntity::Blockquote(q)] if !q.collapsed));
    assert_eq!(parse_entities(&body.text, &wire), body.entities);
}

#[test]
fn edits_before_inside_and_after_a_quote_keep_its_range_and_flag() {
    let source = parse_clipboard_html("Before<blockquote expandable>old text</blockquote>End");
    for (text, expected) in [
        ("🌙 Before\nold text\nEnd", "old text"),
        ("Before\nnew 🦀 text\nEnd", "new 🦀 text"),
        ("Before\nold text\nAfter", "old text"),
    ] {
        let mut edited = parse_markdown(text);
        edited.preserve_quotes(&source.text, &source.entities);
        assert_eq!(excerpt(&edited), expected);
        assert_eq!(
            parse_entities(text, &encode_entities(text, &edited.entities)),
            edited.entities
        );
    }
    let mut removed = parse_markdown("Before\n\nEnd");
    removed.preserve_quotes(&source.text, &source.entities);
    assert!(removed.entities.is_empty());
}

#[test]
fn editing_and_sending_a_quote_keep_the_flag_on_the_outgoing_rpc() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use crangram_client::{ClientCommand, SendDeliveryMode};
    let edited = Arc::new(AtomicBool::new(false));
    let sent = Arc::new(AtomicBool::new(false));
    let observed_edit = Arc::clone(&edited);
    let observed_send = Arc::clone(&sent);
    let mut app = SignedIn::new(move |data| {
        if functions::messages::GetHistory::from_bytes(data).is_ok() {
            let mut response = page();
            let enums::Message::Message(msg) = &mut response.messages[0] else {
                panic!("message")
            };
            msg.message = "Sample\nAfter".into();
            msg.out = true;
            msg.entities = Some(vec![enums::MessageEntity::Blockquote(
                types::MessageEntityBlockquote {
                    offset: 0,
                    length: 6,
                    collapsed: true,
                },
            )]);
            return Reply::Result(response.to_bytes());
        }
        if let Ok(req) = functions::messages::EditMessage::from_bytes(data) {
            assert_eq!(req.id, 7);
            assert!(
                matches!(req.entities.as_deref(),Some([enums::MessageEntity::Blockquote(q)]) if q.collapsed && q.length==6 && q.offset==3)
            );
            observed_edit.store(true, Ordering::SeqCst);
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(data) {
            assert!(
                matches!(req.entities.as_deref(),Some([enums::MessageEntity::Blockquote(q)]) if q.collapsed && q.offset==0 && q.length==6)
            );
            observed_send.store(true, Ordering::SeqCst);
        }
        Reply::Silence
    });
    assert!(app.tick_until(|client| {
        client
            .snapshot_ref()
            .active_messages
            .iter()
            .any(|msg| msg.id == 7)
    }));
    app.client.dispatch(ClientCommand::EditMessage {
        preview: crangram_client::LinkPreview::Automatic,
        chat: CHAT,
        message_id: 7,
        text: "🌙\nSample\nAfter".into(),
    });
    assert!(app.tick_until(|_| edited.load(Ordering::SeqCst)));
    let body = parse_clipboard_html("<blockquote expandable>Sample</blockquote>");
    app.client.dispatch(ClientCommand::SendText {
        preview: crangram_client::LinkPreview::Automatic,
        chat: CHAT,
        text: body.text,
        entities: body.entities,
        reply_to_id: None,
        quote: None,
        delivery_mode: SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|_| sent.load(Ordering::SeqCst)));
}

#[test]
fn spoiler_previews_hide_the_text_but_the_outgoing_quote_keeps_telegram_offsets() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use crangram_client::{ClientCommand, MessageQuote, SendDeliveryMode};

    let sent = Arc::new(AtomicBool::new(false));
    let outgoing = Arc::clone(&sent);
    let mut app = SignedIn::new(move |request| {
        if functions::messages::GetHistory::from_bytes(request).is_ok() {
            let mut result = types::messages::Messages::from_bytes(&quoted_post(93)).expect("page");
            let enums::Message::Message(post) = &mut result.messages[0] else {
                panic!("post")
            };
            let Some(enums::MessageReplyHeader::MessageReplyHeader(reply)) = &mut post.reply_to
            else {
                panic!("quote")
            };
            let entities = vec![enums::MessageEntity::Spoiler(types::MessageEntitySpoiler {
                offset: 3,
                length: 4,
            })];
            post.message = "🦀 тайна".to_owned();
            post.entities = Some(entities.clone());
            reply.quote_text = Some(post.message.clone());
            reply.quote_entities = Some(entities);
            return Reply::Result(result.to_bytes());
        }
        if let Ok(send) = functions::messages::SendMessage::from_bytes(request) {
            let Some(enums::InputReplyTo::Message(header)) = send.reply_to else {
                panic!("reply")
            };
            assert_eq!(header.quote_text.as_deref(), Some("тайна"));
            assert_eq!(header.quote_offset, Some(3));
            assert!(
                matches!(header.quote_entities.as_deref(), Some([enums::MessageEntity::Spoiler(s)]) if s.offset == 0 && s.length == 4)
            );
            outgoing.store(true, Ordering::Release);
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    let row = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(row.text, "🦀 тайна");
    assert_eq!(row.reply_preview.as_deref(), Some("🦀 ••••а"));
    assert_eq!(crangram_client::updates::message_preview(row), "🦀 ••••а");
    let quote = MessageQuote::selected(&row.text, &row.entities, "🦀 ".len(), row.text.len())
        .expect("selection");
    assert_eq!(quote.preview(), "••••а");
    app.client.dispatch(ClientCommand::SendText {
        preview: crangram_client::LinkPreview::Automatic,
        chat: CHAT,
        text: "reply".into(),
        entities: vec![],
        reply_to_id: Some(row.id),
        quote: Some(quote),
        delivery_mode: SendDeliveryMode::Normal,
    });
    assert!(app.tick_until(|_| sent.load(Ordering::Acquire)));
}

fn quoted_post(source: i64) -> Vec<u8> {
    quoted_message(enums::Peer::User(types::PeerUser { user_id: source }), 7)
}

fn quoted_message(peer: enums::Peer, id: i32) -> Vec<u8> {
    let mut result = page();
    let enums::Message::Message(post) = &mut result.messages[0] else {
        panic!("post")
    };
    let mut header = crangram_tl::TlWriter::new();
    header.write_u32(types::MessageReplyHeader::CONSTRUCTOR_ID);
    header.write_u32(1 | (1 << 4) | (1 << 6) | (1 << 9));
    header.write_i32(id);
    peer.serialize_boxed(&mut header);
    header.write_str("Original excerpt");
    post.reply_to = Some(enums::MessageReplyHeader::from_bytes(header.as_slice()).expect("quote"));
    post.message = "A response".into();
    result.to_bytes()
}

fn original_post(source: i64) -> Vec<u8> {
    let mut original = page();
    let enums::Message::Message(post) = &mut original.messages[0] else {
        panic!("original")
    };
    post.peer_id = enums::Peer::User(types::PeerUser { user_id: source });
    post.message = "Original post".into();
    original.to_bytes()
}

#[test]
fn opening_a_cross_chat_quote_checks_the_peer_and_fetches_the_original_window() {
    use crangram_client::{ChatId, ClientCommand};
    use functions::messages::GetHistory;

    for source in [93, 5] {
        let mut app = SignedIn::new(move |query| {
            let Ok(request) = GetHistory::from_bytes(query) else {
                return Reply::Silence;
            };
            match request.peer {
                enums::InputPeer::User(user) if user.user_id == 77 => {
                    Reply::Result(quoted_post(source))
                }
                enums::InputPeer::Self_(_) => Reply::Result(original_post(source)),
                _ => panic!("unavailable peer must not receive a history request"),
            }
        });
        assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
        let row = &app.client.snapshot_ref().active_messages[0];
        assert_eq!(row.reply_to_id, None);
        assert_eq!(row.reply_preview.as_deref(), Some("Original excerpt"));
        app.client.dispatch(ClientCommand::OpenQuotedMessage {
            chat: CHAT,
            message_id: row.id,
        });
        if source == 93 {
            app.client.tick();
            let state = app.client.snapshot_ref();
            assert_eq!(state.active_chat, Some(CHAT));
            assert_eq!(
                state.status_banner.as_deref(),
                Some("The original conversation is unavailable")
            );
            assert!(state.jump_target_message_id.is_none());
        } else {
            assert!(app.tick_until(|c| {
                let state = c.snapshot_ref();
                state.active_chat == Some(ChatId::User(source))
                    && state.jump_target_message_id == Some(7)
                    && state
                        .active_messages
                        .iter()
                        .any(|row| row.text == "Original post")
            }));
        }
    }
}

#[test]
fn a_missing_cross_chat_original_keeps_the_reader_in_the_conversation() {
    use crangram_client::{ChatId, ClientCommand};
    use functions::messages::GetHistory;

    // The other conversation and the current one both contain a message with id 7.
    for result in [
        Reply::Result(history(&[])),
        Reply::Result(page().to_bytes()),
        Reply::Error(400, "MESSAGE_ID_INVALID".into()),
    ] {
        let mut response = Some(result);
        let mut app = SignedIn::new(move |query| {
            let Ok(request) = GetHistory::from_bytes(query) else {
                return Reply::Silence;
            };
            match request.peer {
                enums::InputPeer::User(user) if user.user_id == 77 => Reply::Result(quoted_post(5)),
                enums::InputPeer::Self_(_) => {
                    if let Some(first) = response.take() {
                        assert_eq!(
                            request.offset_id, 8,
                            "a lookup must not open the other chat first"
                        );
                        first
                    } else {
                        Reply::Result(original_post(5))
                    }
                }
                _ => Reply::Silence,
            }
        });
        assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
        app.client.dispatch(ClientCommand::OpenQuotedMessage {
            chat: CHAT,
            message_id: 7,
        });
        assert_eq!(app.client.snapshot_ref().active_chat, Some(CHAT));
        assert!(app.tick_until(|c| c.snapshot_ref().status_banner.is_some()));
        let snapshot = app.client.snapshot_ref();
        assert_eq!(
            snapshot.status_banner.as_deref(),
            Some("The original message is unavailable")
        );
        assert_eq!(snapshot.active_chat, Some(ChatId::User(77)));
        assert_eq!(snapshot.active_messages[0].text, "A response");
        assert_eq!(
            snapshot.active_messages[0].reply_preview.as_deref(),
            Some("Original excerpt")
        );
        assert!(snapshot.jump_target_message_id.is_none());
        app.client.dispatch(ClientCommand::OpenQuotedMessage {
            chat: CHAT,
            message_id: 7,
        });
        assert!(app.tick_until(|c| {
            let state = c.snapshot_ref();
            state.active_chat == Some(ChatId::User(5)) && state.jump_target_message_id == Some(7)
        }));
        assert_eq!(
            app.client.snapshot_ref().status_banner,
            None,
            "a successful retry clears the lookup error"
        );
    }
}

#[test]
fn a_deleted_cross_chat_reply_cannot_pull_the_reader_into_another_chat() {
    use crangram_client::ClientCommand;
    use functions::messages::GetHistory;

    let mut app = SignedIn::new(move |query| {
        let Ok(request) = GetHistory::from_bytes(query) else {
            return Reply::Silence;
        };
        match request.peer {
            enums::InputPeer::User(user) if user.user_id == 77 => Reply::Result(quoted_post(5)),
            enums::InputPeer::Self_(_) => {
                let deleted = types::UpdateShort {
                    update: enums::Update::DeleteMessages(types::UpdateDeleteMessages {
                        messages: vec![7],
                        pts: 1,
                        pts_count: 1,
                    }),
                    date: 10,
                };
                let original = original_post(5);
                Reply::UpdateAndResult(deleted.to_bytes(), original)
            }
            _ => Reply::Silence,
        }
    });
    assert!(app.tick_until(|c| !c.snapshot_ref().active_messages.is_empty()));
    app.client.dispatch(ClientCommand::OpenQuotedMessage {
        chat: CHAT,
        message_id: 7,
    });
    assert!(
        app.tick_until(|c| c.snapshot_ref().active_messages.is_empty()
            || c.snapshot_ref().active_chat != Some(CHAT))
    );
    // The next update follows the lookup result on the same connection.
    let mut next = page().messages.remove(0);
    let enums::Message::Message(row) = &mut next else {
        panic!("message")
    };
    row.id = 8;
    row.message = "Next message".into();
    app.deliver(
        types::UpdateShort {
            update: enums::Update::NewMessage(types::UpdateNewMessage {
                message: next,
                pts: 2,
                pts_count: 1,
            }),
            date: 11,
        }
        .to_bytes(),
    );
    let state = app.client.snapshot_ref();
    assert_eq!(state.active_chat, Some(CHAT));
    assert_eq!(state.active_messages.len(), 1);
    assert_eq!(state.active_messages[0].text, "Next message");
    assert!(state.jump_target_message_id.is_none());
    assert!(state.status_banner.is_none());
}

fn visible_forum_dialogs() -> types::messages::Dialogs {
    let mut data = super::dialogs::forum_dialogs();
    if let enums::Dialog::Dialog(d) = &mut data.dialogs[0] {
        d.folder_id = None;
    }
    data
}

#[test]
fn a_forum_quote_opens_its_thread_at_the_post_even_before_the_topic_index_arrives() {
    use crangram_client::{ChatId, ClientCommand, TopicHistory};
    use functions::messages::{GetDialogs, GetHistory, GetReplies};

    use super::{
        dialogs::forum_peer,
        forum::{FORUM, message},
    };

    for root in [Some(42), None] {
        let topic = root.unwrap_or(TopicHistory::GENERAL);
        let mut app = SignedIn::new(move |query| {
            if let Ok(req) = GetDialogs::from_bytes(query)
                && req.folder_id != Some(1)
            {
                return Reply::Result(visible_forum_dialogs().to_bytes());
            }
            let original = || {
                let mut row = message(84, 84, "Original post", root);
                if let enums::Message::Message(m) = &mut row
                    && let Some(enums::MessageReplyHeader::MessageReplyHeader(h)) = &mut m.reply_to
                {
                    h.reply_to_top_id = root;
                    h.reply_to_msg_id = Some(76);
                }
                row
            };
            if let Ok(req) = GetHistory::from_bytes(query) {
                match req.peer {
                    enums::InputPeer::User(user) if user.user_id == 77 => {
                        return Reply::Result(quoted_message(forum_peer(), 84));
                    }
                    enums::InputPeer::Channel(channel) if channel.channel_id == FORUM => {
                        let mut window = page();
                        window.messages = vec![message(85, 85, "Sibling", Some(56)), original()];
                        return Reply::Result(window.to_bytes());
                    }
                    _ => {}
                }
            }
            if let Ok(req) = GetReplies::from_bytes(query) {
                assert_eq!((req.msg_id, req.offset_id), (topic, 85));
                let mut thread = page();
                thread.messages = vec![original()];
                return Reply::Result(thread.to_bytes());
            }
            Reply::Silence
        });
        let forum = ChatId::Channel(FORUM);
        assert!(app.tick_until(|c| {
            let state = c.snapshot_ref();
            state.dialogs.iter().any(|d| d.id == forum) && !state.active_messages.is_empty()
        }));
        app.client.dispatch(ClientCommand::OpenQuotedMessage {
            chat: CHAT,
            message_id: 7,
        });
        assert!(app.tick_until(|c| c.snapshot_ref().jump_target_message_id == Some(84)));
        let state = app.client.snapshot_ref();
        assert_eq!(state.active_chat, Some(forum));
        assert_eq!(state.active_forum_topic_id, Some(topic));
        assert_eq!(state.active_messages.len(), 1);
        assert_eq!(state.active_messages[0].text, "Original post");
    }
}

fn forum_access_update(chats: Vec<enums::Chat>) -> Vec<u8> {
    types::Updates {
        updates: vec![],
        users: vec![],
        chats,
        date: 100,
        seq: 0,
    }
    .to_bytes()
}

#[test]
fn a_forbidden_forum_cannot_reopen_from_an_older_quote_window() {
    use crangram_client::{ChatId, ClientCommand};
    use functions::messages::{GetDialogs, GetHistory};

    use super::{
        dialogs::{forum_dialogs, forum_peer},
        forum::{FORUM, message},
    };

    // Access can be revoked before the result arrives or by the result itself.
    let mut restricted = forum_dialogs().chats.remove(0);
    let enums::Chat::Channel(peer) = &mut restricted else {
        panic!("forum")
    };
    peer.banned_rights = Some(
        crangram_client::MemberRestrictions {
            view_messages: true,
            ..Default::default()
        }
        .to_tl(),
    );
    let forbidden = enums::Chat::ChannelForbidden(Box::new(types::ChannelForbidden {
        broadcast: false,
        megagroup: true,
        monoforum: false,
        id: FORUM,
        access_hash: 123,
        title: "Private forum".into(),
        until_date: None,
    }));
    for (revoke_first, peer) in [
        (true, forbidden.clone()),
        (false, forbidden),
        (false, restricted),
    ] {
        let mut revoked = Some(peer);
        let mut app = SignedIn::new(move |query| {
            if let Ok(req) = GetDialogs::from_bytes(query)
                && req.folder_id != Some(1)
            {
                return Reply::Result(visible_forum_dialogs().to_bytes());
            }
            let Ok(req) = GetHistory::from_bytes(query) else {
                return Reply::Silence;
            };
            match req.peer {
                enums::InputPeer::User(user) if user.user_id == 77 => {
                    Reply::Result(quoted_message(forum_peer(), 84))
                }
                enums::InputPeer::Channel(channel) if channel.channel_id == FORUM => {
                    let mut window = page();
                    window.messages = vec![message(84, 84, "Source post", Some(42))];
                    if let Some(denied) = revoked.take() {
                        if revoke_first {
                            window.chats = forum_dialogs().chats;
                            return Reply::UpdateAndResult(
                                forum_access_update(vec![denied]),
                                window.to_bytes(),
                            );
                        }
                        window.chats = vec![denied];
                    }
                    Reply::Result(window.to_bytes())
                }
                _ => Reply::Silence,
            }
        });
        let forum = ChatId::Channel(FORUM);
        assert!(app.tick_until(|c| {
            let state = c.snapshot_ref();
            state.dialogs.iter().any(|d| d.id == forum) && !state.active_messages.is_empty()
        }));
        let open = || ClientCommand::OpenQuotedMessage {
            chat: CHAT,
            message_id: 7,
        };
        app.client.dispatch(open());
        assert!(app.tick_until(|c| {
            let state = c.snapshot_ref();
            state.active_chat != Some(CHAT) || state.status_banner.is_some()
        }));
        let state = app.client.snapshot_ref();
        assert_eq!(
            state.active_chat,
            Some(CHAT),
            "revoked first: {revoke_first}"
        );
        assert_eq!(
            state.status_banner.as_deref(),
            Some("The original conversation is unavailable")
        );
        assert_eq!(
            state.active_messages[0].reply_preview.as_deref(),
            Some("Original excerpt")
        );
        assert!(state.jump_target_message_id.is_none());

        // A ban and an unjoined public forum both carry a hash and left=true.
        let mut restored = forum_dialogs().chats;
        let enums::Chat::Channel(record) = &mut restored[0] else {
            panic!("forum")
        };
        record.left = true;
        record.username = Some("public_forum".into());
        app.deliver(forum_access_update(restored));
        app.client.dispatch(open());
        assert!(app.tick_until(|c| c.snapshot_ref().active_chat == Some(forum)));
        assert!(app.client.snapshot_ref().status_banner.is_none());
    }
}
