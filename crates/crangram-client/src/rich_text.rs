//! HTML-to-Telegram rich text conversion and UTF-16 entity encoding.

mod inline;

use std::borrow::Cow;

use crangram_tl::api::{enums, types};
pub use inline::{ComposeSyntax, InlineFormat};

use crate::model::{TextSpan, TextStyleKind};

/// Conceals spoiler entities on surfaces without an explicit reveal action.
/// Use this only for display. Byte offsets and Telegram payloads refer to the original.
#[must_use]
pub fn preview_text<'a>(text: &'a str, spans: &[TextSpan]) -> Cow<'a, str> {
    let mut hidden: Vec<_> = spans
        .iter()
        .filter(|s| {
            matches!(s.kind, TextStyleKind::Spoiler) && s.start < s.end && s.start < text.len()
        })
        .map(|s| (s.start, s.end))
        .collect();
    if hidden.is_empty() {
        return Cow::Borrowed(text);
    }
    hidden.sort_unstable();
    let mut next = hidden.into_iter().peekable();
    let mut until = 0;
    let mut masked = String::with_capacity(text.len());
    for (start, ch) in text.char_indices() {
        while let Some((_, end)) = next.next_if(|(offset, _)| *offset < start + ch.len_utf8()) {
            until = until.max(end);
        }
        masked.push(if start < until && !ch.is_whitespace() {
            '•'
        } else {
            ch
        });
    }
    Cow::Owned(masked)
}

/// Returns a read-only preview of a composer's Markdown. Hide spoilers and
/// omit link destinations without modifying the source used to sync or send.
#[must_use]
pub fn draft_preview(markdown: &str) -> String {
    let parsed = parse_markdown(markdown);
    match preview_text(&parsed.text, &parsed.entities) {
        Cow::Borrowed(_) => parsed.text,
        Cow::Owned(masked) => masked,
    }
}

/// Plain message text paired with UTF-8 byte-offset formatting spans.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RichText {
    /// Extracted plain text body.
    pub text: String,
    /// Formatting spans indexed by UTF-8 byte offsets into [`text`](Self::text).
    pub entities: Vec<TextSpan>,
}

struct OpenSpan {
    tag: String,
    start: usize,
    kind: Option<TextStyleKind>,
}

/// Converts clipboard HTML markup into plain text and Telegram [`TextSpan`] formatting.
#[must_use]
pub fn parse_clipboard_html(html: &str) -> RichText {
    let mut text = String::with_capacity(html.len().min(4096));
    let mut spans: Vec<TextSpan> = Vec::new();
    let mut stack: Vec<OpenSpan> = Vec::new();
    let mut skip_depth: usize = 0;
    let mut pre_depth: usize = 0;

    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if html[i..].starts_with("<!--") {
                i = html[i + 4..]
                    .find("-->")
                    .map_or(bytes.len(), |end| i + 4 + end + 3);
                continue;
            }
            let Some(rel_end) = html[i + 1..].find('>') else {
                break;
            };
            let raw_tag = html[i + 1..i + 1 + rel_end].trim();
            i += rel_end + 2;
            handle_html_tag(
                raw_tag,
                &mut text,
                &mut spans,
                &mut stack,
                &mut skip_depth,
                &mut pre_depth,
            );
            continue;
        }

        let next_tag = html[i..].find('<').map_or(bytes.len(), |off| i + off);
        if skip_depth == 0 {
            let chunk = decode_html_entities(&html[i..next_tag]);
            if pre_depth > 0 {
                text.push_str(&chunk);
            } else {
                push_collapsed_text(&mut text, &chunk);
            }
        }
        i = next_tag;
    }

    while let Some(open) = stack.pop() {
        close_span(open, text.len(), &mut spans);
    }
    trim_rich_text(text, spans)
}

fn handle_html_tag(
    raw_tag: &str,
    text: &mut String,
    spans: &mut Vec<TextSpan>,
    stack: &mut Vec<OpenSpan>,
    skip_depth: &mut usize,
    pre_depth: &mut usize,
) {
    if raw_tag.is_empty() || raw_tag.starts_with('!') || raw_tag.starts_with('?') {
        return;
    }
    let is_close = raw_tag.starts_with('/');
    let self_closing = raw_tag.ends_with('/');
    let trimmed = raw_tag.trim_start_matches('/').trim_end_matches('/').trim();
    let name_end = trimmed
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(trimmed.len());
    let tag = trimmed[..name_end].to_ascii_lowercase();
    let attrs = trimmed[name_end..].trim();

    if matches!(
        tag.as_str(),
        "head" | "style" | "script" | "title" | "noscript" | "meta" | "link"
    ) {
        if matches!(tag.as_str(), "meta" | "link") || self_closing {
            return;
        }
        if is_close {
            *skip_depth = skip_depth.saturating_sub(1);
        } else {
            *skip_depth = skip_depth.saturating_add(1);
        }
        return;
    }
    if *skip_depth > 0 {
        return;
    }

    if is_close {
        if tag == "pre" {
            *pre_depth = pre_depth.saturating_sub(1);
        }
        if let Some(pos) = stack.iter().rposition(|open| open.tag == tag) {
            let open = stack.remove(pos);
            close_span(open, text.len(), spans);
        }
        if is_block_tag(&tag) {
            ensure_line_break(text);
        }
        return;
    }

    if tag == "br" {
        text.push('\n');
        return;
    }
    if tag == "li" {
        ensure_line_break(text);
        text.push_str("• ");
    } else if is_block_tag(&tag) {
        ensure_line_break(text);
    }

    if self_closing {
        return;
    }

    let kind = style_for_tag(
        &tag,
        attrs,
        if *pre_depth > 0 {
            PreState::Inside
        } else {
            PreState::Outside
        },
    );
    if tag == "pre" {
        *pre_depth = pre_depth.saturating_add(1);
    }
    if kind.is_some() || tag == "pre" {
        stack.push(OpenSpan {
            tag,
            start: text.len(),
            kind,
        });
    }
}

fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "section"
            | "article"
            | "blockquote"
            | "pre"
            | "ul"
            | "ol"
            | "li"
            | "tr"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreState {
    Inside,
    Outside,
}

fn style_for_tag(tag: &str, attrs: &str, pre_state: PreState) -> Option<TextStyleKind> {
    match tag {
        "b" | "strong" => Some(TextStyleKind::Bold),
        "i" | "em" => Some(TextStyleKind::Italic),
        "u" | "ins" => Some(TextStyleKind::Underline),
        "s" | "strike" | "del" => Some(TextStyleKind::Strike),
        "code" | "kbd" | "tt" if pre_state == PreState::Outside => Some(TextStyleKind::Code),
        "pre" => Some(TextStyleKind::Pre {
            language: String::new(),
        }),
        "blockquote" if has_expandable_attr(attrs) => Some(TextStyleKind::ExpandableBlockquote),
        "blockquote" => Some(TextStyleKind::Blockquote),
        "a" => extract_attr(attrs, "href")
            .filter(|url| {
                url.starts_with("http://")
                    || url.starts_with("https://")
                    || url.starts_with("mailto:")
                    || url.starts_with("tg://")
            })
            .map(TextStyleKind::Link),
        "span" => style_from_inline_css(attrs),
        _ => None,
    }
}

// HTML boolean attributes may be bare or have a value. Skip quoted
// attribute values so a title containing "expandable" does not opt in.
fn has_expandable_attr(mut attrs: &str) -> bool {
    while !attrs.is_empty() {
        let end = attrs
            .find(|c: char| c.is_ascii_whitespace() || c == '=')
            .unwrap_or(attrs.len());
        if attrs[..end].eq_ignore_ascii_case("expandable") {
            return true;
        }
        attrs = attrs[end..].trim_start();
        if let Some(rest) = attrs.strip_prefix('=') {
            let value = rest.trim_start();
            attrs = match value.as_bytes().first() {
                Some(b'\'' | b'"') => value[1..]
                    .split_once(char::from(value.as_bytes()[0]))
                    .map_or("", |(_, rest)| rest),
                _ => value
                    .split_once(char::is_whitespace)
                    .map_or("", |(_, rest)| rest),
            }
            .trim_start();
        }
    }
    false
}

fn style_from_inline_css(attrs: &str) -> Option<TextStyleKind> {
    let style = extract_attr(attrs, "style")?;
    let lower = style.to_ascii_lowercase();
    if lower.contains("font-weight:bold")
        || lower.contains("font-weight: bold")
        || lower.contains("font-weight:700")
        || lower.contains("font-weight: 700")
    {
        return Some(TextStyleKind::Bold);
    }
    if lower.contains("font-style:italic") || lower.contains("font-style: italic") {
        return Some(TextStyleKind::Italic);
    }
    if lower.contains("text-decoration:underline") || lower.contains("text-decoration: underline") {
        return Some(TextStyleKind::Underline);
    }
    if lower.contains("line-through") {
        return Some(TextStyleKind::Strike);
    }
    None
}

fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let needle = format!("{name}=");
    let pos = lower.find(&needle)?;
    let rest = attrs[pos + needle.len()..].trim_start();
    let value = if let Some(after) = rest.strip_prefix('"') {
        after.split('"').next()?
    } else if let Some(after) = rest.strip_prefix('\'') {
        after.split('\'').next()?
    } else {
        rest.split_whitespace().next()?
    };
    let decoded = decode_html_entities(value.trim());
    (!decoded.is_empty()).then_some(decoded)
}

fn close_span(open: OpenSpan, end: usize, spans: &mut Vec<TextSpan>) {
    if let Some(kind) = open.kind
        && open.start < end
    {
        spans.push(TextSpan {
            start: open.start,
            end,
            kind,
        });
    }
}

fn ensure_line_break(text: &mut String) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
}

fn push_collapsed_text(text: &mut String, chunk: &str) {
    let mut prev_space = text.ends_with([' ', '\n', '\t']);
    for ch in chunk.chars() {
        if ch.is_whitespace() && ch != '\u{00A0}' {
            if !prev_space && !text.is_empty() {
                text.push(' ');
                prev_space = true;
            }
        } else {
            let mapped = if ch == '\u{00A0}' { ' ' } else { ch };
            text.push(mapped);
            prev_space = false;
        }
    }
}

fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';')
            && semi <= 12
            && let Some(decoded) = decode_named_or_numeric(&after[..semi])
        {
            out.push_str(&decoded);
            rest = &after[semi + 1..];
            continue;
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn decode_named_or_numeric(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_owned()),
        "lt" => Some("<".to_owned()),
        "gt" => Some(">".to_owned()),
        "quot" => Some("\"".to_owned()),
        "apos" | "#39" => Some("'".to_owned()),
        "nbsp" => Some(" ".to_owned()),
        _ if entity.starts_with('#') => {
            let body = &entity[1..];
            let code = if let Some(hex) = body.strip_prefix(['x', 'X']) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                body.parse::<u32>().ok()?
            };
            char::from_u32(code).map(|ch| ch.to_string())
        }
        _ => None,
    }
}

fn trim_rich_text(text: String, spans: Vec<TextSpan>) -> RichText {
    let trimmed_start = text.trim_start();
    let lead = text.len() - trimmed_start.len();
    let trimmed = trimmed_start.trim_end();
    let max_len = trimmed.len();
    let mut adjusted = Vec::with_capacity(spans.len());
    for span in spans {
        let start = span.start.saturating_sub(lead).min(max_len);
        let end = span.end.saturating_sub(lead).min(max_len);
        if start < end && trimmed.is_char_boundary(start) && trimmed.is_char_boundary(end) {
            adjusted.push(TextSpan {
                start,
                end,
                kind: span.kind,
            });
        }
    }
    RichText {
        text: trimmed.to_owned(),
        entities: adjusted,
    }
}

/// Shifts [`TextSpan`] byte offsets by `byte_offset` and clamps them to `max_len`.
#[must_use]
pub fn rebase_spans(spans: &[TextSpan], byte_offset: usize, max_len: usize) -> Vec<TextSpan> {
    spans
        .iter()
        .filter_map(|span| {
            let start = span.start.checked_add(byte_offset)?.min(max_len);
            let end = span.end.checked_add(byte_offset)?.min(max_len);
            (start < end).then(|| TextSpan {
                start,
                end,
                kind: span.kind.clone(),
            })
        })
        .collect()
}

/// Converts UTF-8 byte-offset [`TextSpan`]s into Telegram UTF-16 [`enums::MessageEntity`] values.
#[must_use]
pub fn encode_entities(text: &str, spans: &[TextSpan]) -> Vec<enums::MessageEntity> {
    encode_entities_with_users(text, spans, |_| None)
}

// The TL message writer and in-call JSON use the same UTF-16 offsets.
pub(crate) fn entity_ranges<'a>(
    text: &'a str,
    spans: &'a [TextSpan],
) -> impl Iterator<Item = (&'a TextSpan, i32, i32)> {
    let mut byte_to_utf16 = vec![0usize; text.len() + 1];
    let mut units = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        let next_units = units + ch.len_utf16();
        let end = byte_idx + ch.len_utf8();
        for slot in &mut byte_to_utf16[byte_idx..end] {
            *slot = units;
        }
        units = next_units;
    }
    byte_to_utf16[text.len()] = units;

    spans.iter().filter_map(move |span| {
        if span.start >= span.end || text.get(span.start..span.end).is_none() {
            return None;
        }
        let start = byte_to_utf16[span.start];
        let end = byte_to_utf16[span.end];
        Some((
            span,
            i32::try_from(start).ok()?,
            i32::try_from(end - start).ok()?,
        ))
    })
}

/// Converts UTF-8 byte-offset [`TextSpan`]s into Telegram UTF-16 [`enums::MessageEntity`] values,
/// resolving peer-backed [`TextStyleKind::MentionName`] user IDs via `resolve_user`.
#[must_use]
pub fn encode_entities_with_users(
    text: &str,
    spans: &[TextSpan],
    resolve_user: impl Fn(i64) -> Option<enums::InputUser>,
) -> Vec<enums::MessageEntity> {
    if spans.is_empty() || text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(spans.len());
    for (span, offset, length) in entity_ranges(text, spans) {
        let entity = match &span.kind {
            TextStyleKind::Bold => {
                enums::MessageEntity::Bold(types::MessageEntityBold { offset, length })
            }
            TextStyleKind::Italic => {
                enums::MessageEntity::Italic(types::MessageEntityItalic { offset, length })
            }
            TextStyleKind::Underline => {
                enums::MessageEntity::Underline(types::MessageEntityUnderline { offset, length })
            }
            TextStyleKind::Strike => {
                enums::MessageEntity::Strike(types::MessageEntityStrike { offset, length })
            }
            TextStyleKind::Code => {
                enums::MessageEntity::Code(types::MessageEntityCode { offset, length })
            }
            TextStyleKind::Pre { language } => enums::MessageEntity::Pre(types::MessageEntityPre {
                offset,
                length,
                language: language.clone(),
            }),
            TextStyleKind::Spoiler => {
                enums::MessageEntity::Spoiler(types::MessageEntitySpoiler { offset, length })
            }
            TextStyleKind::Link(url) => {
                enums::MessageEntity::TextUrl(types::MessageEntityTextUrl {
                    offset,
                    length,
                    url: url.clone(),
                })
            }
            TextStyleKind::Blockquote | TextStyleKind::ExpandableBlockquote => {
                enums::MessageEntity::Blockquote(types::MessageEntityBlockquote {
                    collapsed: matches!(span.kind, TextStyleKind::ExpandableBlockquote),
                    offset,
                    length,
                })
            }
            TextStyleKind::MentionName(uid) => {
                let Some(user_id) = resolve_user(*uid) else {
                    continue;
                };
                enums::MessageEntity::InputMessageEntityMentionName(
                    types::InputMessageEntityMentionName {
                        offset,
                        length,
                        user_id,
                    },
                )
            }
            TextStyleKind::FormattedDate { date, format } => {
                enums::MessageEntity::FormattedDate(types::MessageEntityFormattedDate {
                    relative: format.relative,
                    short_time: format.short_time,
                    long_time: format.long_time,
                    short_date: format.short_date,
                    long_date: format.long_date,
                    day_of_week: format.day_of_week,
                    offset,
                    length,
                    date: *date,
                })
            }
            TextStyleKind::CustomEmoji { document_id } => {
                enums::MessageEntity::CustomEmoji(types::MessageEntityCustomEmoji {
                    offset,
                    length,
                    document_id: *document_id,
                })
            }
            TextStyleKind::Mention | TextStyleKind::Hashtag | TextStyleKind::Cashtag => continue,
        };
        out.push(entity);
    }
    out
}

/// Parses Telegram-flavored Markdown (`**bold**`, `__italic__`, `<u>underline</u>`, `~~strike~~`, `` `code` ``,
/// fenced ```` ```lang ```` blocks, `||spoiler||`, and `[label](url)`) into plain text and
/// UTF-8 byte-offset [`TextSpan`]s.
///
/// Unclosed delimiters are preserved verbatim so everyday prose is never corrupted.
#[must_use]
pub fn parse_markdown(input: &str) -> RichText {
    parse_editor(input, ComposeSyntax::Message)
}

/// Parses the in-call composer without interpreting code or link destinations.
#[must_use]
pub fn parse_conference_text(input: &str) -> RichText {
    parse_editor(input.trim(), ComposeSyntax::Conference)
}

fn parse_editor(input: &str, syntax: ComposeSyntax) -> RichText {
    if !input.contains(['*', '_', '~', '|', '`', '[', '<']) {
        return RichText {
            text: input.to_owned(),
            entities: Vec::new(),
        };
    }
    let mut text = String::with_capacity(input.len());
    let mut spans = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        // 1. Fenced code block: ```lang\n...\n```
        if syntax == ComposeSyntax::Message
            && input[i..].starts_with("```")
            && let Some(rel_close) = input[i + 3..].find("```")
        {
            let inner = &input[i + 3..i + 3 + rel_close];
            let (language, body) = if let Some(nl) = inner.find('\n') {
                let first_line = inner[..nl].trim();
                let is_lang = !first_line.is_empty()
                    && first_line.len() <= 24
                    && first_line.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'#')
                    });
                if is_lang {
                    (
                        first_line.to_owned(),
                        inner[nl + 1..].trim_end_matches('\n'),
                    )
                } else {
                    (String::new(), inner.trim_matches('\n'))
                }
            } else {
                (String::new(), inner)
            };
            if !body.is_empty() {
                let start = text.len();
                text.push_str(body);
                let end = text.len();
                spans.push(TextSpan {
                    start,
                    end,
                    kind: TextStyleKind::Pre { language },
                });
                i += 3 + rel_close + 3;
                continue;
            }
        }

        // 2. Inline code: `...` (single line)
        if syntax == ComposeSyntax::Message
            && bytes[i] == b'`'
            && let Some(rel_close) = input[i + 1..].find('`')
        {
            let inner = &input[i + 1..i + 1 + rel_close];
            if !inner.is_empty() && !inner.contains('\n') {
                let start = text.len();
                text.push_str(inner);
                let end = text.len();
                spans.push(TextSpan {
                    start,
                    end,
                    kind: TextStyleKind::Code,
                });
                i += 1 + rel_close + 1;
                continue;
            }
        }

        // 3. Inline link or peer-backed mention: [label](url) / [Name](tg://user?id=123)
        if syntax == ComposeSyntax::Message
            && bytes[i] == b'['
            && let Some((label, url, consumed)) = parse_markdown_link(&input[i..])
        {
            let kind = if let Some(uid) = crate::parse_user_mention_url(url) {
                TextStyleKind::MentionName(uid)
            } else if let Some((date, format)) = crate::parse_formatted_date_url(url) {
                TextStyleKind::FormattedDate { date, format }
            } else {
                TextStyleKind::Link(url.to_owned())
            };
            append_inline(&mut text, &mut spans, label, kind, syntax);
            i += consumed;
            continue;
        }

        if let Some(style) = InlineFormat::paired(&input[i..]) {
            let (open, close) = style.markers();
            let start = i + open.len();
            if let Some(rel_close) = find_closing_delimiter(&input[start..], close) {
                let inner = &input[start..start + rel_close];
                if !inner.is_empty()
                    && !inner.starts_with(char::is_whitespace)
                    && !inner.ends_with(char::is_whitespace)
                {
                    append_inline(&mut text, &mut spans, inner, style.kind(), syntax);
                    i = start + rel_close + close.len();
                    continue;
                }
            }
        }

        let Some(ch) = input[i..].chars().next() else {
            break;
        };
        text.push(ch);
        i += ch.len_utf8();
    }

    RichText {
        text,
        entities: spans,
    }
}

fn append_inline(
    text: &mut String,
    spans: &mut Vec<TextSpan>,
    inner: &str,
    kind: TextStyleKind,
    syntax: ComposeSyntax,
) {
    let start = text.len();
    let nested = parse_editor(inner, syntax);
    text.push_str(&nested.text);
    spans.push(TextSpan {
        start,
        end: text.len(),
        kind,
    });
    for mut child in nested.entities {
        child.start += start;
        child.end += start;
        spans.push(child);
    }
}

fn find_closing_delimiter(rest: &str, delim: &str) -> Option<usize> {
    let mut offset = 0usize;
    while let Some(pos) = rest[offset..].find(delim) {
        let abs = offset + pos;
        if abs > 0 {
            return Some(abs);
        }
        offset = abs + delim.len();
    }
    None
}

fn parse_markdown_link(rest: &str) -> Option<(&str, &str, usize)> {
    let close_bracket = rest[1..].find(']')? + 1;
    let label = &rest[1..close_bracket];
    if label.is_empty() || label.contains('\n') || label.contains('[') {
        return None;
    }
    let after_bracket = &rest[close_bracket + 1..];
    if !after_bracket.starts_with('(') {
        return None;
    }
    let close_paren = after_bracket[1..].find(')')? + 1;
    let url = after_bracket[1..close_paren].trim();
    let valid_scheme = url.starts_with("https://")
        || url.starts_with("http://")
        || url.starts_with("tg://")
        || url.starts_with("mailto:");
    if !valid_scheme || url.contains(char::is_whitespace) {
        return None;
    }
    let consumed = close_bracket + 1 + close_paren + 1;
    Some((label, url, consumed))
}

impl RichText {
    /// Carry block quotation boundaries through a plain text edit. The editor
    /// supplies a replacement string without the original Telegram entities.
    pub fn preserve_quotes(&mut self, original: &str, entities: &[TextSpan]) {
        self.retain_spans(original, entities, |span| {
            matches!(
                span.kind,
                TextStyleKind::Blockquote | TextStyleKind::ExpandableBlockquote
            )
        });
    }

    /// Keep the targets of unmodified labels across an edit.
    pub fn preserve_links(&mut self, original: &str, entities: &[TextSpan]) {
        self.retain_spans(original, entities, |span| {
            matches!(span.kind, TextStyleKind::Link(_))
        });
    }

    /// Carry untouched [`TextStyleKind::FormattedDate`] entities through a plain-text edit.
    pub fn preserve_dates(&mut self, original: &str, entities: &[TextSpan]) {
        self.retain_spans(original, entities, |span| {
            matches!(span.kind, TextStyleKind::FormattedDate { .. })
        });
    }

    /// Keep a custom emoji document only while its original text remains intact.
    pub fn preserve_custom_emoji(&mut self, original: &str, entities: &[TextSpan]) {
        self.retain_spans(original, entities, |span| {
            matches!(span.kind, TextStyleKind::CustomEmoji { .. })
        });
    }

    fn retain_spans(
        &mut self,
        original: &str,
        entities: &[TextSpan],
        matches_kind: fn(&TextSpan) -> bool,
    ) {
        if !entities.iter().any(matches_kind) {
            return;
        }
        for span in edited_spans(original, &self.text, entities).filter(matches_kind) {
            if !self
                .entities
                .iter()
                .any(|s| matches_kind(s) && s.start < span.end && span.start < s.end)
            {
                self.entities.push(span);
            }
        }
        self.entities
            .sort_by_key(|span| (span.start, std::cmp::Reverse(span.end)));
    }

    /// Carry untouched peer-backed mention entities through a plain-text edit when the editor
    /// does not re-emit Markdown `[Name](tg://user?id=...)` tokens.
    pub fn preserve_mentions(&mut self, original: &str, entities: &[TextSpan]) {
        let is_mention = |span: &TextSpan| matches!(span.kind, TextStyleKind::MentionName(_));
        if !entities.iter().any(is_mention) {
            return;
        }
        let prefix = original
            .chars()
            .zip(self.text.chars())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        let suffix = original[prefix..]
            .chars()
            .rev()
            .zip(self.text[prefix..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        let before = original.len() - suffix;
        let after = self.text.len() - suffix;
        for span in entities.iter().filter(|s| is_mention(s)) {
            let Some(orig_slice) = original.get(span.start..span.end) else {
                continue;
            };
            let shifted = if span.end <= prefix {
                Some((span.start, span.end))
            } else if span.start >= before {
                Some((after + (span.start - before), after + (span.end - before)))
            } else {
                // If both surrounding sides changed, match a unique unchanged occurrence of the name.
                let mut matches = self.text.match_indices(orig_slice);
                match (matches.next(), matches.next()) {
                    (Some((pos, _)), None) => Some((pos, pos + orig_slice.len())),
                    _ => None,
                }
            };
            let Some((start, end)) = shifted else {
                continue;
            };
            if self.text.get(start..end) == Some(orig_slice)
                && !self
                    .entities
                    .iter()
                    .any(|s| is_mention(s) && s.start < end && start < s.end)
            {
                self.entities.push(TextSpan {
                    start,
                    end,
                    kind: span.kind.clone(),
                });
            }
        }
        self.entities
            .sort_by_key(|span| (span.start, std::cmp::Reverse(span.end)));
    }
}

/// Remaps spans around one plain text replacement on Unicode scalar boundaries.
pub(crate) fn edited_spans<'a>(
    original: &'a str,
    replacement: &'a str,
    entities: &'a [TextSpan],
) -> impl Iterator<Item = TextSpan> + 'a {
    // The unchanged prefix and suffix delimit the replacement in each
    // string. Count full scalars to avoid splitting a UTF-8 code point.
    let prefix = original
        .chars()
        .zip(replacement.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = original[prefix..]
        .chars()
        .rev()
        .zip(replacement[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let before = original.len() - suffix;
    let after = replacement.len() - suffix;
    entities.iter().filter_map(move |span| {
        original.get(span.start..span.end)?;
        let (start, end) = if span.end <= prefix {
            (span.start, span.end)
        } else if span.start >= before {
            (after + (span.start - before), after + (span.end - before))
        } else if matches!(
            span.kind,
            TextStyleKind::Link(_) | TextStyleKind::CustomEmoji { .. }
        ) {
            // Changed text loses its original URL or emoji document.
            return None;
        } else if span.start <= prefix && span.end >= before {
            (span.start, after + (span.end - before))
        } else {
            // Edits crossing a boundary do not turn unrelated prose into a quote.
            return None;
        };
        (start < end).then(|| TextSpan {
            start,
            end,
            kind: span.kind.clone(),
        })
    })
}

/// Reconstructs CranGram Markdown source from plain text and decoded [`TextSpan`] entities (`M04`).
///
/// Preserves inline bold, italic, strike, spoiler, code, fenced code blocks, labeled links,
/// peer-backed user mentions, and formatted dates so synced cloud drafts round-trip faithfully.
#[must_use]
pub fn format_entities_as_markdown(text: &str, entities: &[TextSpan]) -> String {
    let mut valid: Vec<&TextSpan> = entities
        .iter()
        .filter(|span| {
            span.start < span.end
                && span.end <= text.len()
                && text.is_char_boundary(span.start)
                && text.is_char_boundary(span.end)
                && is_markdown_reconstructable(&span.kind, &text[span.start..span.end])
        })
        .collect();
    if valid.is_empty() {
        return text.to_owned();
    }
    valid.sort_by_key(|span| (span.start, std::cmp::Reverse(span.end)));
    markdown_range(text, &valid, 0..text.len(), &mut Vec::new())
}

// A Telegram span can contain several styles, even on exactly the same range.
// Only paired styles and link labels can nest. A repeated opener cannot be
// parsed inside itself, which also bounds recursion for duplicate entities.
fn markdown_range(
    text: &str,
    spans: &[&TextSpan],
    range: std::ops::Range<usize>,
    parents: &mut Vec<&'static str>,
) -> String {
    let mut out = String::with_capacity(range.len());
    let mut cursor = range.start;
    for (index, span) in spans.iter().enumerate() {
        if span.start < cursor || span.end > range.end {
            continue;
        }
        let wrapper = match span.kind {
            TextStyleKind::Link(_)
            | TextStyleKind::MentionName(_)
            | TextStyleKind::FormattedDate { .. } => Some("["),
            TextStyleKind::Code | TextStyleKind::Pre { .. } => None,
            _ => InlineFormat::of(&span.kind).map(|style| style.markers().0),
        };
        if wrapper.is_some_and(|marker| parents.contains(&marker)) {
            continue;
        }
        out.push_str(&text[cursor..span.start]);
        let rest = &spans[index + 1..];
        let children = &rest[..rest.partition_point(|next| next.start < span.end)];
        let nested;
        let inner = if let Some(marker) = wrapper
            && !children.is_empty()
        {
            parents.push(marker);
            nested = markdown_range(text, children, span.start..span.end, parents);
            parents.pop();
            nested.as_str()
        } else {
            &text[span.start..span.end]
        };
        push_markdown_span(&mut out, inner, &span.kind);
        cursor = span.end;
    }
    out.push_str(&text[cursor..range.end]);
    out
}

fn is_markdown_reconstructable(kind: &TextStyleKind, inner: &str) -> bool {
    match kind {
        TextStyleKind::Spoiler => !inner.trim().is_empty(),
        TextStyleKind::Bold
        | TextStyleKind::Italic
        | TextStyleKind::Underline
        | TextStyleKind::Strike => {
            !inner.is_empty()
                && !inner.starts_with(char::is_whitespace)
                && !inner.ends_with(char::is_whitespace)
        }
        TextStyleKind::Code => !inner.is_empty() && !inner.contains('\n') && !inner.contains('`'),
        TextStyleKind::Pre { .. } => !inner.is_empty() && !inner.contains("```"),
        TextStyleKind::Link(url) => !url.is_empty() && url != inner,
        TextStyleKind::MentionName(uid) => *uid > 0,
        TextStyleKind::FormattedDate { date, .. } => *date > 0,
        TextStyleKind::Mention
        | TextStyleKind::Hashtag
        | TextStyleKind::Cashtag
        | TextStyleKind::Blockquote
        | TextStyleKind::ExpandableBlockquote
        | TextStyleKind::CustomEmoji { .. } => false,
    }
}

fn push_markdown_span(out: &mut String, inner: &str, kind: &TextStyleKind) {
    if let Some(style) = InlineFormat::of(kind) {
        let (open, close) = style.markers();
        // Spaces around spoilers belong outside the markers in editable text.
        let (start, end) = if style == InlineFormat::Spoiler {
            (
                inner.len() - inner.trim_start().len(),
                inner.trim_end().len(),
            )
        } else {
            (0, inner.len())
        };
        out.push_str(&inner[..start]);
        out.push_str(open);
        out.push_str(&inner[start..end]);
        out.push_str(close);
        out.push_str(&inner[end..]);
        return;
    }
    match kind {
        TextStyleKind::Pre { language } => {
            out.push_str("```");
            out.push_str(language);
            out.push('\n');
            out.push_str(inner);
            out.push_str("\n```");
        }
        TextStyleKind::Link(url) => {
            out.push('[');
            out.push_str(inner);
            out.push_str("](");
            out.push_str(url);
            out.push(')');
        }
        TextStyleKind::MentionName(uid) => {
            out.push_str(&crate::format_mention_markdown(inner, *uid));
        }
        TextStyleKind::FormattedDate { date, format } => {
            let mut flags = Vec::new();
            if format.relative {
                flags.push("relative");
            }
            if format.short_time {
                flags.push("short_time");
            }
            if format.long_time {
                flags.push("long_time");
            }
            if format.short_date {
                flags.push("short_date");
            }
            if format.long_date {
                flags.push("long_date");
            }
            if format.day_of_week {
                flags.push("day_of_week");
            }
            out.push('[');
            out.push_str(inner);
            out.push_str("](tg://date?unix=");
            out.push_str(&date.to_string());
            if !flags.is_empty() {
                out.push_str("&flags=");
                out.push_str(&flags.join(","));
            }
            out.push(')');
        }
        _ => out.push_str(inner),
    }
}
