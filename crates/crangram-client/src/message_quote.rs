//! Telegram partial replies. Selection uses UTF-8 bytes. Telegram counts UTF-16 units.

use std::ops::Range;

use crangram_tl::api::enums;

use crate::{TextSpan, rich_text::encode_entities};

/// An exact excerpt and its position in the original message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageQuote {
    text: String,
    offset: i32,
    spans: Vec<TextSpan>,
}

impl MessageQuote {
    /// Captures a forward or reverse selection. Offsets must fall on character boundaries.
    #[must_use]
    pub fn selected(text: &str, spans: &[TextSpan], anchor: usize, focus: usize) -> Option<Self> {
        let range = anchor.min(focus)..anchor.max(focus);
        let excerpt = text.get(range.clone())?;
        if excerpt.trim().is_empty() {
            return None;
        }
        let offset = i32::try_from(text[..range.start].encode_utf16().count()).ok()?;
        Some(Self {
            text: excerpt.to_owned(),
            offset,
            spans: spans
                .iter()
                .filter_map(|s| clipped(s, &range, text))
                .collect(),
        })
    }

    /// Returns the selected text without normalization.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the starting offset in Telegram's UTF-16 code units.
    #[must_use]
    pub fn offset(&self) -> i32 {
        self.offset
    }

    pub(crate) fn apply(self, header: &mut Option<enums::InputReplyTo>) {
        if let Some(enums::InputReplyTo::Message(reply)) = header {
            let entities = encode_entities(&self.text, &self.spans);
            reply.quote_text = Some(self.text);
            reply.quote_offset = Some(self.offset);
            reply.quote_entities = (!entities.is_empty()).then_some(entities);
        }
    }
}

fn clipped(span: &TextSpan, range: &Range<usize>, text: &str) -> Option<TextSpan> {
    let start = span.start.max(range.start);
    let end = span.end.min(range.end);
    if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return None;
    }
    Some(TextSpan {
        start: start - range.start,
        end: end - range.start,
        kind: span.kind.clone(),
    })
}
