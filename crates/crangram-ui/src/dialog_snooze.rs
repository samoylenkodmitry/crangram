//! Timed mute snooze selector and archived unread-mentions alert strip (`D04`).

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
    let badge = mute_until.and_then(format_snooze_label_now);
    Column(
        Modifier::empty()
            .fill_max_width()
            .padding_symmetric(6.0, 4.0)
            .test_tag("dialog-snooze-section"),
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
                            Modifier::empty().test_tag("dialog-snooze-badge"),
                            text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }
                },
            );

            SnoozeRow(
                chat_id,
                &[
                    ("1h", SnoozeDuration::OneHour, "dialog-snooze-1h"),
                    ("8h", SnoozeDuration::EightHours, "dialog-snooze-8h"),
                    ("2d", SnoozeDuration::TwoDays, "dialog-snooze-2d"),
                ],
                palette,
                on_dismiss.clone(),
                vm,
            );
            SnoozeRow(
                chat_id,
                &[
                    ("Forever", SnoozeDuration::Forever, "dialog-snooze-forever"),
                    ("Unmute", SnoozeDuration::Off, "dialog-snooze-off"),
                ],
                palette,
                on_dismiss.clone(),
                vm,
            );
        },
    );
}

#[composable]
fn SnoozeRow(
    chat_id: ChatId,
    presets: &[(&'static str, SnoozeDuration, &'static str)],
    palette: CrangramPalette,
    on_dismiss: Callback,
    vm: Handle<DialogListViewModel>,
) {
    let entries: Vec<_> = presets.to_vec();
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            for &(label, duration, tag) in &entries {
                let done = on_dismiss.clone();
                PillButton(
                    label.to_owned(),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty().test_tag(tag),
                    move || {
                        vm.get().on_snooze(chat_id, duration);
                        done.call();
                    },
                );
            }
        },
    );
}
