// Plain-text, rich-span, and embedded-media extraction from TL `RichMessage` payloads.

use crangram_tl::api::{enums, types};

use crate::model::{TextSpan, TextStyleKind};

pub(crate) fn extract_rich_message_text(rich: &types::RichMessage) -> (String, Vec<TextSpan>) {
    let mut text = String::new();
    let mut entities = Vec::new();
    append_blocks(&rich.blocks, &mut text, &mut entities);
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
    (text, entities)
}

fn push_paragraph_break(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn append_blocks(blocks: &[enums::PageBlock], out: &mut String, entities: &mut Vec<TextSpan>) {
    for block in blocks {
        append_block(block, out, entities);
    }
}

fn append_heading(rich: &enums::RichText, out: &mut String, entities: &mut Vec<TextSpan>) {
    push_paragraph_break(out);
    let start = out.len();
    append_rich_text(rich, out, entities);
    if out.len() > start {
        entities.push(TextSpan {
            start,
            end: out.len(),
            kind: TextStyleKind::Bold,
        });
        out.push('\n');
    }
}

fn append_paragraph(rich: &enums::RichText, out: &mut String, entities: &mut Vec<TextSpan>) {
    push_paragraph_break(out);
    let start = out.len();
    append_rich_text(rich, out, entities);
    if out.len() > start {
        out.push('\n');
    }
}

fn append_caption(caption: &types::PageCaption, out: &mut String, entities: &mut Vec<TextSpan>) {
    append_paragraph(&caption.text, out, entities);
    append_paragraph(&caption.credit, out, entities);
}

fn append_block(block: &enums::PageBlock, out: &mut String, entities: &mut Vec<TextSpan>) {
    match block {
        enums::PageBlock::Title(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Subtitle(b) => append_paragraph(&b.text, out, entities),
        enums::PageBlock::Header(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Subheader(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Kicker(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Heading1(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Heading2(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Heading3(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Heading4(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Heading5(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Heading6(b) => append_heading(&b.text, out, entities),
        enums::PageBlock::Paragraph(b) => append_paragraph(&b.text, out, entities),
        enums::PageBlock::Footer(b) => append_paragraph(&b.text, out, entities),
        enums::PageBlock::AuthorDate(b) => append_paragraph(&b.author, out, entities),
        enums::PageBlock::Preformatted(b) => {
            push_paragraph_break(out);
            let start = out.len();
            append_rich_text(&b.text, out, entities);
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
            append_rich_text(&b.text, out, entities);
            if out.len() > start {
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Blockquote,
                });
                out.push('\n');
            }
            append_paragraph(&b.caption, out, entities);
        }
        enums::PageBlock::Pullquote(b) => {
            push_paragraph_break(out);
            let start = out.len();
            append_rich_text(&b.text, out, entities);
            if out.len() > start {
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Blockquote,
                });
                out.push('\n');
            }
            append_paragraph(&b.caption, out, entities);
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
                        append_rich_text(&it.text, out, entities);
                        out.push('\n');
                    }
                    enums::PageListItem::Blocks(it) => {
                        let bullet = if it.checkbox {
                            if it.checked { "☑ " } else { "☐ " }
                        } else {
                            "• "
                        };
                        out.push_str(bullet);
                        append_blocks(&it.blocks, out, entities);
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
                        append_rich_text(&it.text, out, entities);
                        out.push('\n');
                    }
                    enums::PageListOrderedItem::Blocks(it) => {
                        let n = it.value.unwrap_or(start_idx + offset as i32);
                        out.push_str(&format!("{n}. "));
                        append_blocks(&it.blocks, out, entities);
                    }
                }
            }
        }
        enums::PageBlock::Photo(b) => append_caption(&b.caption, out, entities),
        enums::PageBlock::Video(b) => append_caption(&b.caption, out, entities),
        enums::PageBlock::Audio(b) => append_caption(&b.caption, out, entities),
        enums::PageBlock::Cover(b) => append_block(&b.cover, out, entities),
        enums::PageBlock::Embed(b) => {
            append_caption(&b.caption, out, entities);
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
            append_blocks(&b.blocks, out, entities);
            append_caption(&b.caption, out, entities);
        }
        enums::PageBlock::Collage(b) => {
            append_blocks(&b.items, out, entities);
            append_caption(&b.caption, out, entities);
        }
        enums::PageBlock::Slideshow(b) => {
            append_blocks(&b.items, out, entities);
            append_caption(&b.caption, out, entities);
        }
        enums::PageBlock::Details(b) => {
            append_heading(&b.title, out, entities);
            append_blocks(&b.blocks, out, entities);
        }
        enums::PageBlock::Table(b) => {
            append_heading(&b.title, out, entities);
            for row in &b.rows {
                push_paragraph_break(out);
                for (col, cell) in row.cells.iter().enumerate() {
                    if col > 0 {
                        out.push_str(" | ");
                    }
                    if let Some(cell_text) = &cell.text {
                        append_rich_text(cell_text, out, entities);
                    }
                }
                out.push('\n');
            }
        }
        enums::PageBlock::RelatedArticles(b) => {
            append_heading(&b.title, out, entities);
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
        enums::PageBlock::Map(b) => append_caption(&b.caption, out, entities),
        _ => {}
    }
}

fn append_styled(
    inner: &enums::RichText,
    kind: TextStyleKind,
    out: &mut String,
    entities: &mut Vec<TextSpan>,
) {
    let start = out.len();
    append_rich_text(inner, out, entities);
    if out.len() > start {
        entities.push(TextSpan {
            start,
            end: out.len(),
            kind,
        });
    }
}

fn append_rich_text(rich: &enums::RichText, out: &mut String, entities: &mut Vec<TextSpan>) {
    match rich {
        enums::RichText::TextEmpty(_) | enums::RichText::TextImage(_) => {}
        enums::RichText::TextPlain(t) => out.push_str(&t.text),
        enums::RichText::TextBold(t) => append_styled(&t.text, TextStyleKind::Bold, out, entities),
        enums::RichText::TextItalic(t) => {
            append_styled(&t.text, TextStyleKind::Italic, out, entities);
        }
        enums::RichText::TextUnderline(t) => {
            append_styled(&t.text, TextStyleKind::Underline, out, entities);
        }
        enums::RichText::TextStrike(t) => {
            append_styled(&t.text, TextStyleKind::Strike, out, entities);
        }
        enums::RichText::TextFixed(t) => append_styled(&t.text, TextStyleKind::Code, out, entities),
        enums::RichText::TextUrl(t) => {
            let start = out.len();
            append_rich_text(&t.text, out, entities);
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
            append_rich_text(&t.text, out, entities);
            if out.len() > start {
                let url = out[start..].to_owned();
                entities.push(TextSpan {
                    start,
                    end: out.len(),
                    kind: TextStyleKind::Link(url),
                });
            }
        }
        enums::RichText::TextEmail(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextConcat(t) => {
            for part in &t.texts {
                append_rich_text(part, out, entities);
            }
        }
        enums::RichText::TextSubscript(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextSuperscript(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextMarked(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextPhone(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextAnchor(t) => append_rich_text(&t.text, out, entities),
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
            append_styled(&t.text, TextStyleKind::Spoiler, out, entities);
        }
        enums::RichText::TextMention(t) => {
            append_styled(&t.text, TextStyleKind::Mention, out, entities);
        }
        enums::RichText::TextHashtag(t) => {
            append_styled(&t.text, TextStyleKind::Hashtag, out, entities);
        }
        enums::RichText::TextBotCommand(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextCashtag(t) => {
            append_styled(&t.text, TextStyleKind::Cashtag, out, entities);
        }
        enums::RichText::TextAutoEmail(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextAutoPhone(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextBankCard(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextMentionName(t) => {
            append_styled(
                &t.text,
                TextStyleKind::MentionName(t.user_id),
                out,
                entities,
            );
        }
        enums::RichText::TextDate(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextDiff(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextButton(t) => append_rich_text(&t.text, out, entities),
        enums::RichText::TextTonAddress(t) => append_rich_text(&t.text, out, entities),
    }
}
