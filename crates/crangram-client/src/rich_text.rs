//! HTML-to-Telegram rich text conversion and UTF-16 entity encoding.

use crangram_tl::api::{enums, types};

use crate::model::{TextSpan, TextStyleKind};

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
    if spans.is_empty() || text.is_empty() {
        return Vec::new();
    }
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

    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        if span.start >= span.end || span.end > text.len() {
            continue;
        }
        let u16_start = byte_to_utf16[span.start];
        let u16_end = byte_to_utf16[span.end];
        if u16_start >= u16_end {
            continue;
        }
        let (Ok(offset), Ok(length)) =
            (i32::try_from(u16_start), i32::try_from(u16_end - u16_start))
        else {
            continue;
        };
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
            TextStyleKind::Blockquote => {
                enums::MessageEntity::Blockquote(types::MessageEntityBlockquote {
                    collapsed: false,
                    offset,
                    length,
                })
            }
            TextStyleKind::Mention | TextStyleKind::Hashtag => continue,
        };
        out.push(entity);
    }
    out
}
