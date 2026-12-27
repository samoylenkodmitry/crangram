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
