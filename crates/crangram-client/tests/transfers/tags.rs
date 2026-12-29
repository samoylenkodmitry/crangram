//! Entity offsets and restored tags through the public message APIs.
use std::collections::HashMap;

use crangram_client::{
    storage::{StoredSecretMessage, load_secret_messages, save_secret_messages},
    updates::extract_chat_message,
};
use crangram_tl::{
    TlDeserialize,
    api::{enums, types},
};

use super::support::{Reply, SignedIn, history};

#[test]
fn tags_after_an_emoji_keep_their_exact_ranges_in_the_message_store() {
    let _dc = SignedIn::new(|_| Reply::Silence);
    let mut item = fixture();
    let enums::Message::Message(raw) = &mut item else {
        panic!("fixture")
    };
    raw.message = "🦀 $TEST #тег".into();
    raw.entities = Some(vec![
        enums::MessageEntity::Cashtag(types::MessageEntityCashtag {
            offset: 3,
            length: 5,
        }),
        enums::MessageEntity::Hashtag(types::MessageEntityHashtag {
            offset: 9,
            length: 4,
        }),
    ]);
    let message = extract_chat_message(&item, &HashMap::new(), &HashMap::new(), 0)
        .expect("message")
        .message;
    let stored = StoredSecretMessage {
        message,
        expires_at_ms: None,
    };
    save_secret_messages(42, std::slice::from_ref(&stored)).expect("save");
    let rows = load_secret_messages(42).expect("restore");
    let result = &rows[0].message;
    assert_eq!(result.entities, stored.message.entities);
    assert_eq!(
        result
            .entities
            .iter()
            .map(|s| &result.text[s.start..s.end])
            .collect::<Vec<_>>(),
        ["$TEST", "#тег"]
    );
    assert_ne!(result.entities[0].kind, result.entities[1].kind);
}

fn fixture() -> enums::Message {
    let mut page = types::messages::Messages::from_bytes(&history(&[(
        7,
        enums::MessageMedia::Empty(types::MessageMediaEmpty {}),
    )]))
    .expect("message");
    page.messages.remove(0)
}

#[test]
fn a_rich_post_keeps_its_nested_cashtag() {
    let mut item = fixture();
    let enums::Message::Message(raw) = &mut item else {
        panic!("fixture")
    };
    raw.message.clear();
    raw.rich_message = Some(types::RichMessage {
        rtl: false,
        part: false,
        blocks: vec![enums::PageBlock::Paragraph(types::PageBlockParagraph {
            text: enums::RichText::TextCashtag(Box::new(types::TextCashtag {
                text: Box::new(enums::RichText::TextPlain(types::TextPlain {
                    text: "$TEST".into(),
                })),
            })),
        })],
        photos: Vec::new(),
        documents: Vec::new(),
    });
    let result = extract_chat_message(&item, &HashMap::new(), &HashMap::new(), 0)
        .expect("rich post")
        .message;
    assert_eq!(result.text, "$TEST");
    assert_eq!(result.entities.len(), 1);
    let tag = &result.entities[0];
    assert_eq!(tag.kind, crangram_client::TextStyleKind::Cashtag);
    assert_eq!(&result.text[tag.start..tag.end], "$TEST");
}
