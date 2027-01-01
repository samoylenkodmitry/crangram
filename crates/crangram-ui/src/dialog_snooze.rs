//! Timed mute snooze selector and archived unread-mentions alert strip (`D04`).

mod custom;
use std::sync::Arc;

use crangram_client::{ArchivedMentionSummary, ChatId, SnoozeDuration, format_snooze_label_now};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, TextWithOptions,
        VerticalAlignment, composable,
    },
    text::FontWeight,
};
use cranpose_coroflow::Handle;
pub(crate) use custom::CustomMute;

use crate::{
    icons::{IconKind, VectorIcon},
    presentation::DialogListViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, single_line_options},
};

#[composable]
pub(crate) fn ArchivedMentionsStrip(
    mentions: Arc<[ArchivedMentionSummary]>,
    palette: CrangramPalette,
    vm: Handle<DialogListViewModel>,
) {
    if mentions.is_empty() {
        return;
    }
    let total: u32 = mentions.iter().fold(0u32, |acc, item| {
        acc.saturating_add(item.unread_mentions_count)
    });
    let items = Arc::clone(&mentions);
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(12.0, 4.0)
            .test_tag("archived-mentions-strip"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Archive, palette.accent_text, 14.0);
                    Text(
                        format!(
                            "Archived · {total} unread mention{}",
                            if total == 1 { "" } else { "s" }
                        ),
                        Modifier::empty(),
                        text_style(12.0, FontWeight::SEMI_BOLD, palette.accent_text),
                    );
                },
            );
            for entry in items.iter().take(3).cloned() {
                let chat = entry.chat;
                let title = entry.title;
                let count = entry.unread_mentions_count;
                Row(
                    Modifier::empty()
                        .fill_max_width()
                        .background(palette.surface)
                        .rounded_corners(10.0)
                        .padding_symmetric(8.0, 4.0),
                    RowSpec::new()
                        .horizontal_arrangement(LinearArrangement::SpaceBetween)
                        .vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        TextWithOptions(
                            format!("{title} (@{count})"),
                            Modifier::empty().weight(1.0),
                            text_style(12.5, FontWeight::MEDIUM, palette.text_primary),
                            single_line_options(),
                        );
                        PillButton(
                            "Open".to_owned(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty()
                                .test_tag(format!("archived-mention-open-{}", chat.stable_key())),
                            move || vm.get().on_open_chat(chat),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn SnoozeChoicesSection(
    chat_id: ChatId,
    mute_until: Option<i32>,
    palette: CrangramPalette,
    on_dismiss: Callback,
    vm: Handle<DialogListViewModel>,
) {
    if chat_id.is_secret() {
        return;
    }
    cranpose::prelude::key(chat_id, move || {
        SnoozeControls(
            SnoozeSurface::Dialog,
            mute_until,
            palette,
            move |duration| {
                vm.get().on_snooze(chat_id, duration);
                on_dismiss.call();
            },
        )
    });
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SnoozeSurface {
    Dialog,
    Topic,
}

#[composable]
pub(crate) fn SnoozeControls(
    surface: SnoozeSurface,
    mute_until: Option<i32>,
    palette: CrangramPalette,
    on_select: impl Fn(SnoozeDuration) + Clone + 'static,
) {
    let prefix = match surface {
        SnoozeSurface::Dialog => "dialog-snooze",
        SnoozeSurface::Topic => "topic-snooze",
    };
    let badge = rememberMuteLabel(mute_until);
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(6.0, 4.0)
            .test_tag(format!("{prefix}-section")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let badge_hdr = badge.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Snooze",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                    );
                    if let Some(label) = badge_hdr.clone() {
                        Text(
                            label,
                            Modifier::empty().test_tag(format!("{prefix}-badge")),
                            text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }
                },
            );

            SnoozeRow(
                prefix,
                &[
                    ("1h", SnoozeDuration::OneHour, "1h"),
                    ("8h", SnoozeDuration::EightHours, "8h"),
                    ("2d", SnoozeDuration::TwoDays, "2d"),
                ],
                palette,
                on_select.clone(),
            );
            if surface == SnoozeSurface::Dialog {
                SnoozeRow(
                    prefix,
                    &[
                        ("Forever", SnoozeDuration::Forever, "forever"),
                        ("Unmute", SnoozeDuration::Off, "off"),
                    ],
                    palette,
                    on_select.clone(),
                );
            }
            let select = on_select.clone();
            CustomMute(prefix, palette, true, move |interval| {
                select(SnoozeDuration::Custom(interval))
            });
        },
    );
}

#[composable]
pub(crate) fn rememberMuteLabel(until: Option<i32>) -> Option<String> {
    let Some(until) = until.filter(|&time| time > 0) else {
        return None;
    };
    if until != i32::MAX && !crate::deadline::rememberBeforeDeadline(Some(i64::from(until))) {
        return None;
    }
    format_snooze_label_now(until)
}

#[composable]
fn SnoozeRow(
    prefix: &'static str,
    presets: &'static [(&'static str, SnoozeDuration, &'static str)],
    palette: CrangramPalette,
    on_select: impl Fn(SnoozeDuration) + Clone + 'static,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            for &(label, duration, tag) in presets {
                let select = on_select.clone();
                PillButton(
                    label.to_owned(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty()
                        .test_tag(format!("{prefix}-{tag}"))
                        .content_description(duration.label()),
                    move || select(duration),
                );
            }
        },
    );
}
