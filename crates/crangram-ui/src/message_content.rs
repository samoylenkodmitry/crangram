// Rich text entity rendering, media attachments, lightbox, waveform scrub, and wrapped reactions.

use std::{cell::Cell, collections::BTreeSet, rc::Rc, sync::Arc};

use crangram_client::model::{ChatId, MessageAttachment, MessageReaction, TextSpan, TextStyleKind};
use cranpose::{
    AsyncImage, MutableState,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, ContentScale,
        CornerRadii, ImageRequest, LinearArrangement, LinkAnnotation, LinkedText, Modifier, Point,
        Rect, RoundedCornerShape, Row, RowSpec, Size, SpanStyle, Text, TextOptions, TextOverflow,
        TextWithOptions, VerticalAlignment, composable, local_uri_handler, remember,
    },
    text::{AnnotatedString, FontFamily, FontStyle, FontWeight, TextDecoration},
    widgets::{
        CircularProgressIndicator, Dialog, DialogSpec, FlowRow, FlowSpec, SelectionContainer,
    },
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    media_cards::{
        AudioAttachment, AudioViewData, ContactAttachment, GeoLiveAttachment, GeoPointAttachment,
        InfoCardAttachment, InfoCardViewData, PollAttachment, PollViewData, StickerAttachment,
        VenueAttachment, VenueViewData, VideoAttachment, VideoViewData, WebPageAttachment,
        WebPageViewData,
    },
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, PillButton, content_image_key, format_bytes, format_compact_u32, format_duration,
        single_line_options,
    },
};

#[derive(Clone, PartialEq)]
pub(crate) struct LightboxPhoto {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) bytes: Vec<u8>,
    pub(crate) caption: String,
}

#[derive(Clone, PartialEq)]
pub(crate) struct VoiceMeta {
    pub(crate) time_label: String,
    pub(crate) edited: bool,
    pub(crate) ttl_remaining_secs: Option<u32>,
    pub(crate) views: Option<i32>,
    pub(crate) post_author: Option<String>,
    pub(crate) outgoing: bool,
    pub(crate) delivery_icon: IconKind,
    pub(crate) delivery_color: Color,
    pub(crate) meta_color: Color,
}

#[composable]
pub(crate) fn MessageMetaRow(meta: VoiceMeta, palette: CrangramPalette) {
    Row(
        Modifier::empty(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(5.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            if let Some(rem) = meta.ttl_remaining_secs {
                Row(
                    Modifier::empty(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(2.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        VectorIcon(IconKind::Flame, palette.warning_amber, 10.0);
                        Text(
                            format!("{rem}s"),
                            Modifier::empty(),
                            text_style(10.5, FontWeight::SEMI_BOLD, palette.warning_amber),
                        );
                    },
                );
            }
            if let Some(views) = meta.views.filter(|&v| v > 0) {
                Row(
                    Modifier::empty(),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(3.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        VectorIcon(IconKind::Eye, meta.meta_color, 11.0);
                        Text(
                            format_compact_u32(views as u32),
                            Modifier::empty(),
                            text_style(10.5, FontWeight::NORMAL, meta.meta_color),
                        );
                    },
                );
            }
            if let Some(author) = meta.post_author.as_deref().filter(|a| !a.is_empty()) {
                Text(
                    author.to_string(),
                    Modifier::empty(),
                    text_style(10.5, FontWeight::MEDIUM, meta.meta_color),
                );
            }
            if meta.edited {
                Text(
                    "edited",
                    Modifier::empty(),
                    text_style(10.5, FontWeight::NORMAL, meta.meta_color),
                );
            }
            Text(
                meta.time_label.clone(),
                Modifier::empty(),
                text_style(10.5, FontWeight::NORMAL, meta.meta_color),
            );
            if meta.outgoing {
                VectorIcon(meta.delivery_icon, meta.delivery_color, 12.0);
            }
        },
    );
}

#[derive(Clone, Copy)]
enum InlineStyle {
    Plain,
    Bold,
    Italic,
    Underline,
    Strike,
    Pre,
    SpoilerOpen,
    Link,
    Mention,
    Blockquote,
}

impl InlineStyle {
    fn span_style(self, outgoing: bool, palette: CrangramPalette) -> SpanStyle {
        let link_color = if outgoing {
            palette.bubble_out_link
        } else {
            palette.accent_text
        };
        let reply_bg = if outgoing {
            palette.bubble_out_reply_bg
        } else {
            palette.code_bg
        };
        let spoiler_open_bg = if outgoing {
            palette.bubble_out_reply_bg
        } else {
            palette.accent_soft
        };
        let code_bg = if outgoing {
            palette.bubble_out_code_bg
        } else {
            palette.code_bg
        };
        let base = SpanStyle {
            color: Some(palette.text_primary),
            font_size: cranpose::text::TextUnit::Sp(14.0),
            ..SpanStyle::default()
        };
        match self {
            Self::Plain => base,
            Self::Bold => SpanStyle {
                font_weight: Some(FontWeight::BOLD),
                ..base
            },
            Self::Italic => SpanStyle {
                font_style: Some(FontStyle::Italic),
                ..base
            },
            Self::Underline => SpanStyle {
                text_decoration: Some(TextDecoration::UNDERLINE),
                ..base
            },
            Self::Strike => SpanStyle {
                text_decoration: Some(TextDecoration::LINE_THROUGH),
                ..base
            },
            Self::Pre => SpanStyle {
                font_family: Some(FontFamily::Monospace),
                background: Some(code_bg),
                ..base
            },
            Self::SpoilerOpen => SpanStyle {
                background: Some(spoiler_open_bg),
                ..base
            },
            Self::Link => SpanStyle {
                color: Some(link_color),
                text_decoration: Some(TextDecoration::UNDERLINE),
                ..base
            },
            Self::Mention => SpanStyle {
                color: Some(link_color),
                ..base
            },
            Self::Blockquote => SpanStyle {
                font_style: Some(FontStyle::Italic),
                background: Some(reply_bg),
                ..base
            },
        }
    }
}

#[derive(Clone)]
enum InlineRun {
    Styled {
        text: String,
        style: InlineStyle,
        url: Option<String>,
        hashtag: Option<String>,
        space_after: bool,
    },
    CodePill {
        text: String,
        space_after: bool,
    },
    SpoilerPill {
        text: String,
        space_after: bool,
    },
}

impl InlineRun {
    fn set_space_after(&mut self) {
        match self {
            Self::Styled { space_after, .. }
            | Self::CodePill { space_after, .. }
            | Self::SpoilerPill { space_after, .. } => *space_after = true,
        }
    }
}

fn push_words(
    lines: &mut Vec<Vec<InlineRun>>,
    slice: &str,
    style: InlineStyle,
    url: Option<String>,
    hashtag: Option<String>,
) {
    if slice.is_empty() {
        return;
    }
    for (seg_idx, segment) in slice.split('\n').enumerate() {
        if seg_idx > 0 {
            lines.push(Vec::new());
        }
        let Some(runs) = lines.last_mut() else {
            continue;
        };
        let bytes = segment.as_bytes();
        if bytes.is_empty() {
            continue;
        }
        let mut i = 0usize;
        if bytes[0].is_ascii_whitespace()
            && let Some(prev) = runs.last_mut()
        {
            prev.set_space_after();
        }
        while i < bytes.len() {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if start < i {
                let word = segment[start..i].to_string();
                let space_after = i < bytes.len();
                runs.push(InlineRun::Styled {
                    text: word,
                    style,
                    url: url.clone(),
                    hashtag: hashtag.clone(),
                    space_after,
                });
            }
        }
    }
}

fn build_inline_lines(text: &str, entities: &[TextSpan], revealed: bool) -> Vec<Vec<InlineRun>> {
    let mut ordered: Vec<&TextSpan> = entities.iter().collect();
    ordered.sort_by_key(|span| span.start);

    let mut lines: Vec<Vec<InlineRun>> = vec![Vec::new()];
    let mut cursor = 0usize;
    for span in ordered {
        let end = span.end.min(text.len());
        let start = span.start.min(end);
        if start < cursor
            || start >= end
            || !text.is_char_boundary(start)
            || !text.is_char_boundary(end)
        {
            continue;
        }
        if start > cursor {
            push_words(
                &mut lines,
                &text[cursor..start],
                InlineStyle::Plain,
                None,
                None,
            );
        }
        let slice = &text[start..end];
        match &span.kind {
            TextStyleKind::Code => {
                for (idx, part) in slice.split('\n').enumerate() {
                    if idx > 0 {
                        lines.push(Vec::new());
                    }
                    if !part.is_empty()
                        && let Some(runs) = lines.last_mut()
                    {
                        runs.push(InlineRun::CodePill {
                            text: part.to_string(),
                            space_after: false,
                        });
                    }
                }
            }
            TextStyleKind::Spoiler if !revealed => {
                for (idx, part) in slice.split('\n').enumerate() {
                    if idx > 0 {
                        lines.push(Vec::new());
                    }
                    if !part.is_empty()
                        && let Some(runs) = lines.last_mut()
                    {
                        runs.push(InlineRun::SpoilerPill {
                            text: part.to_string(),
                            space_after: false,
                        });
                    }
                }
            }
            TextStyleKind::Link(url) => {
                push_words(
                    &mut lines,
                    slice,
                    InlineStyle::Link,
                    Some(url.clone()),
                    None,
                );
            }
            TextStyleKind::Hashtag => {
                push_words(
                    &mut lines,
                    slice,
                    InlineStyle::Mention,
                    None,
                    Some(slice.to_string()),
                );
            }
            TextStyleKind::Bold => push_words(&mut lines, slice, InlineStyle::Bold, None, None),
            TextStyleKind::Italic => push_words(&mut lines, slice, InlineStyle::Italic, None, None),
            TextStyleKind::Underline => {
                push_words(&mut lines, slice, InlineStyle::Underline, None, None);
            }
            TextStyleKind::Strike => push_words(&mut lines, slice, InlineStyle::Strike, None, None),
            TextStyleKind::Pre { .. } => {
                push_words(&mut lines, slice, InlineStyle::Pre, None, None);
            }
            TextStyleKind::Spoiler => {
                push_words(&mut lines, slice, InlineStyle::SpoilerOpen, None, None);
            }
            TextStyleKind::Mention => {
                push_words(&mut lines, slice, InlineStyle::Mention, None, None);
            }
            TextStyleKind::Blockquote => {
                push_words(&mut lines, slice, InlineStyle::Blockquote, None, None);
            }
        }
        cursor = end;
    }
    if cursor < text.len() {
        push_words(&mut lines, &text[cursor..], InlineStyle::Plain, None, None);
    }
    lines
}

#[expect(
    clippy::too_many_arguments,
    reason = "constructs annotated spans with spoiler/hashtag interactive callbacks"
)]
fn build_rich_text(
    text: &str,
    entities: &[TextSpan],
    message_id: i64,
    revealed: bool,
    outgoing: bool,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) -> AnnotatedString {
    enum InteractiveSpan<'a> {
        Url(&'a str),
        Hashtag(&'a str),
        Spoiler,
    }

    let mut interactive: Vec<(usize, usize, InteractiveSpan<'_>)> = entities
        .iter()
        .filter_map(|span| {
            let end = span.end.min(text.len());
            let start = span.start.min(end);
            if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                return None;
            }
            match &span.kind {
                TextStyleKind::Link(url) => Some((start, end, InteractiveSpan::Url(url.as_str()))),
                TextStyleKind::Hashtag => {
                    Some((start, end, InteractiveSpan::Hashtag(&text[start..end])))
                }
                TextStyleKind::Spoiler if !revealed => Some((start, end, InteractiveSpan::Spoiler)),
                _ => None,
            }
        })
        .collect();
    interactive.sort_by_key(|&(start, _, _)| start);

    let mut builder = AnnotatedString::builder();
    let mut cursor = 0usize;
    for (start, end, kind) in interactive {
        if start < cursor {
            continue;
        }
        if start > cursor {
            builder = builder.append(&text[cursor..start]);
        }
        let slice = &text[start..end];
        let annotation = match kind {
            InteractiveSpan::Url(url) => LinkAnnotation::Url(url.to_string()),
            InteractiveSpan::Hashtag(tag) => {
                let tag_owned = tag.to_string();
                LinkAnnotation::Clickable {
                    tag: format!("hashtag-{message_id}-{start}"),
                    handler: Rc::new(move || {
                        vm.get().on_search_hashtag(tag_owned.clone());
                    }),
                }
            }
            InteractiveSpan::Spoiler => LinkAnnotation::Clickable {
                tag: format!("spoiler-{message_id}"),
                handler: Rc::new(move || {
                    let mut set = revealed_spoilers.get();
                    set.insert(message_id);
                    revealed_spoilers.set(set);
                }),
            },
        };
        builder = builder.with_link(annotation, |b| b.append(slice));
        cursor = end;
    }
    if cursor < text.len() {
        builder = builder.append(&text[cursor..]);
    }

    let link_color = if outgoing {
        palette.bubble_out_link
    } else {
        palette.accent_text
    };
    let code_bg = if outgoing {
        palette.bubble_out_code_bg
    } else {
        palette.code_bg
    };
    let spoiler_bg = if outgoing {
        palette.bubble_out_spoiler_cover
    } else {
        palette.spoiler_cover
    };
    let spoiler_open_bg = if outgoing {
        palette.bubble_out_reply_bg
    } else {
        palette.accent_soft
    };

    for span in entities {
        let end = span.end.min(text.len());
        let start = span.start.min(end);
        if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        let range = start..end;
        let style = match &span.kind {
            TextStyleKind::Bold => SpanStyle {
                font_weight: Some(FontWeight::BOLD),
                ..SpanStyle::default()
            },
            TextStyleKind::Italic => SpanStyle {
                font_style: Some(FontStyle::Italic),
                ..SpanStyle::default()
            },
            TextStyleKind::Underline => SpanStyle {
                text_decoration: Some(TextDecoration::UNDERLINE),
                ..SpanStyle::default()
            },
            TextStyleKind::Strike => SpanStyle {
                text_decoration: Some(TextDecoration::LINE_THROUGH),
                ..SpanStyle::default()
            },
            TextStyleKind::Code | TextStyleKind::Pre { .. } => SpanStyle {
                font_family: Some(FontFamily::Monospace),
                background: Some(code_bg),
                ..SpanStyle::default()
            },
            TextStyleKind::Spoiler if !revealed => SpanStyle {
                color: Some(spoiler_bg),
                background: Some(spoiler_bg),
                ..SpanStyle::default()
            },
            TextStyleKind::Spoiler => SpanStyle {
                background: Some(spoiler_open_bg),
                ..SpanStyle::default()
            },
            TextStyleKind::Link(_) => SpanStyle {
                color: Some(link_color),
                text_decoration: Some(TextDecoration::UNDERLINE),
                ..SpanStyle::default()
            },
            TextStyleKind::Mention | TextStyleKind::Hashtag => SpanStyle {
                color: Some(link_color),
                ..SpanStyle::default()
            },
            TextStyleKind::Blockquote => SpanStyle {
                font_style: Some(FontStyle::Italic),
                background: Some(code_bg),
                ..SpanStyle::default()
            },
        };
        builder = builder.add_style(style, range);
    }
    builder.to_annotated_string()
}

#[composable]
pub(crate) fn RichMessageBody(
    message_id: i64,
    text: String,
    entities: Vec<TextSpan>,
    outgoing: bool,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let has_spoiler = entities
        .iter()
        .any(|span| matches!(span.kind, TextStyleKind::Spoiler));
    let is_revealed = has_spoiler && revealed_spoilers.get().contains(&message_id);
    let has_inline_pills = entities.iter().any(|span| {
        matches!(span.kind, TextStyleKind::Code)
            || (matches!(span.kind, TextStyleKind::Spoiler) && !is_revealed)
    });
    let uri = local_uri_handler().current();

    if has_inline_pills {
        let lines = build_inline_lines(&text, &entities, is_revealed);
        let code_bg = if outgoing {
            palette.bubble_out_code_bg
        } else {
            palette.code_bg
        };
        let spoiler_bg = if outgoing {
            palette.bubble_out_spoiler_cover
        } else {
            palette.spoiler_cover
        };
        let dot_color = if outgoing {
            palette.bubble_out_spoiler_dot
        } else {
            palette.spoiler_dot
        };
        SelectionContainer(Modifier::empty(), move || {
            let lines_inner = lines.clone();
            let uri_outer = Rc::clone(&uri);
            Column(
                Modifier::empty(),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    for line_runs in &lines_inner {
                        if line_runs.is_empty() {
                            Box(Modifier::empty().height(8.0), BoxSpec::new(), || {});
                            continue;
                        }
                        let runs_inner = line_runs.clone();
                        let uri_inner = Rc::clone(&uri_outer);
                        FlowRow(
                            Modifier::empty(),
                            FlowSpec::new()
                                .main_axis_spacing(0.0)
                                .cross_axis_spacing(2.0),
                            move || {
                                for run in &runs_inner {
                                    match run {
                                        InlineRun::Styled {
                                            text: word,
                                            style,
                                            url,
                                            hashtag,
                                            space_after,
                                        } => {
                                            let mut m = Modifier::empty();
                                            if *space_after {
                                                m = m.padding_each(0.0, 0.0, 3.8, 0.0);
                                            }
                                            if let Some(target_url) = url.clone() {
                                                let u = Rc::clone(&uri_inner);
                                                m = m.clickable(move |_: Point| {
                                                    if let Err(err) = u.open_uri(&target_url) {
                                                        log::warn!(
                                                            "failed to open message link {target_url}: {err}"
                                                        );
                                                    }
                                                });
                                            } else if let Some(tag) = hashtag.clone() {
                                                m = m.clickable(move |_: Point| {
                                                    vm.get().on_search_hashtag(tag.clone());
                                                });
                                            }
                                            Text(
                                                word.clone(),
                                                m,
                                                cranpose::prelude::TextStyle::from_span_style(
                                                    style.span_style(outgoing, palette),
                                                ),
                                            );
                                        }
                                        InlineRun::CodePill {
                                            text: code_text,
                                            space_after,
                                        } => {
                                            let outer = if *space_after {
                                                Modifier::empty().padding_each(0.0, 0.0, 3.8, 0.0)
                                            } else {
                                                Modifier::empty()
                                            };
                                            let code_owned = code_text.clone();
                                            Box(outer, BoxSpec::new(), move || {
                                                let code_inner = code_owned.clone();
                                                Box(
                                                    Modifier::empty()
                                                        .background(code_bg)
                                                        .rounded_corners(5.0)
                                                        .padding_symmetric(5.0, 0.5),
                                                    BoxSpec::new()
                                                        .content_alignment(Alignment::CENTER),
                                                    move || {
                                                        Text(
                                                            code_inner.clone(),
                                                            Modifier::empty(),
                                                            cranpose::prelude::TextStyle::from_span_style(
                                                                SpanStyle {
                                                                    color: Some(
                                                                        palette.text_primary,
                                                                    ),
                                                                    font_size:
                                                                        cranpose::text::TextUnit::Sp(
                                                                            13.0,
                                                                        ),
                                                                    font_family: Some(
                                                                        FontFamily::Monospace,
                                                                    ),
                                                                    ..SpanStyle::default()
                                                                },
                                                            ),
                                                        );
                                                    },
                                                );
                                            });
                                        }
                                        InlineRun::SpoilerPill {
                                            text: spoiler_text,
                                            space_after,
                                        } => {
                                            let outer = if *space_after {
                                                Modifier::empty().padding_each(0.0, 0.0, 3.8, 0.0)
                                            } else {
                                                Modifier::empty()
                                            };
                                            let sp_owned = spoiler_text.clone();
                                            Box(outer, BoxSpec::new(), move || {
                                                let sp_inner = sp_owned.clone();
                                                Box(
                                                    Modifier::empty()
                                                        .background(spoiler_bg)
                                                        .rounded_corners(6.0)
                                                        .draw_behind(move |scope| {
                                                            let size = scope.size();
                                                            let brush = Brush::solid(dot_color);
                                                            let mut row = 0usize;
                                                            let mut y = 4.0_f32;
                                                            while y < size.height - 2.5 {
                                                                let start_x =
                                                                    if row.is_multiple_of(2) {
                                                                        5.0
                                                                    } else {
                                                                        8.5
                                                                    };
                                                                let mut x = start_x;
                                                                while x < size.width - 3.5 {
                                                                    scope.draw_circle(
                                                                        brush.clone(),
                                                                        Point { x, y },
                                                                        1.05,
                                                                    );
                                                                    x += 7.0;
                                                                }
                                                                y += 5.5;
                                                                row += 1;
                                                            }
                                                        })
                                                        .clickable(move |_: Point| {
                                                            let mut set = revealed_spoilers.get();
                                                            set.insert(message_id);
                                                            revealed_spoilers.set(set);
                                                        })
                                                        .padding_symmetric(5.0, 0.5),
                                                    BoxSpec::new()
                                                        .content_alignment(Alignment::CENTER),
                                                    move || {
                                                        Text(
                                                            sp_inner.clone(),
                                                            Modifier::empty(),
                                                            text_style(
                                                                14.0,
                                                                FontWeight::NORMAL,
                                                                Color::from_rgba_u8(0, 0, 0, 0),
                                                            ),
                                                        );
                                                    },
                                                );
                                            });
                                        }
                                    }
                                }
                            },
                        );
                    }
                },
            );
        });
        return;
    }

    let annotated = build_rich_text(
        &text,
        &entities,
        message_id,
        is_revealed,
        outgoing,
        revealed_spoilers,
        palette,
        vm,
    );
    let style = text_style(14.0, FontWeight::NORMAL, palette.text_primary);
    SelectionContainer(Modifier::empty(), move || {
        let ann = annotated.clone();
        let st = style.clone();
        let uri_inner = Rc::clone(&uri);
        LinkedText(ann, Modifier::empty(), st, move |url| {
            if let Err(err) = uri_inner.open_uri(url) {
                log::warn!("failed to open message link {url}: {err}");
            }
        });
    });
}

#[derive(Clone, PartialEq)]
pub(crate) struct AttachmentContext {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) outgoing: bool,
    pub(crate) max_width: f32,
    pub(crate) lightbox: MutableState<Option<LightboxPhoto>>,
    pub(crate) voice_meta: Option<VoiceMeta>,
    pub(crate) caption_fallback: String,
}

#[composable]
pub(crate) fn AttachmentView(
    ctx: AttachmentContext,
    attachment: MessageAttachment,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    match attachment {
        MessageAttachment::Photo {
            bytes,
            width,
            height,
            caption,
            downloading,
        } => PhotoAttachment(
            PhotoViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                bytes,
                width,
                height,
                caption,
                lightbox_caption: ctx.caption_fallback,
                downloading,
                max_width: ctx.max_width,
            },
            ctx.lightbox,
            palette,
        ),
        MessageAttachment::Video {
            file_name,
            duration_secs,
            width,
            height,
            is_gif,
            is_round,
            size_bytes,
            thumb_bytes,
            downloaded,
            downloading,
        } => VideoAttachment(
            VideoViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                file_name,
                duration_secs,
                width,
                height,
                is_gif,
                is_round,
                size_bytes,
                thumb_bytes,
                downloaded,
                downloading,
                max_width: ctx.max_width,
            },
            palette,
            vm,
        ),
        MessageAttachment::Audio {
            title,
            performer,
            duration_secs,
            size_bytes,
            downloaded,
            downloading,
        } => AudioAttachment(
            AudioViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                title,
                performer,
                duration_secs,
                size_bytes,
                downloaded,
                downloading,
                outgoing: ctx.outgoing,
            },
            palette,
            vm,
        ),
        MessageAttachment::VoiceNote {
            duration_secs,
            waveform,
            playing,
            progress,
            ..
        } => VoiceNoteAttachment(
            VoiceViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                duration_secs,
                waveform,
                playing,
                progress,
                outgoing: ctx.outgoing,
                meta: ctx.voice_meta,
            },
            palette,
            vm,
        ),
        MessageAttachment::Document {
            file_name,
            mime_type,
            size_bytes,
            downloaded,
            downloading,
        } => DocumentAttachment(
            DocumentViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                file_name,
                mime_type,
                size_bytes,
                downloaded,
                downloading,
                outgoing: ctx.outgoing,
            },
            palette,
            vm,
        ),
        MessageAttachment::Sticker {
            alt,
            animated,
            bytes,
        } => {
            StickerAttachment(ctx.chat, ctx.message_id, alt, animated, bytes, palette);
        }
        MessageAttachment::WebPage {
            url,
            site_name,
            title,
            description,
            photo_bytes,
        } => WebPageAttachment(
            WebPageViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                url,
                site_name,
                title,
                description,
                photo_bytes,
                outgoing: ctx.outgoing,
            },
            palette,
        ),
        MessageAttachment::Poll {
            question,
            options,
            total_voters,
            closed,
            quiz,
            ..
        } => PollAttachment(
            PollViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                question,
                options,
                total_voters,
                closed,
                quiz,
                outgoing: ctx.outgoing,
            },
            palette,
            vm,
        ),
        MessageAttachment::Contact { name, phone } => {
            ContactAttachment(name, phone, ctx.outgoing, palette);
        }
        MessageAttachment::GeoPoint { lat, lon } => GeoPointAttachment(lat, lon, palette),
        MessageAttachment::Venue {
            title,
            address,
            lat,
            lon,
        } => VenueAttachment(
            VenueViewData {
                title,
                address,
                lat,
                lon,
            },
            palette,
        ),
        MessageAttachment::GeoLive {
            lat,
            lon,
            period_secs,
        } => GeoLiveAttachment(lat, lon, period_secs, palette),
        MessageAttachment::InfoCard {
            badge,
            title,
            subtitle,
        } => InfoCardAttachment(
            InfoCardViewData {
                badge,
                title,
                subtitle,
                outgoing: ctx.outgoing,
            },
            palette,
        ),
    }
}

#[derive(Clone, PartialEq)]
struct PhotoViewData {
    chat: ChatId,
    message_id: i64,
    bytes: Option<Vec<u8>>,
    width: i32,
    height: i32,
    caption: String,
    lightbox_caption: String,
    downloading: bool,
    max_width: f32,
}

#[composable]
fn PhotoAttachment(
    data: PhotoViewData,
    lightbox: MutableState<Option<LightboxPhoto>>,
    palette: CrangramPalette,
) {
    let ratio = if data.width > 0 && data.height > 0 {
        (data.width as f32 / data.height as f32).clamp(0.65, 2.2)
    } else {
        1.45
    };
    let box_w = (data.max_width - 28.0).clamp(160.0, 260.0);
    let box_h = (box_w / ratio).clamp(110.0, 280.0);
    let chat = data.chat;
    let message_id = data.message_id;
    let caption = data.caption;
    let lb_caption = if caption.is_empty() {
        data.lightbox_caption
    } else {
        caption.clone()
    };

    Column(
        Modifier::empty(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(5.0)),
        move || {
            match data.bytes.clone() {
                Some(raw) if !raw.is_empty() => {
                    let prefix = format!("photo-{}-{message_id}", chat.stable_key());
                    let key = content_image_key(&prefix, &raw);
                    let request = ImageRequest::bytes(key, Arc::<[u8]>::from(raw.as_slice()));
                    let caption_lb = lb_caption.clone();
                    Box(
                        Modifier::empty()
                            .size_points(box_w, box_h)
                            .rounded_corners(10.0)
                            .clip_to_bounds()
                            .clickable(move |_: Point| {
                                lightbox.set(Some(LightboxPhoto {
                                    chat,
                                    message_id,
                                    bytes: raw.clone(),
                                    caption: caption_lb.clone(),
                                }));
                            }),
                        BoxSpec::new(),
                        move || {
                            AsyncImage(
                                request.clone(),
                                Some("Photo attachment".to_string()),
                                Modifier::empty().fill_max_size(),
                                ContentScale::Crop,
                                move || {
                                    PhotoPlaceholder(
                                        "Loading photo…",
                                        false,
                                        box_w,
                                        box_h,
                                        palette,
                                    );
                                },
                                move |_| {
                                    PhotoPlaceholder(
                                        "Photo unavailable",
                                        false,
                                        box_w,
                                        box_h,
                                        palette,
                                    );
                                },
                            );
                        },
                    );
                }
                _ => {
                    let dim = if data.downloading {
                        "Downloading…".to_string()
                    } else if data.width > 0 && data.height > 0 {
                        format!("Photo · {}×{}", data.width, data.height)
                    } else {
                        "Photo".to_string()
                    };
                    Box(
                        Modifier::empty()
                            .size_points(box_w, box_h.min(140.0))
                            .background(palette.code_bg)
                            .rounded_corners(10.0),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            let dim_row = dim.clone();
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    if data.downloading {
                                        CircularProgressIndicator(
                                            Modifier::empty().size_points(16.0, 16.0),
                                            palette.accent,
                                            2.0,
                                        );
                                    } else {
                                        VectorIcon(IconKind::Photo, palette.text_secondary, 18.0);
                                    }
                                    Text(
                                        dim_row.clone(),
                                        Modifier::empty(),
                                        text_style(
                                            12.5,
                                            FontWeight::MEDIUM,
                                            palette.text_secondary,
                                        ),
                                    );
                                },
                            );
                        },
                    );
                }
            }
            if !caption.is_empty() {
                Text(
                    caption.clone(),
                    Modifier::empty(),
                    text_style(13.5, FontWeight::NORMAL, palette.text_primary),
                );
            }
        },
    );
}

#[composable]
fn PhotoPlaceholder(
    label: &'static str,
    busy: bool,
    width: f32,
    height: f32,
    palette: CrangramPalette,
) {
    Box(
        Modifier::empty()
            .size_points(width, height)
            .background(palette.code_bg)
            .rounded_corners(10.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    if busy {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(16.0, 16.0),
                            palette.accent,
                            2.0,
                        );
                    }
                    Text(
                        label,
                        Modifier::empty(),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                    );
                },
            );
        },
    );
}

#[composable]
pub(crate) fn PhotoLightboxDialog(
    photo: LightboxPhoto,
    palette: CrangramPalette,
    on_dismiss: Callback,
    vm: Handle<ChatViewModel>,
) {
    let dismiss_bg = on_dismiss.clone();
    Dialog(
        DialogSpec::default()
            .with_alignment(Alignment::CENTER)
            .with_window_insets(true),
        move |_| dismiss_bg.call(),
        move || {
            let p = photo.clone();
            let close = on_dismiss.clone();
            Column(
                Modifier::empty()
                    .fill_max_size()
                    .background(Color::from_rgba_u8(0x06, 0x0A, 0x0F, 0xF2))
                    .padding(16.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(12.0)),
                move || {
                    let close_btn = close.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let p_chat = p.chat;
                            let p_msg = p.message_id;
                            PillButton(
                                "Save".to_string(),
                                Color::from_rgba_u8(255, 255, 255, 36),
                                Color::from_rgb_u8(255, 255, 255),
                                Modifier::empty(),
                                move || vm.get().on_export_media(p_chat, p_msg),
                            );
                            let close_click = close_btn.clone();
                            VectorIconButton(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    Color::from_rgba_u8(255, 255, 255, 36),
                                    Color::from_rgb_u8(255, 255, 255),
                                    38.0,
                                ),
                                move || close_click.call(),
                            );
                        },
                    );
                    let prefix = format!("lightbox-{}-{}", p.chat.stable_key(), p.message_id);
                    let key = content_image_key(&prefix, &p.bytes);
                    let request = ImageRequest::bytes(key, Arc::<[u8]>::from(p.bytes.as_slice()));
                    Box(
                        Modifier::empty().fill_max_width().weight(1.0),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            AsyncImage(
                                request.clone(),
                                Some("Full-screen photo".to_string()),
                                Modifier::empty().fill_max_size(),
                                ContentScale::Fit,
                                move || PhotoPlaceholder("Loading…", true, 180.0, 120.0, palette),
                                move |_| {
                                    PhotoPlaceholder(
                                        "Unable to display photo",
                                        false,
                                        180.0,
                                        120.0,
                                        palette,
                                    );
                                },
                            );
                        },
                    );
                    if !p.caption.is_empty() {
                        Text(
                            p.caption.clone(),
                            Modifier::empty().fill_max_width().padding_horizontal(8.0),
                            text_style(14.0, FontWeight::NORMAL, Color::from_rgb_u8(240, 244, 248)),
                        );
                    }
                },
            );
        },
    );
}

#[derive(Clone, PartialEq)]
struct VoiceViewData {
    chat: ChatId,
    message_id: i64,
    duration_secs: i32,
    waveform: Vec<f32>,
    playing: bool,
    progress: f32,
    outgoing: bool,
    meta: Option<VoiceMeta>,
}

#[composable]
fn VoiceNoteAttachment(data: VoiceViewData, palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    let active_bar = if data.outgoing {
        palette.text_primary
    } else {
        palette.accent
    };
    let idle_bar = if data.outgoing {
        palette.bubble_out_meta
    } else {
        palette.text_muted
    };
    let clamped_progress = data.progress.clamp(0.0, 1.0);
    let total_secs = data.duration_secs.max(0) as u32;
    let time_label = if data.playing || clamped_progress > 0.0 {
        let elapsed = (total_secs as f32 * clamped_progress).round() as u32;
        format!(
            "{} / {}",
            format_duration(elapsed),
            format_duration(total_secs)
        )
    } else {
        format_duration(total_secs)
    };
    let chat = data.chat;
    let message_id = data.message_id;
    let meta_opt = data.meta;
    let waveform_size = remember(|| Rc::new(Cell::new(Size::default()))).with(Rc::clone);

    Row(
        Modifier::empty().width_in(216.0, 264.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIconButton(
                if data.playing {
                    IconKind::Pause
                } else {
                    IconKind::Play
                },
                IconButtonSpec::round(palette.accent, palette.text_on_accent, 38.0),
                move || vm.get().on_toggle_voice_playback(chat, message_id),
            );
            let bars_col = data.waveform.clone();
            let dur_col = time_label.clone();
            let meta_col = meta_opt.clone();
            let wf_size = Rc::clone(&waveform_size);
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    let bars = bars_col.clone();
                    let sz_report = Rc::clone(&wf_size);
                    let sz_read = Rc::clone(&wf_size);
                    Canvas(
                        Modifier::empty()
                            .fill_max_width()
                            .height(28.0)
                            .report_size(sz_report)
                            .clickable(move |pt: Point| {
                                let w = sz_read.get().width;
                                if w > 0.0 {
                                    vm.get().on_seek_voice_playback(
                                        chat,
                                        message_id,
                                        (pt.x / w).clamp(0.0, 1.0),
                                    );
                                }
                            }),
                        move |scope| {
                            let size = scope.size();
                            let count = if bars.is_empty() {
                                24
                            } else {
                                bars.len().min(36)
                            };
                            let step = size.width / count as f32;
                            let bar_w = (step * 0.58).clamp(2.0, 4.0);
                            for idx in 0..count {
                                let amp = if bars.is_empty() {
                                    0.35
                                } else {
                                    bars[idx * bars.len() / count].clamp(0.12, 1.0)
                                };
                                let h = (size.height * amp).max(3.0);
                                let played = (idx as f32 / count as f32) <= clamped_progress;
                                let rect = Rect::from_origin_size(
                                    Point {
                                        x: idx as f32 * step,
                                        y: (size.height - h) * 0.5,
                                    },
                                    Size {
                                        width: bar_w,
                                        height: h,
                                    },
                                );
                                scope.draw_round_rect_at(
                                    rect,
                                    Brush::solid(if played { active_bar } else { idle_bar }),
                                    CornerRadii::uniform(bar_w * 0.5),
                                );
                            }
                        },
                    );
                    let dur_row = dur_col.clone();
                    let meta_row = meta_col.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Text(
                                dur_row.clone(),
                                Modifier::empty(),
                                text_style(11.0, FontWeight::MEDIUM, idle_bar),
                            );
                            if let Some(meta) = meta_row.clone() {
                                MessageMetaRow(meta, palette);
                            }
                        },
                    );
                },
            );
        },
    );
}

#[derive(Clone, PartialEq)]
pub(crate) struct DocumentViewData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) file_name: String,
    pub(crate) mime_type: String,
    pub(crate) size_bytes: i64,
    pub(crate) downloaded: bool,
    pub(crate) downloading: bool,
    pub(crate) outgoing: bool,
}

#[composable]
pub(crate) fn DocumentAttachment(
    data: DocumentViewData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let status = if data.downloading {
        "Downloading…"
    } else if data.downloaded {
        "Save copy"
    } else {
        "Download"
    };
    let meta = format!(
        "{} · {} · {status}",
        format_bytes(data.size_bytes),
        if data.mime_type.is_empty() {
            "file"
        } else {
            data.mime_type.as_str()
        }
    );
    let card_bg = if data.outgoing {
        palette.bubble_out_doc_bg
    } else {
        palette.code_bg
    };
    let icon_bg = if data.outgoing {
        palette.bubble_out_doc_icon_bg
    } else {
        palette.accent_soft
    };
    let icon_fg = if data.outgoing {
        palette.bubble_out_link
    } else {
        palette.accent_text
    };
    let meta_fg = if data.outgoing {
        palette.bubble_out_meta
    } else {
        palette.text_secondary
    };
    let chat = data.chat;
    let message_id = data.message_id;
    let downloaded = data.downloaded;
    let downloading = data.downloading;

    Row(
        Modifier::empty()
            .width_in(200.0, 280.0)
            .background(card_bg)
            .rounded_corners(10.0)
            .clickable(move |_: Point| {
                if downloading {
                    return;
                }
                if downloaded {
                    vm.get().on_export_media(chat, message_id);
                } else {
                    vm.get().on_download_document(chat, message_id);
                }
            })
            .padding(8.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty()
                    .size_points(40.0, 40.0)
                    .background(icon_bg)
                    .rounded_corners(20.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    if downloading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(20.0, 20.0),
                            icon_fg,
                            2.5,
                        );
                    } else {
                        VectorIcon(
                            if downloaded {
                                IconKind::Document
                            } else {
                                IconKind::Download
                            },
                            icon_fg,
                            20.0,
                        );
                    }
                },
            );
            let name_col = data.file_name.clone();
            let meta_col = meta.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        name_col.clone(),
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        meta_col.clone(),
                        Modifier::empty(),
                        text_style(11.5, FontWeight::NORMAL, meta_fg),
                        TextOptions {
                            overflow: TextOverflow::Ellipsis,
                            soft_wrap: false,
                            max_lines: Some(1),
                            min_lines: 1,
                        },
                    );
                },
            );
        },
    );
}

#[composable]
pub(crate) fn ReactionsStrip(
    chat: ChatId,
    message_id: i64,
    reactions: Vec<MessageReaction>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    if reactions.is_empty() {
        return;
    }
    FlowRow(
        Modifier::empty(),
        FlowSpec::new()
            .main_axis_spacing(4.0)
            .cross_axis_spacing(4.0),
        move || {
            for reaction in &reactions {
                let emoji = reaction.emoji.clone();
                let emoji_click = emoji.clone();
                let chosen = reaction.chosen;
                let count = reaction.count;
                Row(
                    Modifier::empty()
                        .height_in(26.0, f32::INFINITY)
                        .background(if chosen {
                            palette.accent_soft
                        } else {
                            palette.surface_elevated
                        })
                        .rounded_corners(12.0)
                        .border(
                            1.0,
                            Brush::solid(if chosen {
                                palette.accent
                            } else {
                                palette.divider
                            }),
                            RoundedCornerShape::uniform(12.0),
                        )
                        .clickable(move |_: Point| {
                            vm.get()
                                .on_toggle_reaction(chat, message_id, emoji_click.clone());
                        })
                        .padding_symmetric(8.0, 2.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpacedBy(4.0))
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            format!("{emoji} {count}"),
                            Modifier::empty(),
                            text_style(
                                11.5,
                                FontWeight::SEMI_BOLD,
                                if chosen {
                                    palette.accent_text
                                } else {
                                    palette.text_secondary
                                },
                            ),
                        );
                    },
                );
            }
        },
    );
}
