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
