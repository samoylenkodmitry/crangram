//! Telegram partial replies. Selection uses UTF-8 bytes. Telegram counts UTF-16 units.

use std::ops::Range;

use crangram_tl::api::enums;

use crate::{AttachmentReply, ChatId, TextSpan, TextStyleKind};

/// The message addressed by a draft, edited attachment or album.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DraftReply {
    /// A message within the destination conversation.
    Local(AttachmentReply),
    /// A selected passage from a different conversation.
    External(SelectedQuote),
}

impl DraftReply {
    pub(crate) fn source(&self) -> Option<ChatId> {
        match self {
            Self::Local(_) => None,
            Self::External(selection) => Some(selection.source),
        }
    }

    pub(crate) fn id(&self) -> i64 {
        match self {
            Self::Local(reply) => reply.message_id,
            Self::External(selection) => selection.message_id.into(),
        }
    }

    /// Returns the selected passage when this reply quotes text.
    #[must_use]
    pub fn quote(&self) -> Option<&MessageQuote> {
        match self {
            Self::Local(reply) => reply.quote.as_ref(),
            Self::External(selection) => Some(&selection.excerpt),
        }
    }
}

/// A selection tied to its original cloud message, independent of the destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedQuote {
    /// Original conversation.
    pub source: ChatId,
    /// Server ID in the original conversation.
    pub message_id: i32,
    /// Selected text with its relative formatting.
    pub excerpt: MessageQuote,
}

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
        Self::selected_in(text, spans, 0, anchor, focus)
    }

    /// Captures a selection in an independently rendered part of a message.
    /// The prefix length counts UTF-16 units. The selection uses local UTF-8 bytes.
    #[must_use]
    pub fn selected_in(
        text: &str,
        spans: &[TextSpan],
        prefix_units: usize,
        anchor: usize,
        focus: usize,
    ) -> Option<Self> {
        let range = anchor.min(focus)..anchor.max(focus);
        let excerpt = text.get(range.clone())?;
        if excerpt.trim().is_empty() {
            return None;
        }
        let offset =
            i32::try_from(prefix_units.checked_add(text[..range.start].encode_utf16().count())?)
                .ok()?;
        Some(Self {
            text: excerpt.to_owned(),
            offset,
            spans: spans
                .iter()
                .filter_map(|s| s.clipped_to(&range, text))
                .collect(),
        })
    }

    /// Returns the selected text without normalization.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The selected passage with spoilers concealed for a reply or draft preview.
    #[must_use]
    pub fn preview(&self) -> std::borrow::Cow<'_, str> {
        crate::rich_text::preview_text(&self.text, &self.spans)
    }

    pub(crate) fn spans(&self) -> &[TextSpan] {
        &self.spans
    }

    /// Returns a unique link destination when the entire excerpt is part of one label.
    #[must_use]
    pub fn link_target(&self) -> Option<&str> {
        let mut links = self
            .spans
            .iter()
            .filter_map(|span| destination(&self.text, span));
        let (span, url) = links.next()?;
        (span.start == 0 && span.end == self.text.len() && links.all(|(_, other)| other == url))
            .then_some(url)
    }

    /// Plain text with labeled links expanded for the clipboard.
    #[must_use]
    pub fn text_with_links(&self) -> String {
        expand_links(&self.text, &self.spans)
    }

    /// Returns the starting offset in Telegram's UTF-16 code units.
    #[must_use]
    pub fn offset(&self) -> i32 {
        self.offset
    }

    // Check both text and entities at the original position, even for repeated words.
    pub(crate) fn matches(&self, message: &crate::ChatMessage) -> bool {
        Self::at(message, self.offset, self.text.len()).as_ref() == Some(self)
    }

    pub(crate) fn at(message: &crate::ChatMessage, offset: i32, bytes: usize) -> Option<Self> {
        let offset = usize::try_from(offset).ok()?;
        let mut units = 0;
        let (start, _) = message.text.char_indices().find(|(_, ch)| {
            let at_offset = units == offset;
            units += ch.len_utf16();
            at_offset
        })?;
        Self::selected(
            &message.text,
            &message.entities,
            start,
            start.checked_add(bytes)?,
        )
    }

    pub(crate) fn apply_with_users(
        self,
        header: &mut Option<enums::InputReplyTo>,
        resolve_user: impl Fn(i64) -> Option<enums::InputUser>,
    ) {
        if let Some(enums::InputReplyTo::Message(reply)) = header {
            let entities =
                crate::rich_text::encode_entities_with_users(&self.text, &self.spans, resolve_user);
            reply.quote_text = Some(self.text);
            reply.quote_offset = Some(self.offset);
            reply.quote_entities = (!entities.is_empty()).then_some(entities);
        }
    }
}

impl TextSpan {
    /// Clips a span to a message fragment and rebases it to the fragment's first byte.
    #[must_use]
    pub fn clipped_to(&self, range: &Range<usize>, text: &str) -> Option<Self> {
        let span = self;
        let start = span.start.max(range.start);
        let end = span.end.min(range.end);
        if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            return None;
        }
        Some(Self {
            start: start - range.start,
            end: end - range.start,
            kind: span.kind.clone(),
        })
    }
}

fn destination<'a>(text: &str, span: &'a TextSpan) -> Option<(&'a TextSpan, &'a str)> {
    let TextStyleKind::Link(url) = &span.kind else {
        return None;
    };
    let label = text.get(span.start..span.end)?;
    if label.is_empty() || url.trim().is_empty() || url.chars().any(char::is_control) {
        return None;
    }
    Some((span, url.as_str()))
}

pub(crate) fn expand_links(text: &str, spans: &[TextSpan]) -> String {
    let mut links: Vec<_> = spans
        .iter()
        .filter_map(|span| destination(text, span))
        .filter(|(span, target)| &text[span.start..span.end] != *target)
        .collect();
    if links.is_empty() {
        return text.to_owned();
    }
    links.sort_by_key(|(s, _)| (s.start, core::cmp::Reverse(s.end)));
    let mut result = String::with_capacity(text.len());
    let mut offset = 0;
    for (span, url) in links {
        if span.start < offset {
            continue;
        }
        result.push_str(&text[offset..span.end]);
        result.push_str(" (");
        result.push_str(url);
        result.push(')');
        offset = span.end;
    }
    result.push_str(&text[offset..]);
    result
}
