// Rich text entity rendering, media attachments, lightbox, waveform scrub, and wrapped reactions.

use std::{collections::BTreeSet, rc::Rc};

use crangram_client::model::{
    ChatId, LocalDocument, MessageAttachment, MessageReaction, SharedBytes, TextSpan, TextStyleKind,
};
use cranpose::{
    AsyncImage, LottieAnimation, LottieAnimationAtProgress, LottiePlaybackConfig, MutableState,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, ContentScale,
        CornerRadii, ImageRequest, LinearArrangement, LinkAnnotation, LinkedText, Modifier, Point,
        Rect, Row, RowSpec, Size, SpanStyle, Text, TextOptions, TextOverflow, TextWithOptions,
        VerticalAlignment, composable, key, local_uri_handler, remember, rememberLottieComposition,
        rememberMutableStateOf,
    },
    text::{
        AnnotatedString, FontFamily, FontStyle, FontWeight, Placeholder, PlaceholderVerticalAlign,
        TextDecoration, TextLayoutOptions, TextUnit,
    },
    widgets::{
        BasicTextWithInlineContent, CircularProgressIndicator, FlowRow, FlowSpec, InlineTextContent,
    },
};
use cranpose_animation::{
    AnimationSpec, RepeatMode, StartOffset, animateColorAsState, infiniteRepeatable,
    rememberInfiniteTransition,
};
use cranpose_coroflow::{Handle, StateFlowCollect};

use crate::{
    bubble_look::BubbleLook,
    file_progress::{DownloadRing, rememberDownloadPercent},
    glass::mix,
    icons::{IconKind, MorphingIcon, PlayButton, VectorIcon},
    media_cards::{
        AudioAttachment, AudioViewData, ContactAttachment, GeoLiveAttachment, GeoLiveViewData,
        GeoPointAttachment, InfoCardAttachment, InfoCardViewData, MediaSpoilerVeil, PollAttachment,
        PollViewData, StickerAttachment, SuggestedProfilePhotoAttachment,
        SuggestedProfilePhotoViewData, UnsupportedAttachment, UnsupportedViewData, VenueAttachment,
        VenueViewData, VideoAttachment, VideoViewData, WebPageAttachment, WebPageViewData,
        WebmStickerCanvas, is_lottie_payload,
    },
    motion::{Entrance, colour_shift, entering, popping, rememberTouch},
    presentation::{ChatViewModel, MediaPlayerViewModel, MediaTarget},
    selectable_text::{SelectableMessageText, TextSource},
    theme::{CrangramPalette, text_style},
    time_beside::TextWithTime,
    widgets::{Callback, format_bytes, format_compact_u32, format_duration, single_line_options},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct LightboxPhoto {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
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
    let look = BubbleLook::current();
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
                        VectorIcon(IconKind::Flame, palette.warning_amber, look.time);
                        Text(
                            format!("{rem}s"),
                            Modifier::empty(),
                            text_style(look.time, FontWeight::SEMI_BOLD, palette.warning_amber),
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
                        VectorIcon(IconKind::Eye, meta.meta_color, look.time);
                        Text(
                            format_compact_u32(views as u32),
                            Modifier::empty(),
                            text_style(look.time, FontWeight::NORMAL, meta.meta_color),
                        );
                    },
                );
            }
            if let Some(author) = meta.post_author.as_deref().filter(|a| !a.is_empty()) {
                TextWithOptions(
                    author.to_string(),
                    Modifier::empty().weight_with_fill(1.0, false),
                    text_style(look.time, FontWeight::MEDIUM, meta.meta_color),
                    single_line_options(),
                );
            }
            if meta.edited {
                Text(
                    "edited ·",
                    Modifier::empty(),
                    text_style(look.time, FontWeight::NORMAL, meta.meta_color),
                );
            }
            Text(
                meta.time_label.clone(),
                Modifier::empty(),
                text_style(look.time, FontWeight::NORMAL, meta.meta_color),
            );
            if meta.outgoing {
                MorphingIcon(meta.delivery_icon, meta.delivery_color, look.ticks);
            }
        },
    );
}

/// The time in a line of its own.
#[composable]
pub(crate) fn TimeAtEnd(meta: VoiceMeta, palette: CrangramPalette) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::End),
        move || MessageMetaRow(meta.clone(), palette),
    );
}

#[derive(Clone, Copy, PartialEq)]
struct MessageLinks {
    vm: Handle<ChatViewModel>,
    message_id: i64,
    outgoing: bool,
    media: Option<(Handle<MediaPlayerViewModel>, MediaTarget)>,
}

fn build_rich_text(
    text: &str,
    entities: &[TextSpan],
    revealed: bool,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    palette: CrangramPalette,
    links: MessageLinks,
) -> AnnotatedString {
    let MessageLinks {
        vm,
        message_id,
        outgoing,
        media,
    } = links;
    enum InteractiveSpan<'a> {
        Url(&'a str),
        TelegramLink(&'a str),
        MentionUser(i64),
        SearchTag(&'a str),
        Timestamp(
            Handle<MediaPlayerViewModel>,
            MediaTarget,
            std::time::Duration,
        ),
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
                TextStyleKind::Link(url) => {
                    if crangram_client::parse_telegram_link(url).is_some() {
                        Some((start, end, InteractiveSpan::TelegramLink(url.as_str())))
                    } else {
                        Some((start, end, InteractiveSpan::Url(url.as_str())))
                    }
                }
                TextStyleKind::Mention => {
                    Some((start, end, InteractiveSpan::TelegramLink(&text[start..end])))
                }
                TextStyleKind::MentionName(uid) if *uid > 0 => {
                    Some((start, end, InteractiveSpan::MentionUser(*uid)))
                }
                TextStyleKind::Hashtag | TextStyleKind::Cashtag => {
                    Some((start, end, InteractiveSpan::SearchTag(&text[start..end])))
                }
                TextStyleKind::Spoiler if !revealed => Some((start, end, InteractiveSpan::Spoiler)),
                _ => None,
            }
        })
        .collect();
    if let Some((player, target)) = media {
        let spoilers = if revealed {
            crangram_client::SpoilerVisibility::Revealed
        } else {
            crangram_client::SpoilerVisibility::Hidden
        };
        for cue in crangram_client::MediaTime::in_text(text, entities, target.duration, spoilers) {
            interactive.push((
                cue.range.start,
                cue.range.end,
                InteractiveSpan::Timestamp(player, target, cue.position),
            ));
        }
    }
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
            InteractiveSpan::TelegramLink(target) => {
                let target_owned = target.to_string();
                LinkAnnotation::Clickable {
                    tag: format!("tglink-{message_id}-{start}"),
                    handler: Rc::new(move || {
                        vm.get().on_open_telegram_link(target_owned.clone());
                    }),
                }
            }
            InteractiveSpan::MentionUser(uid) => LinkAnnotation::Clickable {
                tag: format!("mention-user-{message_id}-{uid}"),
                handler: Rc::new(move || {
                    vm.get().on_open_chat_info(ChatId::User(uid));
                }),
            },
            InteractiveSpan::SearchTag(tag) => {
                let tag_owned = tag.to_string();
                LinkAnnotation::Clickable {
                    tag: format!("search-tag-{message_id}-{start}"),
                    handler: Rc::new(move || {
                        vm.get().on_search_tag(tag_owned.clone());
                    }),
                }
            }
            InteractiveSpan::Timestamp(player, target, position) => LinkAnnotation::Clickable {
                tag: format!("media-time-{message_id}-{start}"),
                handler: Rc::new(move || player.get().on_timestamp(target, position)),
            },
            InteractiveSpan::Spoiler => LinkAnnotation::Clickable {
                tag: format!("spoiler-{message_id}"),
                handler: Rc::new(move || {
                    let mut set = revealed_spoilers.get();
                    set.insert(message_id);
                    revealed_spoilers.set(set);
                }),
            },
        };
        let timestamp = matches!(&kind, InteractiveSpan::Timestamp(..));
        builder = builder.with_link(annotation, |b| b.append(slice));
        if timestamp {
            // The bright band of the glass wallpaper can cross either bubble.
            builder = builder.add_style(
                SpanStyle {
                    color: Some(palette.bubble_out_link),
                    font_weight: Some(FontWeight::SEMI_BOLD),
                    text_decoration: Some(TextDecoration::UNDERLINE),
                    ..SpanStyle::default()
                },
                start..end,
            );
        }
        cursor = end;
    }
    if cursor < text.len() {
        builder = builder.append(&text[cursor..]);
    }

    for span in entities {
        let end = span.end.min(text.len());
        let start = span.start.min(end);
        if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        let range = start..end;
        let style = entity_style(&span.kind, outgoing, revealed, palette);
        builder = builder.add_style(style, range);
    }
    builder.to_annotated_string()
}

pub(crate) fn document_entity_style(kind: &TextStyleKind, palette: CrangramPalette) -> SpanStyle {
    entity_style(kind, false, true, palette)
}

fn entity_style(
    kind: &TextStyleKind,
    outgoing: bool,
    revealed: bool,
    palette: CrangramPalette,
) -> SpanStyle {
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

    match kind {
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
        TextStyleKind::Mention
        | TextStyleKind::MentionName(_)
        | TextStyleKind::Hashtag
        | TextStyleKind::Cashtag => SpanStyle {
            color: Some(link_color),
            ..SpanStyle::default()
        },
        // The background of a run ends with each line of it, so a long quote would look torn.
        TextStyleKind::Blockquote | TextStyleKind::ExpandableBlockquote => SpanStyle {
            font_style: Some(FontStyle::Italic),
            color: Some(link_color),
            ..SpanStyle::default()
        },
        TextStyleKind::FormattedDate { .. } => SpanStyle {
            color: Some(link_color),
            text_decoration: Some(TextDecoration::UNDERLINE),
            ..SpanStyle::default()
        },
        TextStyleKind::CustomEmoji { .. } => SpanStyle {
            background: Some(palette.accent_soft),
            ..SpanStyle::default()
        },
    }
}

#[composable]
pub(crate) fn CustomEmojiIcon(
    doc_id: i64,
    fallback: String,
    raw: Option<SharedBytes>,
    palette: CrangramPalette,
) {
    Box(
        Modifier::empty()
            .fill_max_size()
            .rounded_corners(4.0)
            .background(palette.accent_soft)
            .test_tag(format!("custom-emoji-{doc_id}")),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            if let Some(bytes) = raw.clone() {
                if is_lottie_payload(bytes.as_slice())
                    && let Ok(composition) = rememberLottieComposition(bytes.as_slice())
                {
                    let lottie_mod = Modifier::empty()
                        .fill_max_size()
                        .test_tag(format!("custom-emoji-lottie-{doc_id}"));
                    if crate::motion::is_motion_reduced() {
                        LottieAnimationAtProgress(composition, 0.0, lottie_mod);
                    } else {
                        LottieAnimation(composition, lottie_mod, LottiePlaybackConfig::default());
                    }
                    return;
                }
                if crangram_client::is_webm_payload(bytes.as_slice()) {
                    let webm_alt = fallback.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_size()
                            .test_tag(format!("custom-emoji-webm-{doc_id}")),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            WebmStickerCanvas(bytes.clone(), webm_alt.clone(), 13.0, palette);
                        },
                    );
                    return;
                }
                let req = ImageRequest::bytes(format!("custom-emoji-img-{doc_id}"), bytes.to_arc());
                let fb = fallback.clone();
                let err_fb = fallback.clone();
                AsyncImage(
                    req,
                    Some(fallback.clone()),
                    Modifier::empty().fill_max_size(),
                    ContentScale::Fit,
                    move || {
                        Text(
                            fb.clone(),
                            Modifier::empty(),
                            text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                        );
                    },
                    move |_| {
                        Text(
                            err_fb.clone(),
                            Modifier::empty(),
                            text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                        );
                    },
                );
            } else {
                Text(
                    fallback.clone(),
                    Modifier::empty(),
                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
        },
    );
}

fn build_inline_custom_emoji_text(
    vm: Handle<ChatViewModel>,
    text: &str,
    entities: &[TextSpan],
    revealed: bool,
    palette: CrangramPalette,
    outgoing: bool,
) -> Option<(AnnotatedString, Vec<(String, InlineTextContent)>)> {
    let mut emoji_spans: Vec<(usize, usize, i64)> = entities
        .iter()
        .filter_map(|span| match span.kind {
            TextStyleKind::CustomEmoji { document_id } if document_id != 0 => {
                let end = span.end.min(text.len());
                let start = span.start.min(end);
                (start < end && text.is_char_boundary(start) && text.is_char_boundary(end))
                    .then_some((start, end, document_id))
            }
            _ => None,
        })
        .collect();
    if emoji_spans.is_empty() {
        return None;
    }
    let has_interactive = entities.iter().any(|span| {
        matches!(
            span.kind,
            TextStyleKind::Link(_)
                | TextStyleKind::Mention
                | TextStyleKind::MentionName(_)
                | TextStyleKind::Hashtag
                | TextStyleKind::Cashtag
        ) || (matches!(span.kind, TextStyleKind::Spoiler) && !revealed)
    });
    if has_interactive {
        return None;
    }
    emoji_spans.sort_by_key(|&(start, _, _)| start);

    let mut builder = AnnotatedString::builder();
    let mut inline_items: Vec<(String, InlineTextContent)> = Vec::new();
    let mut cursor = 0usize;
    let placeholder = Placeholder {
        width: TextUnit::Em(1.28),
        height: TextUnit::Em(1.28),
        placeholder_vertical_align: PlaceholderVerticalAlign::TextCenter,
    };

    for (start, end, doc_id) in emoji_spans {
        if start < cursor {
            continue;
        }
        if start > cursor {
            builder = builder.append(&text[cursor..start]);
        }
        let key_id = format!("ce:{doc_id}");
        builder = builder.append_inline_content(&key_id, &text[start..end]);
        if !inline_items.iter().any(|(existing, _)| existing == &key_id) {
            inline_items.push((
                key_id,
                InlineTextContent::new(placeholder, move |alt| {
                    let fallback = alt.to_owned();
                    let state = vm
                        .get()
                        .effects_dice_emoji()
                        .collectAsStateWithLifecycle()
                        .get();
                    let raw = state.inline_thumbnails.get(&doc_id).cloned();
                    CustomEmojiIcon(doc_id, fallback, raw, palette);
                }),
            ));
        }
        cursor = end;
    }
    if cursor < text.len() {
        builder = builder.append(&text[cursor..]);
    }
    for span in entities {
        if matches!(span.kind, TextStyleKind::CustomEmoji { .. }) {
            continue;
        }
        let end = span.end.min(text.len());
        let start = span.start.min(end);
        if start < end && text.is_char_boundary(start) && text.is_char_boundary(end) {
            builder = builder.add_style(
                entity_style(&span.kind, outgoing, revealed, palette),
                start..end,
            );
        }
    }
    Some((builder.to_annotated_string(), inline_items))
}

#[composable]
pub(crate) fn RichEntityText(
    message_id: i64,
    text: &str,
    spans: &[TextSpan],
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let empty_spoilers = rememberMutableStateOf(BTreeSet::<i64>::new);
    // Only times in the original caption control the player.
    let links = MessageLinks {
        vm,
        message_id,
        outgoing: false,
        media: None,
    };
    let annotated = build_rich_text(text, spans, true, empty_spoilers, palette, links);
    let style = text_style(12.5, FontWeight::NORMAL, palette.text_primary);
    let uri = local_uri_handler().current();
    LinkedText(annotated, Modifier::empty(), style, move |url| {
        if let Err(err) = uri.open_uri(url) {
            log::warn!("failed to open fact-check link {url}: {err}");
        }
    });
}

#[composable]
pub(crate) fn RichMessageBody(
    chat: ChatId,
    message: &crangram_client::ChatMessage,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
    player: Handle<MediaPlayerViewModel>,
    time: Option<VoiceMeta>,
) {
    let links = MessageLinks {
        vm,
        message_id: message.id,
        outgoing: message.outgoing,
        media: player
            .get()
            .target(chat, message)
            .map(|target| (player, target)),
    };
    let revealed_for_msg = revealed_spoilers.get().contains(&message.id);
    enum RichBlock<'a> {
        Quote {
            start: usize,
            end: usize,
        },
        Code {
            start: usize,
            end: usize,
            language: &'a str,
        },
    }
    impl RichBlock<'_> {
        fn start(&self) -> usize {
            match self {
                Self::Quote { start, .. } | Self::Code { start, .. } => *start,
            }
        }
        fn end(&self) -> usize {
            match self {
                Self::Quote { end, .. } | Self::Code { end, .. } => *end,
            }
        }
    }
    let spoiler_hides = |start: usize, end: usize| -> bool {
        !revealed_for_msg
            && message.entities.iter().any(|sp| {
                matches!(sp.kind, TextStyleKind::Spoiler) && sp.start < end && sp.end > start
            })
    };
    let mut blocks: Vec<RichBlock<'_>> = message
        .entities
        .iter()
        .filter_map(|span| match &span.kind {
            TextStyleKind::ExpandableBlockquote => Some(RichBlock::Quote {
                start: span.start,
                end: span.end,
            }),
            TextStyleKind::Pre { language } if !spoiler_hides(span.start, span.end) => {
                Some(RichBlock::Code {
                    start: span.start,
                    end: span.end,
                    language: language.as_str(),
                })
            }
            _ => None,
        })
        .collect();
    blocks.sort_by_key(RichBlock::start);
    if blocks.is_empty() {
        MessagePart(
            chat,
            message,
            Part {
                time,
                ..Part::body(0..message.text.len())
            },
            revealed_spoilers,
            palette,
            links,
        );
        FormattedDateBadges(message.id, &message.entities, palette);
        return;
    }
    let mut cursor = 0;
    for block in blocks {
        let b_start = block.start();
        let b_end = block.end();
        if b_start < cursor || b_start >= b_end || message.text.get(b_start..b_end).is_none() {
            continue;
        }
        let end = message.text[cursor..b_start]
            .strip_suffix('\n')
            .map_or(b_start, |text| cursor + text.len());
        if cursor < end {
            MessagePart(
                chat,
                message,
                Part::body(cursor..end),
                revealed_spoilers,
                palette,
                links,
            );
        }
        match block {
            RichBlock::Quote { start, end } => {
                key((chat, message.id, start, end), || {
                    let expanded = rememberMutableStateOf(|| false);
                    let shown = expanded.get();
                    let mode = if shown {
                        PartMode::Expanded
                    } else {
                        PartMode::Preview
                    };
                    MessagePart(
                        chat,
                        message,
                        Part {
                            mode,
                            ..Part::body(start..end)
                        },
                        revealed_spoilers,
                        palette,
                        links,
                    );
                    crate::widgets::PillButton(
                        if shown {
                            "Collapse quote"
                        } else {
                            "Expand quote"
                        }
                        .into(),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty()
                            .test_tag(format!("toggle-quote-{}-{}", message.id, start)),
                        move || expanded.set(!shown),
                    );
                });
            }
            RichBlock::Code {
                start,
                end,
                language,
            } => {
                let lang = language.to_owned();
                key((chat, message.id, start, end), || {
                    crate::code_block::CodeBlockCard(crate::code_block::CodeBlockSpec {
                        chat,
                        message,
                        range: start..end,
                        language: lang.as_str(),
                        vm,
                        palette,
                    });
                });
            }
        }
        cursor = b_end + usize::from(message.text[b_end..].starts_with('\n'));
    }
    if cursor < message.text.len() {
        MessagePart(
            chat,
            message,
            Part {
                time,
                ..Part::body(cursor..message.text.len())
            },
            revealed_spoilers,
            palette,
            links,
        );
    } else if let Some(time) = time {
        TimeAtEnd(time, palette);
    }
    FormattedDateBadges(message.id, &message.entities, palette);
}

#[composable]
fn FormattedDateBadges(message_id: i64, entities: &[TextSpan], palette: CrangramPalette) {
    let dates: Vec<(i32, crangram_client::FormattedDateFormat)> = entities
        .iter()
        .filter_map(|span| match span.kind {
            TextStyleKind::FormattedDate { date, format } => Some((date, format)),
            _ => None,
        })
        .collect();
    if dates.is_empty() {
        return;
    }
    let now_secs = cranpose_services::unix_time_secs() as i32;
    for (date, format) in dates {
        let formatted = crangram_client::format_formatted_date(date, format, now_secs);
        if formatted.is_empty() {
            continue;
        }
        Text(
            format!("Date: {formatted}"),
            Modifier::empty().test_tag(format!("formatted-date-{message_id}-{date}")),
            text_style(11.0, FontWeight::MEDIUM, palette.text_muted),
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PartMode {
    Body,
    Preview,
    Expanded,
}

/// A part of the text of a message, with the time of the message if the part ends it.
#[derive(Clone, PartialEq)]
struct Part {
    range: std::ops::Range<usize>,
    mode: PartMode,
    time: Option<VoiceMeta>,
}

impl Part {
    fn body(range: std::ops::Range<usize>) -> Self {
        Self {
            range,
            mode: PartMode::Body,
            time: None,
        }
    }
}

#[composable]
fn MessagePart(
    chat: ChatId,
    message: &crangram_client::ChatMessage,
    part: Part,
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    palette: CrangramPalette,
    links: MessageLinks,
) {
    let Part { range, mode, time } = part;
    let vm = links.vm;
    let message_id = message.id;
    let full = range.start == 0 && range.end == message.text.len();
    let spans: std::borrow::Cow<'_, [TextSpan]> = if full {
        std::borrow::Cow::Borrowed(&message.entities)
    } else {
        std::borrow::Cow::Owned(
            message
                .entities
                .iter()
                .filter_map(|span| span.clipped_to(&range, &message.text))
                .collect(),
        )
    };
    let is_revealed = spans
        .iter()
        .any(|span| matches!(span.kind, TextStyleKind::Spoiler))
        && revealed_spoilers.get().contains(&message_id);
    let annotated = build_rich_text(
        &message.text[range.clone()],
        &spans,
        is_revealed,
        revealed_spoilers,
        palette,
        links,
    );
    let style = text_style(
        BubbleLook::current().text,
        FontWeight::NORMAL,
        palette.text_primary,
    );
    if mode == PartMode::Preview {
        TextWithOptions(
            annotated,
            Modifier::empty(),
            style,
            TextOptions {
                overflow: TextOverflow::Ellipsis,
                soft_wrap: true,
                max_lines: Some(3),
                min_lines: 1,
            },
        );
        return;
    }
    let uri = local_uri_handler().current();
    let has_hidden_spoiler = !is_revealed
        && spans
            .iter()
            .any(|span| matches!(span.kind, TextStyleKind::Spoiler));
    let inline_spoiler = has_hidden_spoiler
        .then(|| {
            build_inline_text_spoiler_particles(
                message_id,
                &message.text[range.clone()],
                &spans,
                revealed_spoilers,
                palette,
                links.outgoing,
            )
        })
        .flatten();
    let inline_emoji = if inline_spoiler.is_some() {
        None
    } else {
        build_inline_custom_emoji_text(
            vm,
            &message.text[range.clone()],
            &spans,
            is_revealed,
            palette,
            links.outgoing,
        )
    };
    if inline_emoji.is_some() && !chat.is_secret() {
        let documents: Vec<_> = spans
            .iter()
            .filter_map(|span| match span.kind {
                TextStyleKind::CustomEmoji { document_id } => Some(document_id),
                _ => None,
            })
            .collect();
        cranpose::prelude::LaunchedEffect((chat, documents.clone()), async move |_| {
            vm.get().on_inline_emoji_visible(chat, documents);
        });
    }
    let text = Rc::new(annotated);
    // Text with pictures or covers in it breaks its lines in another way.
    let measured = (inline_spoiler.is_none() && inline_emoji.is_none())
        .then(|| (Rc::clone(&text), style.clone()));
    let source = TextSource::new(chat, message, range, spans.into_owned());
    let words = move || {
        if let Some((inline_ann, inline_items)) = inline_spoiler.clone() {
            BasicTextWithInlineContent(
                inline_ann,
                Modifier::empty(),
                style.clone(),
                TextLayoutOptions::default(),
                inline_items.into_iter().collect(),
            );
            return;
        }
        if let Some((inline_ann, inline_items)) = inline_emoji.clone() {
            BasicTextWithInlineContent(
                inline_ann,
                Modifier::empty(),
                style.clone(),
                TextLayoutOptions::default(),
                inline_items.into_iter().collect(),
            );
            return;
        }
        let ann = (*text).clone();
        let st = style.clone();
        let uri_inner = Rc::clone(&uri);
        if has_hidden_spoiler {
            let dot_color = if links.outgoing {
                palette.bubble_out_spoiler_dot
            } else {
                palette.spoiler_dot
            };
            Box(
                Modifier::empty().test_tag(format!("text-spoiler-particles-{message_id}")),
                BoxSpec::new(),
                move || {
                    let ann = ann.clone();
                    let st = st.clone();
                    let uri_inner = Rc::clone(&uri_inner);
                    LinkedText(ann, Modifier::empty(), st, move |url| {
                        if let Err(err) = uri_inner.open_uri(url) {
                            log::warn!("failed to open message link {url}: {err}");
                        }
                    });
                    TextSpoilerParticlesCanvas(message_id, dot_color);
                },
            );
            return;
        }
        LinkedText(ann, Modifier::empty(), st, move |url| {
            if let Err(err) = uri_inner.open_uri(url) {
                log::warn!("failed to open message link {url}: {err}");
            }
        });
    };
    let Some(time) = time else {
        SelectableMessageText(source, vm, words);
        return;
    };
    let words = Rc::new(words);
    TextWithTime(
        measured,
        move || {
            let words = Rc::clone(&words);
            SelectableMessageText(source.clone(), vm, move || words());
        },
        move || MessageMetaRow(time.clone(), palette),
    );
}

fn build_inline_text_spoiler_particles(
    message_id: i64,
    text: &str,
    entities: &[TextSpan],
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    palette: CrangramPalette,
    outgoing: bool,
) -> Option<(AnnotatedString, Vec<(String, InlineTextContent)>)> {
    let mut spoiler_spans: Vec<(usize, usize)> = entities
        .iter()
        .filter_map(|span| match span.kind {
            TextStyleKind::Spoiler => {
                let end = span.end.min(text.len());
                let start = span.start.min(end);
                (start < end && text.is_char_boundary(start) && text.is_char_boundary(end))
                    .then_some((start, end))
            }
            _ => None,
        })
        .collect();
    if spoiler_spans.is_empty() {
        return None;
    }
    let has_other_interactive = entities.iter().any(|span| {
        matches!(
            span.kind,
            TextStyleKind::Link(_)
                | TextStyleKind::Mention
                | TextStyleKind::MentionName(_)
                | TextStyleKind::Hashtag
                | TextStyleKind::Cashtag
                | TextStyleKind::CustomEmoji { .. }
        )
    });
    if has_other_interactive {
        return None;
    }
    spoiler_spans.sort_by_key(|&(start, _)| start);
    if spoiler_spans.iter().any(|&(start, end)| {
        let slice = &text[start..end];
        slice.contains('\n') || slice.chars().count() > 28
    }) {
        return None;
    }

    let cover_bg = if outgoing {
        palette.bubble_out_spoiler_cover
    } else {
        palette.spoiler_cover
    };
    let dot_color = if outgoing {
        palette.bubble_out_spoiler_dot
    } else {
        palette.spoiler_dot
    };

    let mut builder = AnnotatedString::builder();
    let mut inline_items: Vec<(String, InlineTextContent)> = Vec::new();
    let mut cursor = 0usize;

    for (idx, (start, end)) in spoiler_spans.into_iter().enumerate() {
        if start < cursor {
            continue;
        }
        if start > cursor {
            builder = builder.append(&text[cursor..start]);
        }
        let slice = &text[start..end];
        let char_count = slice.chars().count().clamp(2, 28) as f32;
        let placeholder = Placeholder {
            width: TextUnit::Em((char_count * 0.56).clamp(1.6, 14.0)),
            height: TextUnit::Em(1.25),
            placeholder_vertical_align: PlaceholderVerticalAlign::TextCenter,
        };
        let key_id = format!("sp:{message_id}:{idx}");
        let tag = if idx == 0 {
            format!("text-spoiler-particles-{message_id}")
        } else {
            format!("text-spoiler-particles-{message_id}-{idx}")
        };
        builder = builder.append_inline_content(&key_id, slice);
        inline_items.push((
            key_id,
            InlineTextContent::new(placeholder, move |_alt| {
                let tag_inner = tag.clone();
                Box(
                    Modifier::empty()
                        .fill_max_size()
                        .rounded_corners(5.0)
                        .background(cover_bg)
                        .clip_to_bounds()
                        .test_tag(tag_inner)
                        .clickable(move |_: Point| {
                            let mut set = revealed_spoilers.get();
                            set.insert(message_id);
                            revealed_spoilers.set(set);
                        }),
                    BoxSpec::new(),
                    move || {
                        TextSpoilerParticlesCanvas(message_id.wrapping_add(idx as i64), dot_color);
                    },
                );
            }),
        ));
        cursor = end;
    }
    if cursor < text.len() {
        builder = builder.append(&text[cursor..]);
    }
    Some((builder.to_annotated_string(), inline_items))
}

fn draw_spoiler_particles(
    scope: &mut dyn cranpose::prelude::DrawScope,
    seed: i64,
    dot_color: Color,
    phase_radians: f32,
) {
    let sz = scope.size();
    if sz.width <= 1.0 || sz.height <= 1.0 {
        return;
    }
    let cols = ((sz.width / 8.0) as usize).clamp(4, 24);
    let rows = ((sz.height / 7.0) as usize).clamp(2, 6);
    let base_seed = (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for row in 0..rows {
        for col in 0..cols {
            let h = base_seed
                .wrapping_add((row as u64).wrapping_mul(41))
                .wrapping_add((col as u64).wrapping_mul(137))
                .wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let px_phase = ((h & 0xFF) as f32 / 255.0) * core::f32::consts::TAU;
            let jx = (((h >> 8) & 0xFF) as f32) / 255.0;
            let jy = (((h >> 16) & 0xFF) as f32) / 255.0;
            let drift_x = (phase_radians + px_phase).sin() * 1.4;
            let drift_y = (phase_radians * 0.85 + px_phase * 1.3).cos() * 1.1;
            let twinkle = 0.30 + 0.70 * (0.5 + 0.5 * (phase_radians * 1.2 + px_phase).sin());
            let alpha = (dot_color.a() * twinkle).clamp(0.08, 0.95);
            let x = (((col as f32 + 0.2 + jx * 0.6) / cols as f32) * sz.width + drift_x)
                .clamp(1.0, (sz.width - 1.0).max(1.0));
            let y = (((row as f32 + 0.2 + jy * 0.6) / rows as f32) * sz.height + drift_y)
                .clamp(1.0, (sz.height - 1.0).max(1.0));
            let radius = 0.75 + (((h >> 24) & 0x03) as f32) * 0.32;
            let color = Color::rgba(dot_color.r(), dot_color.g(), dot_color.b(), alpha);
            scope.draw_circle(Brush::solid(color), Point { x, y }, radius);
        }
    }
}

#[composable]
fn TextSpoilerParticlesCanvas(seed: i64, dot_color: Color) {
    // Phase ratios 1.0, 0.85, and 1.2 are all exact integers over 20 full turns (20, 17, 24),
    // so repeating 0..20*TAU over 29.6 s wraps seamlessly with zero seam.
    const FULL_CYCLE_RADIANS: f32 = 20.0 * core::f32::consts::TAU;
    const FULL_CYCLE_MS: u64 = 29_600;

    if crate::motion::is_motion_reduced() {
        Canvas(Modifier::empty().fill_max_size(), move |scope| {
            draw_spoiler_particles(scope, seed, dot_color, 0.0);
        });
        return;
    }

    let transition = rememberInfiniteTransition("text spoiler particles");
    let phase = transition.animateFloat(
        0.0,
        FULL_CYCLE_RADIANS,
        infiniteRepeatable(
            AnimationSpec::linear(FULL_CYCLE_MS),
            RepeatMode::Restart,
            StartOffset::default(),
        ),
        "spoiler shimmer phase",
    );
    Canvas(Modifier::empty().fill_max_size(), move |scope| {
        draw_spoiler_particles(scope, seed, dot_color, phase.value());
    });
}

#[derive(Clone, PartialEq)]
pub(crate) struct AttachmentContext {
    pub(crate) forwarded: bool,
    pub(crate) local_document: Option<LocalDocument>,
    pub(crate) can_save: bool,
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) sent_date: i64,
    pub(crate) outgoing: bool,
    pub(crate) max_width: f32,
    pub(crate) lightbox: MutableState<Option<LightboxPhoto>>,
    pub(crate) media_vm: Handle<MediaPlayerViewModel>,
    pub(crate) voice_speed: f32,
    pub(crate) voice_meta: Option<VoiceMeta>,
}

#[composable]
pub(crate) fn AttachmentView(
    ctx: AttachmentContext,
    attachment: MessageAttachment,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    // A paused upload has no remote file. Offer the verified local copy without autoplay.
    let attachment = match attachment {
        MessageAttachment::Video {
            file_name,
            mime_type,
            size_bytes,
            downloaded,
            downloading,
            ..
        } if ctx.local_document.is_some() => MessageAttachment::Document {
            file_name,
            mime_type,
            size_bytes,
            downloaded,
            downloading,
        },
        other => other,
    };
    match attachment {
        MessageAttachment::Photo {
            bytes,
            width,
            height,
            caption,
            still,
            spoiler,
        } => PhotoAttachment(
            PhotoViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                bytes,
                width,
                height,
                caption,
                still,
                spoiler,
                max_width: ctx.max_width,
            },
            ctx.lightbox,
            palette,
            vm,
        ),
        MessageAttachment::LivePhoto {
            bytes,
            width,
            height,
            still,
            video_bytes,
            duration_secs,
            mode,
            caption,
            downloading,
            spoiler,
            ..
        } => key((ctx.chat, ctx.message_id, spoiler), || {
            crate::live_photo_view::LivePhotoAttachment(
                crate::live_photo_view::LivePhotoViewData {
                    chat: ctx.chat,
                    message_id: ctx.message_id,
                    bytes,
                    width,
                    height,
                    duration_secs,
                    initial_mode: mode,
                    still,
                    video_bytes,
                    caption,
                    downloading,
                    spoiler,
                    max_width: ctx.max_width,
                },
                ctx.lightbox,
                palette,
                vm,
            );
        }),
        MessageAttachment::Video {
            file_name,
            mime_type,
            duration_secs,
            width,
            height,
            is_gif,
            is_round,
            size_bytes,
            thumb_bytes,
            downloaded,
            downloading,
            spoiler,
        } => VideoAttachment(
            VideoViewData {
                can_save: ctx.can_save,
                chat: ctx.chat,
                message_id: ctx.message_id,
                file_name,
                mime_type,
                duration_secs,
                width,
                height,
                is_gif,
                is_round,
                size_bytes,
                thumb_bytes,
                downloaded,
                downloading,
                spoiler,
                max_width: ctx.max_width,
            },
            ctx.media_vm,
            palette,
            vm,
        ),
        MessageAttachment::Audio {
            title,
            performer,
            mime_type,
            duration_secs,
            size_bytes,
            downloaded,
            downloading,
        } => AudioAttachment(
            AudioViewData {
                can_save: ctx.can_save,
                chat: ctx.chat,
                message_id: ctx.message_id,
                title,
                performer,
                mime_type,
                duration_secs,
                size_bytes,
                downloaded,
                downloading,
                outgoing: ctx.outgoing,
            },
            ctx.media_vm,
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
                speed: ctx.voice_speed,
                outgoing: ctx.outgoing,
                meta: ctx.voice_meta,
                media_vm: ctx.media_vm,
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
                local_document: ctx.local_document,
                can_save: ctx.can_save,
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
            page_id,
            layout,
            url,
            site_name,
            title,
            description,
            photo_bytes,
            has_instant_view,
            ..
        } => {
            let iv_url = url.clone();
            let on_instant_view = has_instant_view.then(|| {
                Callback::new(move || {
                    vm.get()
                        .on_open_instant_view(iv_url.clone(), (page_id != 0).then_some(page_id));
                })
            });
            WebPageAttachment(
                WebPageViewData {
                    size: layout.size,
                    message: Some((ctx.chat, ctx.message_id)),
                    url,
                    site_name,
                    title,
                    description,
                    photo_bytes,
                    outgoing: ctx.outgoing,
                    has_instant_view,
                    on_instant_view,
                },
                palette,
            );
        }
        MessageAttachment::Poll {
            question,
            question_entities,
            options,
            total_voters,
            closed,
            public_voters,
            quiz,
            multiple_choice,
            revoting_disabled,
            hide_results_until_close,
            open_answers,
            creator,
            solution,
            solution_entities,
            attached_media,
            solution_media,
            ..
        } => PollAttachment(
            PollViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                question,
                question_entities,
                options,
                total_voters,
                closed,
                public_voters,
                quiz,
                multiple_choice,
                revoting_disabled,
                hide_results_until_close,
                open_answers,
                creator,
                solution,
                solution_entities,
                attached_media: attached_media.map(|m| *m),
                solution_media: solution_media.map(|m| *m),
                outgoing: ctx.outgoing,
            },
            palette,
            vm,
        ),
        MessageAttachment::Checklist {
            title,
            items,
            others_can_append,
            others_can_complete,
        } => crate::checklist_card::ChecklistAttachment(
            crate::checklist_card::ChecklistViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                title,
                items,
                others_can_append,
                others_can_complete,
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
            proximity_radius,
        } => GeoLiveAttachment(
            GeoLiveViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                sent_date: ctx.sent_date,
                lat,
                lon,
                period_secs,
                proximity_radius,
                outgoing: ctx.outgoing,
            },
            palette,
            vm,
        ),
        MessageAttachment::Restricted => crate::widgets::PillButton(
            "18+ · Check access".into(),
            palette.surface_elevated,
            palette.accent_text,
            Modifier::empty().test_tag("restricted-content"),
            move || vm.get().on_reveal_restricted(ctx.chat, ctx.message_id),
        ),
        MessageAttachment::Unsupported => UnsupportedAttachment(
            UnsupportedViewData {
                message_id: ctx.message_id,
                outgoing: ctx.outgoing,
            },
            palette,
        ),
        MessageAttachment::SuggestedProfilePhoto {
            photo_id,
            access_hash,
            file_reference,
            accepted,
        } => SuggestedProfilePhotoAttachment(
            SuggestedProfilePhotoViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                photo_id,
                access_hash,
                file_reference,
                accepted,
                outgoing: ctx.outgoing,
            },
            palette,
            vm,
        ),
        MessageAttachment::NoForwardsRequest {
            new_enabled,
            expired,
            ..
        } => crate::private_no_forwards_ui::NoForwardsRequestAttachment(
            crate::private_no_forwards_ui::NoForwardsRequestViewData {
                chat: ctx.chat,
                message_id: ctx.message_id,
                outgoing: ctx.outgoing,
                new_enabled,
                expired,
            },
            palette,
            vm,
        ),
        MessageAttachment::PaidAlbum(album) => {
            crate::media_gallery::PaidAlbumCard(album, ctx.max_width, palette, vm);
        }
        MessageAttachment::PaidPreview {
            price,
            items,
            stars,
        } => {
            let review = (stars > 0
                && !ctx.outgoing
                && !items.is_empty()
                && ctx.message_id > 0
                && vm.get().can_review_post(ctx.chat))
            .then(|| Callback::new(move || vm.get().on_review_invoice(ctx.message_id)));
            PaidPreviewCard(price, items, review, palette);
        }
        MessageAttachment::Giveaway {
            title,
            subtitle,
            status,
        } => {
            use crangram_client::GiveawayStatus;
            let source = ctx.message_id;
            let active = !ctx.forwarded && vm.get().can_check_giveaway(ctx.chat, source);
            Column(
                Modifier::empty().width_in(0., ctx.max_width),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.)),
                move || {
                    InfoCardAttachment(
                        InfoCardViewData {
                            badge: "GIVEAWAY".into(),
                            title: title.clone(),
                            subtitle: subtitle.clone(),
                            outgoing: ctx.outgoing,
                        },
                        palette,
                    );
                    if !active {
                        return;
                    }
                    let (detail, label) = match &status {
                        GiveawayStatus::Idle => (None, Some("Check status")),
                        GiveawayStatus::Checking => (Some("Checking giveaway…"), None),
                        GiveawayStatus::PremiumWon => {
                            (Some("You won Telegram Premium."), Some("Refresh status"))
                        }
                        GiveawayStatus::Answer(answer) => {
                            (Some(answer.as_str()), Some("Refresh status"))
                        }
                        GiveawayStatus::Unavailable => {
                            (Some("Giveaway status unavailable."), Some("Retry"))
                        }
                    };
                    if let Some(text) = detail {
                        Text(
                            text.to_owned(),
                            Modifier::empty().test_tag(format!("giveaway-status-{source}")),
                            text_style(13., FontWeight::MEDIUM, palette.text_primary),
                        );
                    }
                    if matches!(&status, GiveawayStatus::PremiumWon) {
                        crate::widgets::PillButton(
                            "Review Premium gift".into(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty().test_tag(format!("giveaway-gift-{source}")),
                            move || vm.get().on_review_giveaway_gift(source),
                        );
                    }
                    if let Some(label) = label {
                        crate::widgets::PillButton(
                            label.into(),
                            palette.surface_elevated,
                            palette.accent_text,
                            Modifier::empty().test_tag(format!("giveaway-check-{source}")),
                            move || vm.get().on_check_giveaway(source),
                        );
                    }
                },
            );
        }
        MessageAttachment::IllustratedInvoice {
            badge,
            title,
            subtitle,
            photo,
            delivery,
        } => {
            let chat = ctx.chat;
            let source = ctx.message_id;
            let info = InfoCardViewData {
                badge,
                title,
                subtitle,
                outgoing: ctx.outgoing,
            };
            Column(
                Modifier::empty()
                    .width_in(190.0, 300.0)
                    .test_tag(format!("invoice-{source}")),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    if let Some(picture) = photo.clone() {
                        crate::invoice_photo::InvoicePicture(
                            picture,
                            info.title.clone(),
                            chat,
                            source,
                            palette,
                            vm,
                        );
                    }
                    InfoCardAttachment(info.clone(), palette);
                    match delivery.as_ref() {
                        Some(crangram_client::InvoiceDelivery::Locked(preview)) => {
                            LockedItems(vec![preview.clone()], None, palette);
                        }
                        Some(crangram_client::InvoiceDelivery::Received(album)) => {
                            crate::media_gallery::PaidAlbumCard(
                                album.clone(),
                                ctx.max_width,
                                palette,
                                vm,
                            );
                        }
                        None => {}
                    }
                },
            );
        }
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
        MessageAttachment::EphemeralMedia(summary) => {
            crate::ephemeral_media_view::EphemeralMediaBubbleCard(
                crate::ephemeral_media_view::EphemeralBubbleData {
                    chat: ctx.chat,
                    message_id: ctx.message_id,
                    outgoing: ctx.outgoing,
                    summary,
                },
                palette,
                vm,
            );
        }
        MessageAttachment::Dice { emoticon, value } => {
            crate::effects_dice_emoji_ui::DiceBubbleCard(
                crate::effects_dice_emoji_ui::DiceBubbleData {
                    chat: ctx.chat,
                    message_id: ctx.message_id,
                    emoticon,
                    value,
                    outgoing: ctx.outgoing,
                },
                palette,
                vm,
            );
        }
    }
}

#[derive(Clone, PartialEq)]
struct PhotoViewData {
    chat: ChatId,
    message_id: i64,
    bytes: Option<SharedBytes>,
    width: i32,
    height: i32,
    caption: String,
    still: crangram_client::PhotoStill,
    spoiler: bool,
    max_width: f32,
}

#[composable]
fn LockedItems(
    items: Vec<crangram_client::PaidPreviewItem>,
    price: Option<String>,
    palette: CrangramPalette,
) {
    Row(
        Modifier::empty(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            VectorIcon(IconKind::Lock, palette.accent_text, 16.0);
            Text(
                "LOCKED",
                Modifier::empty(),
                text_style(11.0, FontWeight::BOLD, palette.accent_text),
            );
        },
    );

    if let Some(price) = price {
        Text(
            price,
            Modifier::empty(),
            text_style(15.0, FontWeight::SEMI_BOLD, palette.text_primary),
        );
    }
    for (index, item) in items.iter().enumerate() {
        let detail = item.description.clone();
        let request = item.thumbnail.as_ref().map(|bytes| {
            ImageRequest::bytes(
                crate::widgets::content_image_key("paid-preview", bytes),
                bytes.to_arc(),
            )
        });
        Row(
            Modifier::empty()
                .fill_max_width()
                .test_tag(format!("paid-preview-item-{index}")),
            RowSpec::new()
                .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                .vertical_alignment(VerticalAlignment::CenterVertically),
            move || {
                if let Some(image) = request.clone() {
                    AsyncImage(
                        image,
                        Some(detail.clone()),
                        Modifier::empty()
                            .size_points(64.0, 48.0)
                            .rounded_corners(8.0)
                            .clip_to_bounds()
                            .test_tag(format!("paid-preview-thumb-{index}")),
                        ContentScale::Crop,
                        || {},
                        |_| {},
                    );
                }
                Text(
                    detail.clone(),
                    Modifier::empty().weight(1.0),
                    text_style(13.0, FontWeight::NORMAL, palette.text_secondary),
                );
            },
        );
    }
}
#[composable]
fn PaidPreviewCard(
    price: String,
    items: Vec<crangram_client::PaidPreviewItem>,
    review: Option<Callback>,
    palette: CrangramPalette,
) {
    Column(
        crate::glass::panel(
            Modifier::empty().width_in(190.0, 300.0),
            12.0,
            palette.surface,
        )
        .padding(10.0)
        .test_tag("paid-preview"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            LockedItems(items.clone(), Some(price.clone()), palette);
            if let Some(action) = review.clone() {
                crate::widgets::PillButton(
                    "Review purchase".into(),
                    palette.accent,
                    palette.text_on_accent,
                    Modifier::empty().test_tag("paid-preview-review"),
                    move || action.call(),
                );
            }
        },
    );
}

#[composable]
fn PhotoAttachment(
    data: PhotoViewData,
    lightbox: MutableState<Option<LightboxPhoto>>,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let spoiler_revealed = crate::media_cards::rememberMediaReveal(
        data.spoiler.then_some((data.chat, data.message_id)),
        data.bytes.as_ref(),
    );
    let veiled = data.spoiler && !spoiler_revealed.get();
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
    Column(
        Modifier::empty(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(5.0)),
        move || {
            if veiled {
                Box(
                    Modifier::empty()
                        .size_points(box_w, box_h)
                        .rounded_corners(10.0)
                        .clip_to_bounds()
                        .test_tag(format!("photo-attachment-{message_id}")),
                    BoxSpec::new(),
                    move || {
                        MediaSpoilerVeil(
                            message_id,
                            box_w,
                            box_h,
                            10.0,
                            palette,
                            Callback::new(move || spoiler_revealed.set(true)),
                        );
                    },
                );
            } else {
                match data.bytes.clone() {
                    Some(raw) if !raw.is_empty() => {
                        let request = crate::photo_request(chat, message_id, &raw);
                        Box(
                            Modifier::empty()
                                .size_points(box_w, box_h)
                                .rounded_corners(10.0)
                                .clip_to_bounds()
                                .test_tag(format!("photo-attachment-{message_id}"))
                                .clickable(move |_: Point| {
                                    lightbox.set(Some(LightboxPhoto { chat, message_id }));
                                }),
                            BoxSpec::new().content_alignment(Alignment::CENTER),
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
                                crate::media_gallery::PhotoDownloadButton(
                                    data.still,
                                    message_id,
                                    palette,
                                    move |photo_id| {
                                        vm.get().on_download_photo(chat, message_id, photo_id);
                                    },
                                );
                            },
                        );
                    }
                    _ => {
                        let dim = if data.still == crangram_client::PhotoStill::Downloading {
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
                                if matches!(
                                    data.still,
                                    crangram_client::PhotoStill::Deferred { .. }
                                ) {
                                    crate::media_gallery::PhotoDownloadButton(
                                        data.still,
                                        message_id,
                                        palette,
                                        move |photo_id| {
                                            vm.get().on_download_photo(chat, message_id, photo_id);
                                        },
                                    );
                                    return;
                                }
                                let dim_row = dim.clone();
                                Row(
                                    Modifier::empty(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                        .vertical_alignment(VerticalAlignment::CenterVertically),
                                    move || {
                                        if data.still == crangram_client::PhotoStill::Downloading {
                                            CircularProgressIndicator(
                                                Modifier::empty().size_points(16.0, 16.0),
                                                palette.accent,
                                                2.0,
                                            );
                                        } else {
                                            VectorIcon(
                                                IconKind::Photo,
                                                palette.text_secondary,
                                                18.0,
                                            );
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

#[derive(Clone, PartialEq)]
struct VoiceViewData {
    media_vm: Handle<MediaPlayerViewModel>,
    chat: ChatId,
    message_id: i64,
    duration_secs: i32,
    waveform: Vec<f32>,
    playing: bool,
    progress: f32,
    speed: f32,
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
    let chat = data.chat;
    let message_id = data.message_id;
    let waiting = data
        .media_vm
        .get()
        .state()
        .collectAsStateWithLifecycle()
        .read(|state| state.pending_voice(chat, message_id));
    let active = data.playing || data.progress > 0.0;
    // A drag on an unopened note chooses a start time without playing audio.
    let cue = key(
        (
            chat,
            message_id,
            data.duration_secs,
            active,
            waiting.is_some(),
        ),
        || rememberMutableStateOf(|| None::<f32>),
    );
    let selected = cue.get();
    let clamped_progress = waiting
        .or(selected)
        .unwrap_or(data.progress)
        .clamp(0.0, 1.0);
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
    let meta_opt = data.meta;
    let waveform = Rc::new(data.waveform);

    Row(
        Modifier::empty().width_in(216.0, 264.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            PlayButton(
                Modifier::empty().test_tag(format!("voice-play-{message_id}")),
                if waiting.is_some() {
                    IconKind::Close
                } else if data.playing {
                    IconKind::Pause
                } else {
                    IconKind::Play
                },
                if waiting.is_some() {
                    "Cancel pending voice playback"
                } else if data.playing {
                    "Pause voice note"
                } else if selected.is_some() {
                    "Play voice note from selected time"
                } else if clamped_progress > 0.0 {
                    "Resume voice note"
                } else {
                    "Play voice note"
                },
                40.0,
                palette,
                move || data.media_vm.get().on_voice(chat, message_id, selected),
            );
            let bars_col = Rc::clone(&waveform);
            let dur_col = time_label.clone();
            let meta_col = meta_opt.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    let samples = Rc::clone(&bars_col);
                    crate::voice_slider::VoiceSlider(
                        Modifier::empty()
                            .fill_max_width()
                            .height(36.0)
                            .content_description("Voice note position")
                            .test_tag(format!("voice-waveform-{message_id}")),
                        clamped_progress,
                        (0.0, 1.0),
                        cranpose::prelude::SliderSpec::new()
                            .enabled(waiting.is_none() && total_secs > 0),
                        move |fraction| {
                            if active {
                                vm.get().on_seek_voice_playback(chat, message_id, fraction);
                            } else {
                                cue.set((fraction > 0.0 && fraction < 1.0).then_some(fraction));
                            }
                        },
                        move |head| {
                            let bars = Rc::clone(&samples);
                            Canvas(Modifier::empty().fill_max_size(), move |scope| {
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
                                    let played = (head * count as f32 - idx as f32).clamp(0.0, 1.0);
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
                                        Brush::solid(mix(idle_bar, active_bar, played)),
                                        CornerRadii::uniform(bar_w * 0.5),
                                    );
                                }
                            });
                        },
                    );
                    let dur_row = dur_col.clone();
                    let meta_row = meta_col.clone();
                    let speed_val = data.speed;
                    let show_speed = active;
                    let speed_label = if (speed_val - 1.5).abs() < 0.05 {
                        "1.5x"
                    } else if (speed_val - 2.0).abs() < 0.05 {
                        "2x"
                    } else {
                        "1x"
                    };
                    let next_speed = if speed_val < 1.25 {
                        1.5
                    } else if speed_val < 1.75 {
                        2.0
                    } else {
                        1.0
                    };
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let dur_left = dur_row.clone();
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    Text(
                                        dur_left.clone(),
                                        Modifier::empty(),
                                        text_style(11.0, FontWeight::MEDIUM, idle_bar),
                                    );
                                    if show_speed {
                                        Box(
                                            Modifier::empty()
                                                .background(if data.outgoing {
                                                    palette.bubble_out_doc_bg
                                                } else {
                                                    palette.accent_soft
                                                })
                                                .rounded_corners(6.0)
                                                .test_tag(format!("voice-speed-{message_id}"))
                                                .clickable(move |_: Point| {
                                                    vm.get()
                                                        .on_set_voice_playback_speed(next_speed);
                                                })
                                                .padding_symmetric(5.0, 1.0),
                                            BoxSpec::new(),
                                            move || {
                                                Text(
                                                    speed_label,
                                                    Modifier::empty(),
                                                    text_style(
                                                        10.0,
                                                        FontWeight::BOLD,
                                                        if data.outgoing {
                                                            palette.bubble_out_link
                                                        } else {
                                                            palette.accent_text
                                                        },
                                                    ),
                                                );
                                            },
                                        );
                                    }
                                },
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
    pub(crate) local_document: Option<LocalDocument>,
    pub(crate) can_save: bool,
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
    let percent = if data.downloading {
        rememberDownloadPercent(vm, data.chat, data.message_id)
    } else {
        None
    };
    let missing = data.local_document == Some(LocalDocument::Missing);
    let status = match percent {
        _ if missing => "Original file unavailable".to_owned(),
        Some(percent) => format!("{percent} %"),
        None if data.downloading => "Downloading…".to_owned(),
        None if data.downloaded && !data.can_save => "Protected content".to_owned(),
        None if data.downloaded => "Save copy".to_owned(),
        None => "Download".to_owned(),
    };
    let meta = format!(
        "{} · {}",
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
    let is_markdown = data.local_document.is_none()
        && downloaded
        && !downloading
        && crate::markdown_reader::is_markdown_document(&data.file_name, &data.mime_type);
    let markdown_content = rememberMutableStateOf(|| Option::<String>::None);
    let reader_title = data.file_name.clone();

    Row(
        Modifier::empty()
            .width_in(200.0, 280.0)
            .background(card_bg)
            .rounded_corners(10.0)
            .test_tag(format!("document-card-{message_id}"))
            .then(
                if missing || (downloaded && !data.can_save && !downloading) {
                    Modifier::empty()
                } else {
                    Modifier::empty().clickable(move |_: Point| {
                        if downloading {
                            vm.get().on_stop_download(chat, message_id);
                        } else if downloaded {
                            vm.get().on_export_media(chat, message_id);
                        } else {
                            vm.get().on_download_document(chat, message_id);
                        }
                    })
                },
            )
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
                        DownloadRing(percent, 28.0, icon_fg);
                    } else {
                        VectorIcon(
                            if downloaded || missing {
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
            let status_col = status.clone();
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
                        single_line_options(),
                    );
                    let status_row = status_col.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Text(
                                status_row.clone(),
                                Modifier::empty(),
                                text_style(12.0, FontWeight::MEDIUM, icon_fg),
                            );
                            if is_markdown {
                                Box(
                                    Modifier::empty()
                                        .background(icon_bg)
                                        .rounded_corners(8.0)
                                        .padding_symmetric(8.0, 2.0)
                                        .test_tag(format!("document-read-md-{message_id}"))
                                        .clickable(move |_: Point| {
                                            if let Some(raw) =
                                                crangram_client::storage::load_cached_message_media(
                                                    chat, message_id,
                                                )
                                            {
                                                markdown_content.set(Some(
                                                    String::from_utf8_lossy(raw.as_slice())
                                                        .into_owned(),
                                                ));
                                            }
                                        }),
                                    BoxSpec::new(),
                                    move || {
                                        Text(
                                            "Read",
                                            Modifier::empty(),
                                            text_style(11.5, FontWeight::SEMI_BOLD, icon_fg),
                                        );
                                    },
                                );
                            }
                        },
                    );
                },
            );
        },
    );
    if is_markdown && let Some(text) = markdown_content.get() {
        use crate::markdown_reader::{MarkdownReaderDialog, ReaderAccess};
        MarkdownReaderDialog(
            reader_title,
            text,
            if data.can_save {
                ReaderAccess::Copy
            } else {
                ReaderAccess::View
            },
            palette,
            Callback::new(move || markdown_content.set(None)),
        );
    }
}

/// The reactions that a bubble had when it first appeared. Only those that come later pop in.
#[composable]
pub(crate) fn rememberFirstReactions(reactions: &[MessageReaction]) -> Rc<[String]> {
    remember(|| {
        reactions
            .iter()
            .filter_map(MessageReaction::reaction_kind)
            .map(|kind| kind.stable_key())
            .collect::<Rc<[String]>>()
    })
    .with(Rc::clone)
}

#[composable]
pub(crate) fn ReactionsStrip(
    chat: ChatId,
    message_id: i64,
    reactions: Vec<MessageReaction>,
    present_before: Rc<[String]>,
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
                if let crangram_client::ReactionSource::PaidStars { mine } = reaction.source {
                    key("paid-stars", || {
                        PaidStarCount(reaction.count, mine, palette);
                    });
                    continue;
                }
                let Some(kind) = reaction.reaction_kind() else {
                    continue;
                };
                let stable = kind.stable_key();
                let is_new = !present_before.contains(&stable);
                key(stable, || {
                    ReactionChip(reaction.clone(), is_new, palette, move || {
                        vm.get().on_toggle_reaction(chat, message_id, kind.clone());
                    });
                });
            }
        },
    );
}

#[composable]
fn PaidStarCount(count: u32, mine: Option<std::num::NonZeroU32>, palette: CrangramPalette) {
    let look = ChipLook::current();
    let stars = if count == 1 { "Star" } else { "Stars" };
    let label = match mine {
        Some(own) => format!("{count} {stars} · {own} yours"),
        None => format!("{count} {stars}"),
    };
    let background = if mine.is_some() {
        palette.accent_soft
    } else {
        palette.reaction_bg
    };
    let surface = crate::glass::pebble(
        Modifier::empty()
            .test_tag("paid-star-total")
            .content_description(label.clone())
            .height_in(look.height, f32::INFINITY),
        look.height * 0.5,
        background,
        palette.divider,
    );
    Row(
        surface.padding_symmetric(look.side, 2.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                format!("⭐ {label}"),
                Modifier::empty(),
                text_style(look.count, FontWeight::SEMI_BOLD, palette.text_primary),
            );
        },
    );
}

#[composable]
fn ReactionChip(
    reaction: MessageReaction,
    is_new: bool,
    palette: CrangramPalette,
    on_click: impl Fn() + 'static,
) {
    let touch = rememberTouch();
    let MessageReaction {
        emoji,
        source: _,
        count,
        chosen,
    } = reaction;
    let place = if is_new {
        entering(Modifier::empty(), Entrance::Pop)
    } else {
        Modifier::empty()
    };
    let shift =
        |color: Color, label: &'static str| animateColorAsState(color, colour_shift(), label).get();
    let (tint, rim, ink) = if chosen {
        (palette.accent_soft, palette.accent, palette.accent_text)
    } else {
        (palette.reaction_bg, palette.divider, palette.text_secondary)
    };
    let tint = shift(tint, "reaction tint");
    let rim = shift(rim, "reaction rim");
    let ink = shift(ink, "reaction ink");
    let look = ChipLook::current();
    let lifted = touch
        .lift(popping(place, count), 0.14)
        .height_in(look.height, f32::INFINITY);
    let surface = if look.is_drop {
        crate::glass::pill(
            lifted,
            if chosen {
                palette.accent
            } else {
                palette.surface
            },
        )
    } else {
        crate::glass::pebble(lifted, look.height * 0.5, tint, rim)
    };
    Row(
        touch
            .clickable(surface, move |_: Point| on_click())
            .padding_symmetric(look.side, 2.0),
        RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let ink = if look.is_drop {
                palette.text_primary
            } else {
                ink
            };
            Text(
                look.label(&emoji, count),
                Modifier::empty(),
                text_style(look.count, FontWeight::SEMI_BOLD, ink),
            );
        },
    );
}

/// The measures of a reaction in dp.
#[derive(Clone, Copy, PartialEq)]
struct ChipLook {
    height: f32,
    side: f32,
    emoji: f32,
    count: f32,
    is_drop: bool,
}

impl ChipLook {
    fn current() -> Self {
        if BubbleLook::current().is_drop {
            Self {
                height: 41.0,
                side: 17.0,
                emoji: 20.0,
                count: 15.5,
                is_drop: true,
            }
        } else {
            Self {
                height: 26.0,
                side: 8.0,
                emoji: 11.5,
                count: 11.5,
                is_drop: false,
            }
        }
    }

    fn label(self, emoji: &str, count: u32) -> AnnotatedString {
        AnnotatedString::builder()
            .push_style(SpanStyle {
                font_size: TextUnit::Em(self.emoji / self.count),
                ..SpanStyle::default()
            })
            .append(emoji)
            .pop()
            .append(&format!(" {count}"))
            .to_annotated_string()
    }
}
