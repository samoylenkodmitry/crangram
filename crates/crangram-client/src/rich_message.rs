// Plain-text, rich-span, and embedded-media extraction from TL `RichMessage` payloads.

use crangram_tl::api::{enums, types};

use crate::{
    model::{FormattedDateFormat, TextSpan, TextStyleKind},
    rich_documents::{EditableMessageButton, format_formatted_date, map_rich_text_button},
};

pub(crate) struct RichMessageExtracted {
    pub(crate) text: String,
    pub(crate) entities: Vec<TextSpan>,
    pub(crate) inline_buttons: Vec<EditableMessageButton>,
    pub(crate) block_count: usize,
}

pub(crate) fn extract_rich_message_text(rich: &types::RichMessage) -> (String, Vec<TextSpan>) {
    let extracted = extract_rich_message_details(rich);
    (extracted.text, extracted.entities)
}

pub(crate) fn extract_rich_message_details(rich: &types::RichMessage) -> RichMessageExtracted {
    let mut text = String::new();
    let mut entities = Vec::new();
    let mut inline_buttons = Vec::new();
    append_blocks(&rich.blocks, &mut text, &mut entities, &mut inline_buttons);
    while text.ends_with('\n') {
        text.pop();
    }
    let len = text.len();
    entities.retain(|span| {
        span.start < span.end
            && span.end <= len
            && text.is_char_boundary(span.start)
            && text.is_char_boundary(span.end)
    });
    RichMessageExtracted {
        text,
        entities,
        inline_buttons,
        block_count: rich.blocks.len(),
    }
}

fn push_paragraph_break(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn append_blocks(
    blocks: &[enums::PageBlock],
    out: &mut String,
    entities: &mut Vec<TextSpan>,
    buttons: &mut Vec<EditableMessageButton>,
) {
    for block in blocks {
        append_block(block, out, entities, buttons);
    }
}

fn append_heading(
    rich: &enums::RichText,
    out: &mut String,
    entities: &mut Vec<TextSpan>,
    buttons: &mut Vec<EditableMessageButton>,
) {
    push_paragraph_break(out);
    let start = out.len();
    append_rich_text(rich, out, entities, buttons);
    if out.len() > start {
        entities.push(TextSpan {
            start,
            end: out.len(),
            kind: TextStyleKind::Bold,
        });
        out.push('\n');
    }
}

fn append_paragraph(
    rich: &enums::RichText,
    out: &mut String,
    entities: &mut Vec<TextSpan>,
    buttons: &mut Vec<EditableMessageButton>,
) {
    push_paragraph_break(out);
    let start = out.len();
    append_rich_text(rich, out, entities, buttons);
    if out.len() > start {
        out.push('\n');
    }
}

fn append_caption(
    caption: &types::PageCaption,
    out: &mut String,
    entities: &mut Vec<TextSpan>,
    buttons: &mut Vec<EditableMessageButton>,
) {
    append_paragraph(&caption.text, out, entities, buttons);
    append_paragraph(&caption.credit, out, entities, buttons);
}

fn append_block(
    block: &enums::PageBlock,
    out: &mut String,
    entities: &mut Vec<TextSpan>,
    buttons: &mut Vec<EditableMessageButton>,
) {
    match block {
        enums::PageBlock::Title(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Subtitle(b) => append_paragraph(&b.text, out, entities, buttons),
        enums::PageBlock::Header(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Subheader(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Kicker(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Heading1(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Heading2(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Heading3(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Heading4(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Heading5(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Heading6(b) => append_heading(&b.text, out, entities, buttons),
        enums::PageBlock::Paragraph(b) => append_paragraph(&b.text, out, entities, buttons),
        enums::PageBlock::Footer(b) => append_paragraph(&b.text, out, entities, buttons),
        enums::PageBlock::AuthorDate(b) => append_paragraph(&b.author, out, entities, buttons),
        enums::PageBlock::Preformatted(b) => {
            push_paragraph_break(out);
            let start = out.len();
            append_rich_text(&b.text, out, entities, buttons);
            if out.len() > start {
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Pre {
                        language: b.language.clone(),
                    },
                });
                out.push('\n');
            }
        }
        enums::PageBlock::Blockquote(b) => {
            push_paragraph_break(out);
            let start = out.len();
            append_rich_text(&b.text, out, entities, buttons);
            if out.len() > start {
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Blockquote,
                });
                out.push('\n');
            }
            append_paragraph(&b.caption, out, entities, buttons);
        }
        enums::PageBlock::Pullquote(b) => {
            push_paragraph_break(out);
            let start = out.len();
            append_rich_text(&b.text, out, entities, buttons);
            if out.len() > start {
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Blockquote,
                });
                out.push('\n');
            }
            append_paragraph(&b.caption, out, entities, buttons);
        }
        enums::PageBlock::List(b) => {
            for item in &b.items {
                push_paragraph_break(out);
                match item {
                    enums::PageListItem::Text(it) => {
                        let bullet = if it.checkbox {
                            if it.checked { "☑ " } else { "☐ " }
                        } else {
                            "• "
                        };
                        out.push_str(bullet);
                        append_rich_text(&it.text, out, entities, buttons);
                        out.push('\n');
                    }
                    enums::PageListItem::Blocks(it) => {
                        let bullet = if it.checkbox {
                            if it.checked { "☑ " } else { "☐ " }
                        } else {
                            "• "
                        };
                        out.push_str(bullet);
                        append_blocks(&it.blocks, out, entities, buttons);
                    }
                }
            }
        }
        enums::PageBlock::OrderedList(b) => {
            let start_idx = b.start.unwrap_or(1);
            for (offset, item) in b.items.iter().enumerate() {
                push_paragraph_break(out);
                match item {
                    enums::PageListOrderedItem::Text(it) => {
                        if let Some(num) = it.num.as_deref().filter(|s| !s.is_empty()) {
                            out.push_str(num);
                            out.push(' ');
                        } else {
                            let n = it.value.unwrap_or(start_idx + offset as i32);
                            out.push_str(&format!("{n}. "));
                        }
                        append_rich_text(&it.text, out, entities, buttons);
                        out.push('\n');
                    }
                    enums::PageListOrderedItem::Blocks(it) => {
                        let n = it.value.unwrap_or(start_idx + offset as i32);
                        out.push_str(&format!("{n}. "));
                        append_blocks(&it.blocks, out, entities, buttons);
                    }
                }
            }
        }
        enums::PageBlock::Photo(b) => append_caption(&b.caption, out, entities, buttons),
        enums::PageBlock::Video(b) => append_caption(&b.caption, out, entities, buttons),
        enums::PageBlock::Audio(b) => append_caption(&b.caption, out, entities, buttons),
        enums::PageBlock::Cover(b) => append_block(&b.cover, out, entities, buttons),
        enums::PageBlock::Embed(b) => {
            append_caption(&b.caption, out, entities, buttons);
            if let Some(url) = b.url.as_deref().filter(|s| !s.is_empty()) {
                push_paragraph_break(out);
                let start = out.len();
                out.push_str(url);
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Link(url.to_owned()),
                });
                out.push('\n');
            }
        }
        enums::PageBlock::EmbedPost(b) => {
            append_blocks(&b.blocks, out, entities, buttons);
            append_caption(&b.caption, out, entities, buttons);
        }
        enums::PageBlock::Collage(b) => {
            append_blocks(&b.items, out, entities, buttons);
            append_caption(&b.caption, out, entities, buttons);
        }
        enums::PageBlock::Slideshow(b) => {
            append_blocks(&b.items, out, entities, buttons);
            append_caption(&b.caption, out, entities, buttons);
        }
        enums::PageBlock::Details(b) => {
            append_heading(&b.title, out, entities, buttons);
            append_blocks(&b.blocks, out, entities, buttons);
        }
        enums::PageBlock::Table(b) => {
            append_heading(&b.title, out, entities, buttons);
            for row in &b.rows {
                push_paragraph_break(out);
                for (col, cell) in row.cells.iter().enumerate() {
                    if col > 0 {
                        out.push_str(" | ");
                    }
                    if let Some(cell_text) = &cell.text {
                        append_rich_text(cell_text, out, entities, buttons);
                    }
                }
                out.push('\n');
            }
        }
        enums::PageBlock::RelatedArticles(b) => {
            append_heading(&b.title, out, entities, buttons);
            for article in &b.articles {
                if let Some(title) = article.title.as_deref().filter(|s| !s.is_empty()) {
                    push_paragraph_break(out);
                    let start = out.len();
                    out.push_str(title);
                    if !article.url.is_empty() {
                        entities.push(TextSpan {
                            start,
                            end: out.len(),
                            kind: TextStyleKind::Link(article.url.clone()),
                        });
                    }
                    out.push('\n');
                }
            }
        }
        enums::PageBlock::Divider(_) => {
            push_paragraph_break(out);
            out.push_str("───\n");
        }
        enums::PageBlock::Map(b) => append_caption(&b.caption, out, entities, buttons),
        _ => {}
    }
}

fn append_styled(
    inner: &enums::RichText,
    kind: TextStyleKind,
    out: &mut String,
    entities: &mut Vec<TextSpan>,
    buttons: &mut Vec<EditableMessageButton>,
) {
    let start = out.len();
    append_rich_text(inner, out, entities, buttons);
    if out.len() > start {
        entities.push(TextSpan {
            start,
            end: out.len(),
            kind,
        });
    }
}

fn append_rich_text(
    rich: &enums::RichText,
    out: &mut String,
    entities: &mut Vec<TextSpan>,
    buttons: &mut Vec<EditableMessageButton>,
) {
    match rich {
        enums::RichText::TextEmpty(_) | enums::RichText::TextImage(_) => {}
        enums::RichText::TextPlain(t) => out.push_str(&t.text),
        enums::RichText::TextBold(t) => {
            append_styled(&t.text, TextStyleKind::Bold, out, entities, buttons);
        }
        enums::RichText::TextItalic(t) => {
            append_styled(&t.text, TextStyleKind::Italic, out, entities, buttons);
        }
        enums::RichText::TextUnderline(t) => {
            append_styled(&t.text, TextStyleKind::Underline, out, entities, buttons);
        }
        enums::RichText::TextStrike(t) => {
            append_styled(&t.text, TextStyleKind::Strike, out, entities, buttons);
        }
        enums::RichText::TextFixed(t) => {
            append_styled(&t.text, TextStyleKind::Code, out, entities, buttons);
        }
        enums::RichText::TextUrl(t) => {
            let start = out.len();
            append_rich_text(&t.text, out, entities, buttons);
            if out.len() == start && !t.url.is_empty() {
                out.push_str(&t.url);
            }
            if out.len() > start && !t.url.is_empty() {
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Link(t.url.clone()),
                });
            }
        }
        enums::RichText::TextAutoUrl(t) => {
            let start = out.len();
            append_rich_text(&t.text, out, entities, buttons);
            if out.len() > start {
                let url = out[start..].to_owned();
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Link(url),
                });
            }
        }
        enums::RichText::TextEmail(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextConcat(t) => {
            for part in &t.texts {
                append_rich_text(part, out, entities, buttons);
            }
        }
        enums::RichText::TextSubscript(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextSuperscript(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextMarked(t) => {
            append_styled(&t.text, TextStyleKind::Underline, out, entities, buttons);
        }
        enums::RichText::TextPhone(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextAnchor(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextMath(t) => {
            let start = out.len();
            out.push_str(&t.source);
            if out.len() > start {
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Code,
                });
            }
        }
        enums::RichText::TextCustomEmoji(t) => out.push_str(&t.alt),
        enums::RichText::TextSpoiler(t) => {
            append_styled(&t.text, TextStyleKind::Spoiler, out, entities, buttons);
        }
        enums::RichText::TextMention(t) => {
            append_styled(&t.text, TextStyleKind::Mention, out, entities, buttons);
        }
        enums::RichText::TextHashtag(t) => {
            append_styled(&t.text, TextStyleKind::Hashtag, out, entities, buttons);
        }
        enums::RichText::TextBotCommand(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextCashtag(t) => {
            append_styled(&t.text, TextStyleKind::Cashtag, out, entities, buttons);
        }
        enums::RichText::TextAutoEmail(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextAutoPhone(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextBankCard(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextMentionName(t) => {
            append_styled(
                &t.text,
                TextStyleKind::MentionName(t.user_id),
                out,
                entities,
                buttons,
            );
        }
        enums::RichText::TextDate(t) => {
            let format = FormattedDateFormat {
                relative: t.relative,
                short_time: t.short_time,
                long_time: t.long_time,
                short_date: t.short_date,
                long_date: t.long_date,
                day_of_week: t.day_of_week,
            };
            let start = out.len();
            append_rich_text(&t.text, out, entities, buttons);
            if out.len() == start {
                out.push_str(&format_formatted_date(t.date, format, 0));
            }
            if out.len() > start {
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::FormattedDate {
                        date: t.date,
                        format,
                    },
                });
            }
        }
        enums::RichText::TextDiff(t) => append_rich_text(&t.text, out, entities, buttons),
        enums::RichText::TextButton(t) => {
            let start = out.len();
            append_rich_text(&t.text, out, entities, buttons);
            let label = out[start..].trim().to_owned();
            if !label.is_empty()
                && let Some(btn) = map_rich_text_button(label, &t.r#type, t.style.as_ref())
            {
                buttons.push(btn);
            }
        }
        enums::RichText::TextTonAddress(t) => append_rich_text(&t.text, out, entities, buttons),
    }
}
