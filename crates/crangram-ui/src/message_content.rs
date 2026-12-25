// Rich text entity rendering, media attachments, waveform canvas, and reaction pills.

use std::{collections::BTreeSet, rc::Rc, sync::Arc};

use crangram_client::model::{
    ChatId, ClientCommand, MessageAttachment, MessageReaction, TextSpan, TextStyleKind,
};
use cranpose::{
    AsyncImage, MutableState,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, ContentScale,
        ImageRequest, LinearArrangement, LinkAnnotation, LinkedText, Modifier, Point, Rect,
        RoundedCornerShape, Row, RowSpec, Size, SpanStyle, Text, TextOptions, TextOverflow,
        TextWithOptions, VerticalAlignment, composable, local_uri_handler,
    },
    text::{AnnotatedString, FontFamily, FontStyle, FontWeight, TextDecoration},
};

use crate::{
    theme::{CrangramPalette, link_style, text_style},
    widgets::{Dispatch, IconChip, format_bytes, format_duration, single_line_options},
};

fn build_rich_text(
    text: &str,
    entities: &[TextSpan],
    revealed: bool,
    palette: CrangramPalette,
) -> AnnotatedString {
    let mut links: Vec<(usize, usize, &str)> = entities
        .iter()
        .filter_map(|span| match &span.kind {
            TextStyleKind::Link(url) => {
                let end = span.end.min(text.len());
                let start = span.start.min(end);
                (start < end && text.is_char_boundary(start) && text.is_char_boundary(end))
                    .then_some((start, end, url.as_str()))
            }
            _ => None,
        })
        .collect();
    links.sort_by_key(|&(start, _, _)| start);

    let mut builder = AnnotatedString::builder();
    let mut cursor = 0usize;
    for (start, end, url) in links {
        if start < cursor {
            continue;
        }
        if start > cursor {
            builder = builder.append(&text[cursor..start]);
        }
        let slice = &text[start..end];
        builder = builder.with_link(LinkAnnotation::Url(url.to_string()), |b| b.append(slice));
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
                background: Some(palette.code_bg),
                ..SpanStyle::default()
            },
            TextStyleKind::Spoiler if !revealed => SpanStyle {
                color: Some(Color::from_rgba_u8(0, 0, 0, 0)),
                background: Some(palette.spoiler_cover),
                ..SpanStyle::default()
            },
            TextStyleKind::Spoiler => SpanStyle {
                background: Some(palette.accent_soft),
                ..SpanStyle::default()
            },
            TextStyleKind::Link(_) => SpanStyle {
                color: Some(palette.accent),
                text_decoration: Some(TextDecoration::UNDERLINE),
                ..SpanStyle::default()
            },
            TextStyleKind::Mention | TextStyleKind::Hashtag => SpanStyle {
                color: Some(palette.accent),
                ..SpanStyle::default()
            },
            TextStyleKind::Blockquote => SpanStyle {
                font_style: Some(FontStyle::Italic),
                background: Some(palette.code_bg),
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
    revealed_spoilers: MutableState<BTreeSet<i64>>,
    palette: CrangramPalette,
) {
    let has_spoiler = entities
        .iter()
        .any(|span| matches!(span.kind, TextStyleKind::Spoiler));
    let is_revealed = has_spoiler && revealed_spoilers.get().contains(&message_id);
    let annotated = build_rich_text(&text, &entities, is_revealed, palette);
    let uri = local_uri_handler().current();
    let style = text_style(14.0, FontWeight::NORMAL, palette.text_primary);

    Column(
        Modifier::empty(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            let uri_click = Rc::clone(&uri);
            LinkedText(
                annotated.clone(),
                Modifier::empty(),
                style.clone(),
                move |url| {
                    if let Err(err) = uri_click.open_uri(url) {
                        log::warn!("failed to open message link {url}: {err}");
                    }
                },
            );
            if has_spoiler && !is_revealed {
                Text(
                    "Reveal spoiler",
                    Modifier::empty()
                        .background(palette.spoiler_cover)
                        .rounded_corners(6.0)
                        .clickable(move |_: Point| {
                            let mut set = revealed_spoilers.get();
                            set.insert(message_id);
                            revealed_spoilers.set(set);
                        })
                        .padding_symmetric(8.0, 2.0),
                    text_style(11.0, FontWeight::SEMI_BOLD, palette.text_primary),
                );
            }
        },
    );
}

#[composable]
pub(crate) fn AttachmentView(
    chat: ChatId,
    message_id: i64,
    attachment: MessageAttachment,
    outgoing: bool,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    match attachment {
        MessageAttachment::Photo {
            bytes,
            width,
            height,
            caption,
        } => PhotoAttachment(chat, message_id, bytes, width, height, caption, palette),
        MessageAttachment::VoiceNote {
            duration_secs,
            waveform,
            playing,
            progress,
            ..
        } => VoiceNoteAttachment(
            chat,
            message_id,
            duration_secs,
            waveform,
            playing,
            progress,
            outgoing,
            palette,
            dispatch,
        ),
        MessageAttachment::Document {
            file_name,
            mime_type,
            size_bytes,
            downloaded,
        } => DocumentAttachment(file_name, mime_type, size_bytes, downloaded, palette),
        MessageAttachment::Sticker { alt, animated } => {
            StickerAttachment(alt, animated, palette);
        }
        MessageAttachment::GeoPoint { lat, lon } => GeoPointAttachment(lat, lon, palette),
    }
}

#[composable]
fn PhotoAttachment(
    chat: ChatId,
    message_id: i64,
    bytes: Option<Vec<u8>>,
    width: i32,
    height: i32,
    caption: String,
    palette: CrangramPalette,
) {
    let ratio = if width > 0 && height > 0 {
        (width as f32 / height as f32).clamp(0.65, 2.2)
    } else {
        1.45
    };
    let box_w = 240.0;
    let box_h = (box_w / ratio).clamp(110.0, 280.0);
    Column(
        Modifier::empty(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(5.0)),
        move || {
            match bytes.clone() {
                Some(raw) if !raw.is_empty() => {
                    let key = format!("photo-{}-{message_id}", chat.stable_key());
                    let request = ImageRequest::bytes(key, Arc::<[u8]>::from(raw.as_slice()));
                    AsyncImage(
                        request,
                        Some("Photo attachment".to_string()),
                        Modifier::empty()
                            .size_points(box_w, box_h)
                            .rounded_corners(10.0)
                            .clip_to_bounds(),
                        ContentScale::Crop,
                        move || PhotoPlaceholder("Loading photo…", box_w, box_h, palette),
                        move |_| PhotoPlaceholder("Photo unavailable", box_w, box_h, palette),
                    );
                }
                _ => {
                    let dim = if width > 0 && height > 0 {
                        format!("🖼 Photo · {width}×{height}")
                    } else {
                        "🖼 Photo".to_string()
                    };
                    Box(
                        Modifier::empty()
                            .size_points(box_w, box_h.min(140.0))
                            .background(palette.code_bg)
                            .rounded_corners(10.0),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            Text(
                                dim.clone(),
                                Modifier::empty(),
                                text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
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
fn PhotoPlaceholder(label: &'static str, width: f32, height: f32, palette: CrangramPalette) {
    Box(
        Modifier::empty()
            .size_points(width, height)
            .background(palette.code_bg)
            .rounded_corners(10.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            Text(
                label,
                Modifier::empty(),
                text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
            );
        },
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "voice note view receives chat id, message id, playback state, waveform, and palette"
)]
#[composable]
fn VoiceNoteAttachment(
    chat: ChatId,
    message_id: i64,
    duration_secs: i32,
    waveform: Vec<f32>,
    playing: bool,
    progress: f32,
    outgoing: bool,
    palette: CrangramPalette,
    dispatch: Dispatch,
) {
    let active_bar = if outgoing {
        palette.text_primary
    } else {
        palette.accent
    };
    let idle_bar = if outgoing {
        palette.bubble_out_meta
    } else {
        palette.text_muted
    };
    let clamped_progress = progress.clamp(0.0, 1.0);
    let dur_label = format_duration(duration_secs.max(0) as u32);
    Row(
        Modifier::empty().width_in(190.0, 250.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let d = dispatch.clone();
            IconChip(
                if playing { "❚❚" } else { "▶" }.to_string(),
                palette.accent,
                palette.text_on_accent,
                38.0,
                move || {
                    d.send(ClientCommand::ToggleVoicePlayback { chat, message_id });
                },
            );
            let bars_col = waveform.clone();
            let dur_col = dur_label.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                move || {
                    let bars = bars_col.clone();
                    Canvas(
                        Modifier::empty().fill_max_width().height(24.0),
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
                                    cranpose::prelude::CornerRadii::uniform(bar_w * 0.5),
                                );
                            }
                        },
                    );
                    Text(
                        dur_col.clone(),
                        Modifier::empty(),
                        text_style(11.0, FontWeight::MEDIUM, idle_bar),
                    );
                },
            );
        },
    );
}

#[composable]
fn DocumentAttachment(
    file_name: String,
    mime_type: String,
    size_bytes: i64,
    downloaded: bool,
    palette: CrangramPalette,
) {
    let meta = format!(
        "{} · {} · {}",
        format_bytes(size_bytes),
        if mime_type.is_empty() {
            "file"
        } else {
            mime_type.as_str()
        },
        if downloaded { "Saved" } else { "Download" }
    );
    Row(
        Modifier::empty()
            .width_in(200.0, 280.0)
            .background(palette.code_bg)
            .rounded_corners(10.0)
            .padding(10.0),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Box(
                Modifier::empty()
                    .size_points(40.0, 40.0)
                    .background(palette.accent_soft)
                    .rounded_corners(20.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        if downloaded { "✓" } else { "📄" },
                        Modifier::empty(),
                        text_style(17.0, FontWeight::BOLD, palette.accent),
                    );
                },
            );
            let name_col = file_name.clone();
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
                        text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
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
fn StickerAttachment(alt: String, animated: bool, palette: CrangramPalette) {
    Column(
        Modifier::empty().padding(4.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
        move || {
            Text(
                alt.clone(),
                Modifier::empty(),
                text_style(52.0, FontWeight::NORMAL, palette.text_primary),
            );
            if animated {
                Text(
                    "ANIMATED",
                    Modifier::empty()
                        .background(palette.accent_soft)
                        .rounded_corners(6.0)
                        .padding_symmetric(6.0, 1.0),
                    text_style(9.5, FontWeight::BOLD, palette.accent),
                );
            }
        },
    );
}

#[composable]
fn GeoPointAttachment(lat: f64, lon: f64, palette: CrangramPalette) {
    let uri = local_uri_handler().current();
    let maps_url = format!("https://maps.google.com/?q={lat:.5},{lon:.5}");
    Column(
        Modifier::empty()
            .background(palette.code_bg)
            .rounded_corners(10.0)
            .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                format!("📍 {lat:.5}, {lon:.5}"),
                Modifier::empty(),
                text_style(13.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            let url = maps_url.clone();
            let u = Rc::clone(&uri);
            Text(
                "Open in Maps",
                Modifier::empty().clickable(move |_: Point| {
                    if let Err(err) = u.open_uri(&url) {
                        log::warn!("failed to open geo URL: {err}");
                    }
                }),
                link_style(12.0, palette.accent),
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
    dispatch: Dispatch,
) {
    if reactions.is_empty() {
        return;
    }
    Row(
        Modifier::empty(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            for reaction in &reactions {
                let emoji = reaction.emoji.clone();
                let emoji_click = emoji.clone();
                let chosen = reaction.chosen;
                let count = reaction.count;
                let d = dispatch.clone();
                Row(
                    Modifier::empty()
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
                            d.send(ClientCommand::ToggleReaction {
                                chat,
                                message_id,
                                emoji: emoji_click.clone(),
                            });
                        })
                        .padding_symmetric(7.0, 2.0),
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
                                    palette.accent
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
