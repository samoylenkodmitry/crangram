// Pure-Rust Markdown block/inline parser and Liquid Glass formatted document reader
// for downloaded `.md` / `.markdown` attachments (`README.md:722`).

use std::sync::Arc;

use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Point, Row,
        RowSpec, ScrollState, SpanStyle, Text, TextWithOptions, VerticalAlignment, composable, key,
        local_uri_handler, remember, rememberKeyed, rememberMutableStateOf,
    },
    text::{AnnotatedString, FontFamily, FontStyle, FontWeight, TextDecoration},
    widgets::{DialogSpec, FlowRow, FlowSpec},
};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    theme::{CrangramPalette, mono_style, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, PillButton, glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum InlineSpan {
    Plain(String),
    Bold(String),
    Italic(String),
    Code(String),
    Link { label: String, url: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MarkdownBlock {
    Heading {
        level: u8,
        spans: Vec<InlineSpan>,
    },
    Paragraph(Vec<InlineSpan>),
    BulletItem(Vec<InlineSpan>),
    OrderedItem {
        marker: String,
        spans: Vec<InlineSpan>,
    },
    Quote(Vec<InlineSpan>),
    CodeBlock {
        lang: String,
        code: String,
    },
    Rule,
}

pub(crate) fn is_markdown_document(file_name: &str, mime_type: &str) -> bool {
    let lower_name = file_name.trim().to_ascii_lowercase();
    let lower_mime = mime_type.trim().to_ascii_lowercase();
    lower_name.ends_with(".md")
        || lower_name.ends_with(".markdown")
        || lower_name.ends_with(".mdown")
        || lower_name.ends_with(".mkd")
        || lower_mime.contains("text/markdown")
        || lower_mime.contains("text/x-markdown")
}

fn parse_markdown_document(source: &str) -> Arc<[MarkdownBlock]> {
    let mut blocks = Vec::new();
    let mut lines = source.lines().peekable();
    let mut paragraph_buf = String::new();

    let flush_paragraph = |buf: &mut String, out: &mut Vec<MarkdownBlock>| {
        let trimmed = buf.trim();
        if !trimmed.is_empty() {
            out.push(MarkdownBlock::Paragraph(parse_inline(trimmed)));
        }
        buf.clear();
    };

    while let Some(raw_line) = lines.next() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            continue;
        }
        if let Some(fence_rest) = trimmed.strip_prefix("```") {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            let lang = fence_rest.trim().to_owned();
            let mut code_lines = Vec::new();
            for next_line in lines.by_ref() {
                if next_line.trim().starts_with("```") {
                    break;
                }
                code_lines.push(next_line);
            }
            blocks.push(MarkdownBlock::CodeBlock {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }
        if is_horizontal_rule(trimmed) {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::Rule);
            continue;
        }
        if let Some((level, text)) = parse_heading_line(trimmed) {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::Heading {
                level,
                spans: parse_inline(text),
            });
            continue;
        }
        if let Some(quoted) = trimmed
            .strip_prefix("> ")
            .or_else(|| (trimmed == ">").then_some(""))
        {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::Quote(parse_inline(quoted.trim())));
            continue;
        }
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::BulletItem(parse_inline(item.trim())));
            continue;
        }
        if let Some((marker, item)) = parse_ordered_item(trimmed) {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::OrderedItem {
                marker,
                spans: parse_inline(item),
            });
            continue;
        }
        if !paragraph_buf.is_empty() {
            paragraph_buf.push(' ');
        }
        paragraph_buf.push_str(trimmed);
    }
    flush_paragraph(&mut paragraph_buf, &mut blocks);
    Arc::from(blocks)
}

fn is_horizontal_rule(line: &str) -> bool {
    let chars: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    chars.len() >= 3 && matches!(chars[0], '-' | '*' | '_') && chars.iter().all(|&c| c == chars[0])
}

fn parse_heading_line(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line.get(hashes..)?.strip_prefix(' ')?.trim();
    if rest.is_empty() {
        return None;
    }
    Some((hashes as u8, rest.trim_end_matches('#').trim()))
}

fn parse_ordered_item(line: &str) -> Option<(String, &str)> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 4 {
        return None;
    }
    let rest = line.get(digits..)?.strip_prefix(". ")?.trim();
    if rest.is_empty() {
        return None;
    }
    Some((format!("{}.", &line[..digits]), rest))
}

fn parse_inline(input: &str) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = input;

    let flush_plain = |buf: &mut String, spans: &mut Vec<InlineSpan>| {
        if !buf.is_empty() {
            spans.push(InlineSpan::Plain(std::mem::take(buf)));
        }
    };

    while !rest.is_empty() {
        if let Some(after_tick) = rest.strip_prefix('`')
            && let Some(end) = after_tick.find('`')
            && end > 0
        {
            flush_plain(&mut plain, &mut out);
            out.push(InlineSpan::Code(after_tick[..end].to_owned()));
            rest = &after_tick[end + 1..];
            continue;
        }
        if let Some((label, url, consumed)) = parse_markdown_link(rest) {
            flush_plain(&mut plain, &mut out);
            out.push(InlineSpan::Link {
                label: label.to_owned(),
                url: url.to_owned(),
            });
            rest = &rest[consumed..];
            continue;
        }
        if let Some(after_bold) = rest.strip_prefix("**").or_else(|| rest.strip_prefix("__")) {
            let delim = &rest[..2];
            if let Some(end) = after_bold.find(delim)
                && end > 0
            {
                flush_plain(&mut plain, &mut out);
                out.push(InlineSpan::Bold(after_bold[..end].to_owned()));
                rest = &after_bold[end + 2..];
                continue;
            }
        }
        if let Some(after_em) = rest.strip_prefix('*').or_else(|| rest.strip_prefix('_')) {
            let delim = rest.as_bytes()[0] as char;
            if let Some(end) = after_em.find(delim)
                && end > 0
            {
                flush_plain(&mut plain, &mut out);
                out.push(InlineSpan::Italic(after_em[..end].to_owned()));
                rest = &after_em[end + 1..];
                continue;
            }
        }
        let mut chars = rest.chars();
        if let Some(ch) = chars.next() {
            plain.push(ch);
            rest = chars.as_str();
        }
    }
    flush_plain(&mut plain, &mut out);
    out
}

fn parse_markdown_link(input: &str) -> Option<(&str, &str, usize)> {
    let after_open = input.strip_prefix('[')?;
    let label_end = after_open.find("](")?;
    let label = &after_open[..label_end];
    if label.is_empty() {
        return None;
    }
    let url_start = 1 + label_end + 2;
    let url_slice = input.get(url_start..)?;
    let url_end = url_slice.find(')')?;
    let url = url_slice[..url_end].trim();
    if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with("tg://")) {
        return None;
    }
    Some((label, url, url_start + url_end + 1))
}

fn spans_to_annotated(
    spans: &[InlineSpan],
    palette: CrangramPalette,
    base_weight: FontWeight,
) -> AnnotatedString {
    let mut text = String::new();
    let mut styles = Vec::new();
    for span in spans {
        let start = text.len();
        match span {
            InlineSpan::Plain(s) => {
                text.push_str(s);
            }
            InlineSpan::Bold(s) => {
                text.push_str(s);
                styles.push((
                    start..text.len(),
                    SpanStyle {
                        font_weight: Some(FontWeight::BOLD),
                        ..SpanStyle::default()
                    },
                ));
            }
            InlineSpan::Italic(s) => {
                text.push_str(s);
                styles.push((
                    start..text.len(),
                    SpanStyle {
                        font_style: Some(FontStyle::Italic),
                        font_weight: Some(base_weight),
                        ..SpanStyle::default()
                    },
                ));
            }
            InlineSpan::Code(s) => {
                text.push_str(s);
                styles.push((
                    start..text.len(),
                    SpanStyle {
                        font_family: Some(FontFamily::Monospace),
                        background: Some(palette.code_bg),
                        color: Some(palette.accent_text),
                        ..SpanStyle::default()
                    },
                ));
            }
            InlineSpan::Link { label, .. } => {
                text.push_str(label);
                styles.push((
                    start..text.len(),
                    SpanStyle {
                        color: Some(palette.accent_text),
                        text_decoration: Some(TextDecoration::UNDERLINE),
                        font_weight: Some(FontWeight::MEDIUM),
                        ..SpanStyle::default()
                    },
                ));
            }
        }
    }
    let mut builder = AnnotatedString::builder().append(&text);
    for (range, style) in styles {
        builder = builder.add_style(style, range);
    }
    builder.to_annotated_string()
}

fn collect_links(spans: &[InlineSpan]) -> Vec<(String, String)> {
    spans
        .iter()
        .filter_map(|span| match span {
            InlineSpan::Link { label, url } => Some((label.clone(), url.clone())),
            _ => None,
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReaderAccess {
    View,
    Copy,
}

#[composable]
pub(crate) fn MarkdownReaderDialog(
    file_name: String,
    content: String,
    access: ReaderAccess,
    palette: CrangramPalette,
    on_dismiss: Callback,
) {
    let blocks = rememberKeyed(content, |src| parse_markdown_document(src));
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let dismiss_bg = on_dismiss.clone();

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_bg.call(),
        move || {
            let file_name = file_name.clone();
            let blocks = Arc::clone(&blocks);
            let close = on_dismiss.clone();
            Box(
                glass_modal_modifier(
                    Modifier::empty()
                        .padding_symmetric(8.0, 0.0)
                        .test_tag("markdown-reader-dialog")
                        .width_in(0.0, 520.0)
                        .height_in(0.0, 660.0),
                    20.0,
                    palette,
                )
                .clip_to_bounds(),
                BoxSpec::new(),
                move || {
                    let file_name = file_name.clone();
                    let blocks = Arc::clone(&blocks);
                    let close_btn = close.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .vertical_scroll(scroll, false)
                            .padding(20.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                        move || {
                            ReaderHeader(&file_name, palette, close_btn.clone());
                            if blocks.is_empty() {
                                Text(
                                    "This Markdown document is empty.",
                                    Modifier::empty().test_tag("markdown-reader-empty"),
                                    text_style(13.5, FontWeight::NORMAL, palette.text_muted),
                                );
                                return;
                            }
                            for (idx, block) in blocks.iter().enumerate() {
                                let block = block.clone();
                                key(idx, move || {
                                    MarkdownBlockView(idx, &block, access, palette);
                                });
                            }
                        },
                    );
                    CrangramVerticalScrollbar(
                        scroll,
                        palette,
                        Modifier::empty().align(Alignment::CENTER_END),
                    );
                },
            );
        },
    );
}

#[composable]
fn ReaderHeader(file_name: &str, palette: CrangramPalette, on_close: Callback) {
    let title = file_name.to_owned();
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let title_row = title.clone();
            let close_btn = on_close.clone();
            Row(
                Modifier::empty().weight(1.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Document, palette.accent_text, 18.0);
                    TextWithOptions(
                        title_row.clone(),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("markdown-reader-title"),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                },
            );
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_primary, 32.0),
                Modifier::empty().test_tag("markdown-reader-close"),
                move || close_btn.call(),
            );
        },
    );
}

#[composable]
fn MarkdownBlockView(
    idx: usize,
    block: &MarkdownBlock,
    access: ReaderAccess,
    palette: CrangramPalette,
) {
    match block {
        MarkdownBlock::Heading { level, spans } => {
            let size = match level {
                1 => 20.0,
                2 => 17.5,
                3 => 15.5,
                _ => 14.0,
            };
            let annotated = spans_to_annotated(spans, palette, FontWeight::BOLD);
            Text(
                annotated,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag(format!("markdown-heading-{idx}")),
                text_style(size, FontWeight::BOLD, palette.text_primary),
            );
            InlineLinksBar(idx, &collect_links(spans), palette);
        }
        MarkdownBlock::Paragraph(spans) => {
            let annotated = spans_to_annotated(spans, palette, FontWeight::NORMAL);
            Text(
                annotated,
                Modifier::empty().fill_max_width(),
                text_style(14.0, FontWeight::NORMAL, palette.text_primary),
            );
            InlineLinksBar(idx, &collect_links(spans), palette);
        }
        MarkdownBlock::BulletItem(spans) => {
            let annotated = spans_to_annotated(spans, palette, FontWeight::NORMAL);
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .padding_each(6.0, 0.0, 0.0, 0.0),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    Text(
                        "•",
                        Modifier::empty(),
                        text_style(14.0, FontWeight::BOLD, palette.accent_text),
                    );
                    Text(
                        annotated.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                    );
                },
            );
            InlineLinksBar(idx, &collect_links(spans), palette);
        }
        MarkdownBlock::OrderedItem { marker, spans } => {
            let marker = marker.clone();
            let annotated = spans_to_annotated(spans, palette, FontWeight::NORMAL);
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .padding_each(6.0, 0.0, 0.0, 0.0),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    Text(
                        marker.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                    Text(
                        annotated.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(14.0, FontWeight::NORMAL, palette.text_primary),
                    );
                },
            );
            InlineLinksBar(idx, &collect_links(spans), palette);
        }
        MarkdownBlock::Quote(spans) => {
            let annotated = spans_to_annotated(spans, palette, FontWeight::NORMAL);
            Row(
                Modifier::empty()
                    .fill_max_width()
                    .background(palette.surface)
                    .rounded_corners(10.0)
                    .padding(10.0),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    Box(
                        Modifier::empty()
                            .width(3.0)
                            .height(20.0)
                            .background(palette.accent)
                            .rounded_corners(2.0),
                        BoxSpec::new(),
                        || {},
                    );
                    Text(
                        annotated.clone(),
                        Modifier::empty().weight(1.0),
                        text_style(13.5, FontWeight::NORMAL, palette.text_secondary),
                    );
                },
            );
            InlineLinksBar(idx, &collect_links(spans), palette);
        }
        MarkdownBlock::CodeBlock { lang, code } => {
            MarkdownCodeCard(idx, lang, code, access, palette);
        }
        MarkdownBlock::Rule => {
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .height(1.0)
                    .background(palette.divider),
                BoxSpec::new(),
                || {},
            );
        }
    }
}

#[composable]
fn MarkdownCodeCard(
    idx: usize,
    lang: &str,
    code: &str,
    access: ReaderAccess,
    palette: CrangramPalette,
) {
    let label = if lang.is_empty() {
        "code".to_owned()
    } else {
        lang.to_owned()
    };
    let code_owned = code.to_owned();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.code_bg)
            .rounded_corners(12.0)
            .padding(10.0)
            .test_tag(format!("markdown-code-{idx}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let label_row = label.clone();
            let copy_src = (access == ReaderAccess::Copy).then(|| code_owned.clone());
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        label_row.clone(),
                        Modifier::empty(),
                        text_style(11.0, FontWeight::SEMI_BOLD, palette.text_muted),
                    );
                    if let Some(copy_text) = &copy_src {
                        let copied = rememberMutableStateOf(|| false);
                        let text = copy_text.clone();
                        PillButton(
                            if copied.get() { "Copied" } else { "Copy" }.to_owned(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag(format!("markdown-code-copy-{idx}")),
                            move || {
                                clipboard_write_text(&text);
                                copied.set(true);
                            },
                        );
                    }
                },
            );
            Text(
                code_owned.clone(),
                Modifier::empty().fill_max_width(),
                mono_style(12.5, palette.text_primary),
            );
        },
    );
}

#[composable]
fn InlineLinksBar(block_idx: usize, links: &[(String, String)], palette: CrangramPalette) {
    if links.is_empty() {
        return;
    }
    let uri = local_uri_handler().current();
    let items: Vec<(String, String)> = links.to_vec();
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for (link_idx, (label, url)) in items.iter().enumerate() {
                let label = label.clone();
                let url = url.clone();
                let uri_btn = std::rc::Rc::clone(&uri);
                key(link_idx, move || {
                    Box(
                        Modifier::empty()
                            .background(palette.accent_soft)
                            .rounded_corners(10.0)
                            .padding_symmetric(8.0, 4.0)
                            .test_tag(format!("markdown-link-{block_idx}-{link_idx}"))
                            .clickable(move |_: Point| {
                                let _ = uri_btn.open_uri(&url);
                            }),
                        BoxSpec::new(),
                        move || {
                            TextWithOptions(
                                format!("↗ {label}"),
                                Modifier::empty(),
                                text_style(11.5, FontWeight::SEMI_BOLD, palette.accent_text),
                                single_line_options(),
                            );
                        },
                    );
                });
            }
        },
    );
}
