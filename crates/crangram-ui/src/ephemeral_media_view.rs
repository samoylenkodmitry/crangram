// Liquid Glass bubble cards, composer 1x toggle, and fullscreen restricted viewer for
// one-time voice/video messages and view-once / self-destructing photos (`M21`).

mod photo;
#[cfg(feature = "video")]
mod playback;

use crangram_client::{
    ChatId, EphemeralMediaKind, EphemeralMediaLifecycle, EphemeralMediaMode, EphemeralMediaSummary,
    EphemeralMediaViewer,
};
use cranpose::{
    liquid::LiquidSlider,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, HorizontalAlignment, LinearArrangement,
        Modifier, Point, RoundedCornerShape, Row, RowSpec, ScrollState, Text, TextWithOptions,
        VerticalAlignment, composable, key, remember,
    },
    text::FontWeight,
    widgets::{CircularProgressIndicator, DialogSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, GlassHairline, PillButton, format_duration, glass_modal_modifier,
        single_line_options,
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
    let supported = cfg!(feature = "video") || summary.kind == EphemeralMediaKind::Photo;
    let can_open = supported && !outgoing && summary.lifecycle == EphemeralMediaLifecycle::Unopened;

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
    } else if !supported {
        "Playback unavailable in this build · Unopened".to_owned()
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
    let (chat, message_id) = (viewer.chat, viewer.message_id);
    key((chat, message_id), move || {
        let current = viewer.clone();
        crate::glass::GlassDialog(
            DialogSpec::default().with_alignment(Alignment::CENTER),
            move |_| vm.get().on_close_ephemeral_media(chat, message_id),
            move || ViewerBody(current.clone(), palette, vm),
        );
    });
}

#[composable]
fn ViewerBody(viewer: EphemeralMediaViewer, palette: CrangramPalette, vm: Handle<ChatViewModel>) {
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let kind = viewer.kind;
    let (chat, message_id) = (viewer.chat, viewer.message_id);
    let mode = viewer.mode;
    let badge_label = match viewer.remaining_secs {
        Some(secs) => format!("{secs}s remaining"),
        None => "1x View once".to_owned(),
    };
    let viewer = std::rc::Rc::new(viewer);
    Box(
        Modifier::empty()
            .fill_max_size()
            .padding(16.0)
            .test_tag("ephemeral-viewer-modal"),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let viewer = std::rc::Rc::clone(&viewer);
            let badge_inner = badge_label.clone();
            Column(
                glass_modal_modifier(Modifier::empty().width_in(280.0, 460.0), 22.0, palette)
                    .vertical_scroll(scroll, false)
                    .padding(16.0),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(12.0))
                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                move || {
                    let sender_row = viewer.sender_name.clone();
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
                                        move || vm.get().on_close_ephemeral_media(chat, message_id),
                                    );
                                },
                            );
                        },
                    );

                    GlassHairline(palette, 0.0, 0.0);

                    if viewer.loading {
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
                    } else if let Some(err_text) = viewer.error.clone() {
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
                                    "Retry".to_owned(),
                                    palette.accent,
                                    palette.accent_text,
                                    Modifier::empty().test_tag("ephemeral-viewer-retry"),
                                    move || vm.get().on_open_ephemeral_media(chat, message_id),
                                );
                            },
                        );
                    } else {
                        if let Some(raw) = viewer
                            .media_bytes
                            .as_ref()
                            .filter(|bytes| !bytes.is_empty())
                        {
                            match kind {
                                EphemeralMediaKind::Photo => {
                                    photo::EphemeralPhoto(raw.clone(), palette)
                                }
                                EphemeralMediaKind::VoiceNote
                                | EphemeralMediaKind::Video { .. } => {
                                    #[cfg(feature = "video")]
                                    playback::EphemeralNote(&viewer, raw.clone(), palette, vm);
                                    #[cfg(not(feature = "video"))]
                                    Text(
                                        "Playback unavailable in this build",
                                        Modifier::empty(),
                                        text_style(13.0, FontWeight::MEDIUM, palette.danger_red),
                                    );
                                }
                            }
                        } else {
                            Text(
                                "This media is empty",
                                Modifier::empty(),
                                text_style(13.0, FontWeight::MEDIUM, palette.danger_red),
                            );
                        }

                        if !viewer.caption.is_empty() {
                            Text(
                                viewer.caption.clone(),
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
