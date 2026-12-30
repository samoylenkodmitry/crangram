// Liquid Glass bubble cards, composer 1x toggle, and fullscreen restricted viewer for
// one-time voice/video messages and view-once / self-destructing photos (`M21`).

use crangram_client::{
    ChatId, EphemeralMediaKind, EphemeralMediaLifecycle, EphemeralMediaMode, EphemeralMediaSummary,
    EphemeralMediaViewer,
};
use cranpose::{
    liquid::LiquidSlider,
    prelude::{
        Alignment, AsyncImage, Box, BoxSpec, Brush, Canvas, Column, ColumnSpec, ContentScale,
        CornerRadii, HorizontalAlignment, LinearArrangement, Modifier, Point, Rect,
        RoundedCornerShape, Row, RowSpec, Size, Text, TextWithOptions, VerticalAlignment,
        composable,
    },
    text::FontWeight,
    widgets::CircularProgressIndicator,
};
use cranpose_coroflow::Handle;
use cranpose_services::ImageRequest;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, GlassHairline, PillButton, content_image_key, format_duration,
        glass_modal_modifier, single_line_options,
    },
};

#[derive(Clone, PartialEq)]
pub(crate) struct EphemeralBubbleData {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) outgoing: bool,
    pub(crate) summary: EphemeralMediaSummary,
}

#[composable]
pub(crate) fn EphemeralMediaBubbleCard(
    data: EphemeralBubbleData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let EphemeralBubbleData {
        chat,
        message_id,
        outgoing,
        summary,
    } = data;
    let is_expired = summary.lifecycle == EphemeralMediaLifecycle::Expired;
    let is_loading = summary.lifecycle == EphemeralMediaLifecycle::Loading;
    let is_active = summary.lifecycle == EphemeralMediaLifecycle::Active;
    let can_open = !outgoing && summary.lifecycle == EphemeralMediaLifecycle::Unopened;

    let title = summary.kind.title(summary.mode);
    let subtitle = if is_expired {
        if outgoing && summary.opened_by_recipient {
            match summary.kind {
                EphemeralMediaKind::VoiceNote => "Listened".to_owned(),
                EphemeralMediaKind::Photo | EphemeralMediaKind::Video { .. } => "Opened".to_owned(),
            }
        } else {
            "Expired".to_owned()
        }
    } else if is_loading {
        "Loading one-time media…".to_owned()
    } else if is_active {
        "Viewing now…".to_owned()
    } else if outgoing {
        format!("Sent · {}", summary.mode.short_label())
    } else {
        match summary.kind {
            EphemeralMediaKind::Photo => "Tap to view once".to_owned(),
            EphemeralMediaKind::VoiceNote => {
                if summary.duration_secs > 0 {
                    format!(
                        "Tap to listen once · {}",
                        format_duration(u32::try_from(summary.duration_secs).unwrap_or(0))
                    )
                } else {
                    "Tap to listen once".to_owned()
                }
            }
            EphemeralMediaKind::Video { .. } => {
                if summary.duration_secs > 0 {
                    format!(
                        "Tap to watch once · {}",
                        format_duration(u32::try_from(summary.duration_secs).unwrap_or(0))
                    )
                } else {
                    "Tap to watch once".to_owned()
                }
            }
        }
    };

    let badge_text = summary.mode.short_label();
    let card_bg = if is_expired {
        palette.surface.with_alpha(0.35)
    } else if outgoing {
        palette.bubble_out_reply_bg
    } else {
        palette.accent_soft
    };
    let card_border = if is_expired {
        palette.divider.with_alpha(0.4)
    } else {
        palette.accent.with_alpha(0.45)
    };
    let title_color = if is_expired {
        palette.text_secondary
    } else {
        palette.text_primary
    };
    let subtitle_color = if is_expired {
        palette.text_secondary
    } else {
        palette.accent_text
    };
    let tag = if is_expired {
        format!("ephemeral-expired-{message_id}")
    } else {
        format!("ephemeral-card-{message_id}")
    };

    let mut card_mod = Modifier::empty()
        .fill_max_width()
        .rounded_corners(12.0)
        .background(card_bg)
        .border(1.0, card_border, RoundedCornerShape::uniform(12.0))
        .padding_symmetric(10.0, 8.0)
        .test_tag(tag);
    if can_open {
        card_mod = card_mod.clickable(move |_: Point| {
            vm.get().on_open_ephemeral_media(chat, message_id);
        });
    }

    Row(
        card_mod,
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let badge_for_box = badge_text.clone();
            let sub_for_col = subtitle.clone();
            let badge_bg = if is_expired {
                palette.surface_elevated
            } else {
                palette.accent
            };
            let badge_fg = if is_expired {
                palette.text_secondary
            } else {
                palette.text_on_accent
            };
            Box(
                Modifier::empty()
                    .size_points(34.0, 34.0)
                    .rounded_corners(17.0)
                    .background(badge_bg),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    if is_loading {
                        CircularProgressIndicator(
                            Modifier::empty().size_points(18.0, 18.0),
                            badge_fg,
                            2.0,
                        );
                    } else {
                        Text(
                            badge_for_box.clone(),
                            Modifier::empty(),
                            text_style(12.0, FontWeight::BOLD, badge_fg),
                        );
                    }
                },
            );

            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        title,
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, title_color),
                        single_line_options(),
                    );
                    TextWithOptions(
                        sub_for_col.clone(),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::MEDIUM, subtitle_color),
                        single_line_options(),
                    );
                },
            );

            let icon = match summary.kind {
                EphemeralMediaKind::Photo => IconKind::Photo,
                EphemeralMediaKind::VoiceNote => IconKind::Mic,
                EphemeralMediaKind::Video { .. } => IconKind::Video,
            };
            VectorIcon(
                icon,
                if is_expired {
                    palette.text_secondary
                } else {
                    palette.accent_text
                },
                16.0,
            );
        },
    );
}

#[composable]
pub(crate) fn PhotoExpiryChoices(
    vm: Handle<ChatViewModel>,
    mode: EphemeralMediaMode,
    palette: CrangramPalette,
) {
    use EphemeralMediaMode::{Standard, TimedSecs, ViewOnce};
    let timed = matches!(mode, TimedSecs(_));
    let once = mode == ViewOnce;
    PillButton(
        "View once".to_owned(),
        if once {
            palette.accent
        } else {
            palette.surface_elevated
        },
        if once {
            palette.text_on_accent
        } else {
            palette.text_primary
        },
        Modifier::empty().test_tag("composer-ephemeral-toggle"),
        move || vm.get().on_set_photo_expiry(ViewOnce),
    );
    if mode.is_ephemeral() {
        PillButton(
            if timed {
                format!("Timer {}", mode.short_label())
            } else {
                "Timer".to_owned()
            },
            if timed {
                palette.accent
            } else {
                palette.surface_elevated
            },
            if timed {
                palette.text_on_accent
            } else {
                palette.text_primary
            },
            Modifier::empty().test_tag("composer-photo-timer"),
            move || {
                vm.get().on_set_photo_expiry(if timed {
                    mode
                } else {
                    TimedSecs(crangram_client::MIN_EPHEMERAL_TIMED_SECS)
                });
            },
        );
        PillButton(
            "Off".to_owned(),
            palette.surface_elevated,
            palette.text_primary,
            Modifier::empty().test_tag("composer-photo-expiry-off"),
            move || vm.get().on_set_photo_expiry(Standard),
        );
    }
}

#[composable]
pub(crate) fn PhotoExpirySlider(vm: Handle<ChatViewModel>, seconds: i32) {
    // The private media picker offers up to 30 s. Received messages can carry a longer TTL.
    const MIN: i32 = crangram_client::MIN_EPHEMERAL_TIMED_SECS;
    const SPAN: f32 = (30 - MIN) as f32;
    LiquidSlider(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(16.0, 6.0)
            .content_description(format!("Photo timer, {seconds}s"))
            .test_tag("composer-photo-duration"),
        (seconds - MIN) as f32 / SPAN,
        move |position| {
            let seconds = MIN + (position.clamp(0.0, 1.0) * SPAN).round() as i32;
            vm.get()
                .on_set_photo_expiry(EphemeralMediaMode::TimedSecs(seconds));
        },
    );
}

#[composable]
pub(crate) fn EphemeralVoiceTogglePill(
    mode: EphemeralMediaMode,
    palette: CrangramPalette,
    on_toggle: Callback,
) {
    let active = mode.is_ephemeral();
    let bg = if active {
        palette.accent
    } else {
        palette.surface
    };
    let fg = if active {
        palette.text_on_accent
    } else {
        palette.text_secondary
    };
    PillButton(
        if active {
            "1x On".to_owned()
        } else {
            "1x".to_owned()
        },
        bg,
        fg,
        Modifier::empty().test_tag("voice-ephemeral-toggle"),
        move || on_toggle.call(),
    );
}

#[composable]
pub(crate) fn EphemeralMediaViewerModal(
    viewer: EphemeralMediaViewer,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let chat = viewer.chat;
    let message_id = viewer.message_id;
    let kind = viewer.kind;
    let mode = viewer.mode;
    let sender_name = viewer.sender_name.clone();
    let badge_label = match viewer.remaining_secs {
        Some(secs) => format!("{secs}s remaining"),
        None => "1x View once".to_owned(),
    };
    let loading = viewer.loading;
    let error = viewer.error.clone();
    let media_bytes = viewer.media_bytes.clone();
    let duration_secs = viewer.duration_secs;
    let waveform = viewer.waveform.clone();
    let caption = viewer.caption.clone();
    let progress = viewer.playback_progress.clamp(0.0, 1.0);

    Box(
        Modifier::empty()
            .fill_max_size()
            .background(palette.scrim)
            .padding(16.0)
            .test_tag("ephemeral-viewer-modal"),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let sender_inner = sender_name.clone();
            let badge_inner = badge_label.clone();
            let error_inner = error.clone();
            let bytes_inner = media_bytes.clone();
            let wf_inner = waveform.clone();
            let caption_inner = caption.clone();
            Column(
                glass_modal_modifier(Modifier::empty().width_in(280.0, 460.0), 22.0, palette)
                    .padding(16.0),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(12.0))
                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                move || {
                    let sender_row = sender_inner.clone();
                    let badge_row = badge_inner.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let sender_col = sender_row.clone();
                            let badge_col = badge_row.clone();
                            Column(
                                Modifier::empty().weight(1.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                                move || {
                                    TextWithOptions(
                                        if sender_col.is_empty() {
                                            kind.title(mode).to_owned()
                                        } else {
                                            sender_col.clone()
                                        },
                                        Modifier::empty(),
                                        text_style(15.0, FontWeight::BOLD, palette.text_primary),
                                        single_line_options(),
                                    );
                                    TextWithOptions(
                                        badge_col.clone(),
                                        Modifier::empty().test_tag("ephemeral-viewer-badge"),
                                        text_style(
                                            12.0,
                                            FontWeight::SEMI_BOLD,
                                            palette.accent_text,
                                        ),
                                        single_line_options(),
                                    );
                                },
                            );
                            Box(
                                Modifier::empty().test_tag("ephemeral-viewer-close"),
                                BoxSpec::new(),
                                move || {
                                    VectorIconButton(
                                        IconKind::Close,
                                        IconButtonSpec::round(
                                            palette.surface_elevated,
                                            palette.text_primary,
                                            34.0,
                                        ),
                                        move || vm.get().on_close_ephemeral_media(),
                                    );
                                },
                            );
                        },
                    );

                    GlassHairline(palette, 0.0, 0.0);

                    if loading {
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_symmetric(12.0, 32.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(10.0))
                                .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                            move || {
                                CircularProgressIndicator(
                                    Modifier::empty().size_points(28.0, 28.0),
                                    palette.accent,
                                    3.0,
                                );
                                Text(
                                    "Loading one-time media…",
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                                );
                            },
                        );
                    } else if let Some(err_text) = error_inner.clone() {
                        Column(
                            Modifier::empty()
                                .fill_max_width()
                                .padding_symmetric(12.0, 24.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(10.0))
                                .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                            move || {
                                Text(
                                    err_text.clone(),
                                    Modifier::empty(),
                                    text_style(13.5, FontWeight::MEDIUM, palette.danger_red),
                                );
                                PillButton(
                                    "Close".to_owned(),
                                    palette.surface_elevated,
                                    palette.text_primary,
                                    Modifier::empty(),
                                    move || vm.get().on_close_ephemeral_media(),
                                );
                            },
                        );
                    } else {
                        match kind {
                            EphemeralMediaKind::Photo => {
                                let preview_bytes = bytes_inner.clone();
                                Box(
                                    Modifier::empty()
                                        .fill_max_width()
                                        .height(260.0)
                                        .rounded_corners(14.0)
                                        .background(palette.surface)
                                        .clip_to_bounds()
                                        .test_tag("ephemeral-viewer-photo"),
                                    BoxSpec::new().content_alignment(Alignment::CENTER),
                                    move || {
                                        if let Some(raw) = preview_bytes.clone()
                                            && !raw.is_empty()
                                        {
                                            let prefix = format!(
                                                "ephemeral-{}-{message_id}",
                                                chat.stable_key()
                                            );
                                            let req = ImageRequest::bytes(
                                                content_image_key(&prefix, &raw),
                                                raw.to_arc(),
                                            );
                                            AsyncImage(
                                                req,
                                                Some("View-once photo".to_owned()),
                                                Modifier::empty().fill_max_size(),
                                                ContentScale::Fit,
                                                move || {
                                                    Text(
                                                        "View-once photo ready",
                                                        Modifier::empty(),
                                                        text_style(
                                                            13.0,
                                                            FontWeight::MEDIUM,
                                                            palette.text_secondary,
                                                        ),
                                                    );
                                                },
                                                move |_| {
                                                    Text(
                                                        "View-once photo ready",
                                                        Modifier::empty(),
                                                        text_style(
                                                            13.0,
                                                            FontWeight::MEDIUM,
                                                            palette.text_secondary,
                                                        ),
                                                    );
                                                },
                                            );
                                        }
                                    },
                                );
                            }
                            EphemeralMediaKind::VoiceNote => {
                                EphemeralAudioPlayerCard(
                                    EphemeralPlaybackData {
                                        chat,
                                        message_id,
                                        title: "One-time voice message",
                                        duration_secs,
                                        progress,
                                        waveform: wf_inner.clone(),
                                        is_round_video: false,
                                    },
                                    palette,
                                    vm,
                                );
                            }
                            EphemeralMediaKind::Video { is_round } => {
                                EphemeralAudioPlayerCard(
                                    EphemeralPlaybackData {
                                        chat,
                                        message_id,
                                        title: if is_round {
                                            "One-time video message"
                                        } else {
                                            "View-once video"
                                        },
                                        duration_secs,
                                        progress,
                                        waveform: Vec::new(),
                                        is_round_video: is_round,
                                    },
                                    palette,
                                    vm,
                                );
                            }
                        }

                        if !caption_inner.is_empty() {
                            Text(
                                caption_inner.clone(),
                                Modifier::empty().fill_max_width(),
                                text_style(13.5, FontWeight::NORMAL, palette.text_primary),
                            );
                        }

                        Text(
                            "Protected one-time content · Saving and forwarding are disabled",
                            Modifier::empty(),
                            text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                        );
                    }
                },
            );
        },
    );
}

#[derive(Clone, PartialEq)]
struct EphemeralPlaybackData {
    chat: ChatId,
    message_id: i64,
    title: &'static str,
    duration_secs: i32,
    progress: f32,
    waveform: Vec<f32>,
    is_round_video: bool,
}

#[composable]
fn EphemeralAudioPlayerCard(
    data: EphemeralPlaybackData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let chat = data.chat;
    let message_id = data.message_id;
    let progress = data.progress;
    let duration_secs = data.duration_secs;
    let is_round = data.is_round_video;
    let waveform = data.waveform;

    Column(
        Modifier::empty()
            .fill_max_width()
            .rounded_corners(14.0)
            .background(palette.surface)
            .padding(16.0)
            .test_tag("ephemeral-viewer-playback"),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(12.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            if is_round {
                Box(
                    Modifier::empty()
                        .size_points(160.0, 160.0)
                        .rounded_corners(80.0)
                        .background(palette.accent_soft)
                        .border(2.0, palette.accent, RoundedCornerShape::uniform(80.0)),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        VectorIcon(IconKind::Video, palette.accent_text, 44.0);
                    },
                );
            }
            Text(
                data.title,
                Modifier::empty(),
                text_style(14.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            if duration_secs > 0 {
                Text(
                    format_duration(u32::try_from(duration_secs).unwrap_or(0)),
                    Modifier::empty(),
                    text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                );
            }
            let wf_bars = waveform.clone();
            Canvas(
                Modifier::empty().fill_max_width().height(28.0),
                move |scope| {
                    let size = scope.size();
                    if wf_bars.is_empty() {
                        let radii = CornerRadii::uniform(4.0);
                        scope.draw_round_rect(Brush::solid(palette.surface_elevated), radii);
                        let fill_w = size.width * progress;
                        if fill_w > 0.0 {
                            scope.draw_round_rect_at(
                                Rect::from_origin_size(
                                    Point { x: 0.0, y: 0.0 },
                                    Size {
                                        width: fill_w,
                                        height: size.height,
                                    },
                                ),
                                Brush::solid(palette.accent),
                                radii,
                            );
                        }
                    } else {
                        let count = wf_bars.len().max(1) as f32;
                        let step = size.width / count;
                        let bar_w = (step * 0.65).max(2.0);
                        for (idx, &amp) in wf_bars.iter().enumerate() {
                            let frac = (idx as f32 + 0.5) / count;
                            let h = (size.height * amp.clamp(0.15, 1.0)).max(4.0);
                            let y = (size.height - h) * 0.5;
                            let color = if frac <= progress {
                                palette.accent
                            } else {
                                palette.text_secondary.with_alpha(0.4)
                            };
                            scope.draw_round_rect_at(
                                Rect::from_origin_size(
                                    Point {
                                        x: idx as f32 * step,
                                        y,
                                    },
                                    Size {
                                        width: bar_w,
                                        height: h,
                                    },
                                ),
                                Brush::solid(color),
                                CornerRadii::uniform(bar_w * 0.5),
                            );
                        }
                    }
                },
            );

            PillButton(
                "Finish & Expire".to_owned(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty().test_tag("ephemeral-finish-playback"),
                move || vm.get().on_finish_ephemeral_playback(chat, message_id),
            );
        },
    );
}
