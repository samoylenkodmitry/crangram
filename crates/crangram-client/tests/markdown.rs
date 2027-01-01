//! Integration tests for Telegram Markdown parsing and UTF-16 entity encoding.

use crangram_client::{TextSpan, TextStyleKind, encode_entities, parse_markdown};
use crangram_tl::api::enums::MessageEntity;

#[test]
fn parses_markdown_styles_links_and_fenced_code() {
    let input = "Hello **bold** __italic__ ~~gone~~ `inline` ||secret|| [TG](https://telegram.org)";
    let parsed = parse_markdown(input);
    assert_eq!(parsed.text, "Hello bold italic gone inline secret TG");
    assert!(parsed.entities.contains(&TextSpan {
        start: 6,
        end: 10,
        kind: TextStyleKind::Bold,
    }));
    assert!(parsed.entities.contains(&TextSpan {
        start: 11,
        end: 17,
        kind: TextStyleKind::Italic,
    }));
    assert!(parsed.entities.contains(&TextSpan {
        start: 18,
        end: 22,
        kind: TextStyleKind::Strike,
    }));
    assert!(parsed.entities.contains(&TextSpan {
        start: 23,
        end: 29,
        kind: TextStyleKind::Code,
    }));
    assert!(parsed.entities.contains(&TextSpan {
        start: 30,
        end: 36,
        kind: TextStyleKind::Spoiler,
    }));
    assert!(parsed.entities.contains(&TextSpan {
        start: 37,
        end: 39,
        kind: TextStyleKind::Link("https://telegram.org".into()),
    }));

    let tl = encode_entities(&parsed.text, &parsed.entities);
    assert_eq!(tl.len(), 6);
    assert!(matches!(tl[0], MessageEntity::Bold(_)));
    assert!(matches!(tl[5], MessageEntity::TextUrl(_)));
}

#[test]
fn conference_formatting_and_restored_drafts_share_utf16_ranges() {
    use crangram_client::{
        format_entities_as_markdown,
        rich_text::{parse_conference_text, preview_text},
    };
    let source = "📄 **<u>План</u>** ||予定|| __ok__ ~~old~~";
    let parsed = parse_conference_text(source);
    assert_eq!(parsed.text, "📄 План 予定 ok old");
    assert_eq!(
        preview_text(&parsed.text, &parsed.entities),
        "📄 План •• ok old"
    );
    assert_eq!(
        format_entities_as_markdown(&parsed.text, &parsed.entities),
        source
    );
    let encoded = encode_entities(&parsed.text, &parsed.entities);
    assert_eq!(encoded.len(), 5);
    assert!(matches!(&encoded[0], MessageEntity::Bold(s) if (s.offset,s.length)==(3,4)));
    assert!(matches!(&encoded[1], MessageEntity::Underline(s) if (s.offset,s.length)==(3,4)));
    assert!(matches!(&encoded[2], MessageEntity::Spoiler(s) if (s.offset,s.length)==(8,2)));
    assert!(matches!(&encoded[3], MessageEntity::Italic(_)));
    assert!(matches!(&encoded[4], MessageEntity::Strike(_)));
    let raw = "`code` [text](https://example.org)";
    assert_eq!(parse_conference_text(raw).text, raw);
    assert!(parse_conference_text(raw).entities.is_empty());
    assert_eq!(parse_markdown(raw).entities.len(), 2);
}

#[test]
fn parses_fenced_code_block_with_language_and_preserves_unclosed_markers() {
    let fenced = parse_markdown("```rust\nlet x = **raw**;\n```");
    assert_eq!(fenced.text, "let x = **raw**;");
    assert_eq!(
        fenced.entities,
        vec![TextSpan {
            start: 0,
            end: fenced.text.len(),
            kind: TextStyleKind::Pre {
                language: "rust".into(),
            },
        }]
    );

    let unclosed = parse_markdown("price is **100 and __open");
    assert_eq!(unclosed.text, "price is **100 and __open");
    assert!(unclosed.entities.is_empty());

    let nested = parse_markdown("hi **__both__**!");
    assert_eq!(nested.text, "hi both!");
    assert_eq!(nested.entities.len(), 2);
}
