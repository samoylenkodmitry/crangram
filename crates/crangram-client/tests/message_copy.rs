//! Clipboard text and Telegram quotes have different wire representations.
use crangram_client::{MessageQuote, TextSpan, TextStyleKind};

fn link(start: usize, end: usize, url: &str) -> TextSpan {
    TextSpan {
        start,
        end,
        kind: TextStyleKind::Link(url.into()),
    }
}

#[test]
fn copying_a_utf8_label_keeps_its_destination_and_quoting_keeps_its_offsets() {
    let text = "🦀 Пример ссылки рядом";
    let url = "https://example.org/guide?x=1#part";
    let label = "Пример ссылки";
    let start = text.find(label).expect("label");
    let end = start + label.len();
    let spans = [link(start, end, url)];
    let selected = MessageQuote::selected(text, &spans, end, start).expect("selection");
    assert_eq!(selected.link_target(), Some(url));
    assert_eq!(selected.text_with_links(), format!("{label} ({url})"));
    assert_eq!(selected.offset(), 3);
    assert_eq!(selected.text(), label);
    let part = MessageQuote::selected(text, &spans, start, start + "Пример".len()).expect("word");
    assert_eq!(part.link_target(), Some(url));
    let whole = MessageQuote::selected(text, &spans, 0, text.len()).expect("text");
    assert_eq!(whole.link_target(), None);
    assert_eq!(whole.text_with_links(), format!("🦀 {label} ({url}) рядом"));
}

#[test]
fn multiple_links_are_ordered_and_raw_urls_are_never_duplicated() {
    let text = "Map or menu https://example.org";
    let spans = [
        link(7, 11, "https://example.org/menu"),
        link(0, 3, "https://example.org/map"),
        link(12, text.len(), "https://example.org"),
        link(7, 11, "https://example.org/menu"),
        link(4, 6, "https://example.org/\ninvalid"),
    ];
    let q = MessageQuote::selected(text, &spans, text.len(), 0).expect("selection");
    assert!(q.link_target().is_none());
    assert_eq!(
        q.text_with_links(),
        "Map (https://example.org/map) or menu (https://example.org/menu) https://example.org"
    );
}
