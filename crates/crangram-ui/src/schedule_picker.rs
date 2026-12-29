//! Calendar and wheel selection for both the composer and existing scheduled messages.

use crangram_client::{HistoryDay, schedule_now, scheduled_timestamp};
use cranpose::{
    liquid::{
        CalendarDate, LiquidDatePicker, LiquidTheme, LiquidTimePicker,
        rememberLiquidDatePickerState, rememberLiquidTimePickerState,
    },
    prelude::{
        Alignment, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, ScrollState,
        Text, composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::ViewModelStoreOwner;

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::PillButton,
};

const MINUTE: i64 = 60;
const HOUR: i64 = MINUTE * 60;
const DAY: i64 = HOUR * 24;

fn parts(seconds: i64) -> (CalendarDate, u8, u8) {
    let clock = seconds.rem_euclid(DAY);
    (
        CalendarDate::from_unix_days(seconds.div_euclid(DAY)),
        (clock / HOUR) as u8,
        ((clock % HOUR) / MINUTE) as u8,
    )
}

fn label(day: CalendarDate, hour: u8, minute: u8) -> String {
    format!(
        "{:04}-{:02}-{:02} {hour:02}:{minute:02} UTC",
        day.year, day.month, day.day
    )
}

pub(crate) fn delivery_label(timestamp: i32) -> String {
    let (day, hour, minute) = parts(i64::from(timestamp));
    label(day, hour, minute)
}

#[composable]
pub(crate) fn SchedulePicker(
    initial: Option<i32>,
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    on_pick: impl Fn(i32) + Copy + 'static,
) {
    PickerDialog(palette, on_cancel, move || {
        PickerBody(initial, palette, on_cancel, on_pick);
    });
}

#[composable]
pub(crate) fn HistoryCalendar(
    initial: HistoryDay,
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    on_pick: impl Fn(HistoryDay) + Copy + 'static,
) {
    PickerDialog(palette, on_cancel, move || {
        let today = remember(|| parts(schedule_now()).0).with(|d| *d);
        let start = CalendarDate::from_unix_days(initial.unix_days());
        let calendar = rememberLiquidDatePickerState(Some(start), today);
        let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
        Column(
            crate::widgets::glass_modal_modifier(
                Modifier::empty()
                    .padding(10.0)
                    .width_in(0.0, 400.0)
                    .fill_max_width(),
                22.0,
                palette,
            )
            .vertical_scroll(scroll, false)
            .padding(12.0)
            .test_tag("history-calendar"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
            move || {
                let chosen = calendar
                    .selected()
                    .map(|d| d.unix_days())
                    .filter(|day| *day <= today.unix_days())
                    .and_then(HistoryDay::from_unix_days);
                Text(
                    "Jump to date",
                    Modifier::empty(),
                    text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                );
                LiquidDatePicker(calendar, today, Modifier::empty().fill_max_width());
                let subtitle = chosen.map_or_else(
                    || "Choose today or an earlier date".into(),
                    |day| {
                        let d = CalendarDate::from_unix_days(day.unix_days());
                        format!("{:04}-{:02}-{:02} UTC", d.year, d.month, d.day)
                    },
                );
                Text(
                    subtitle,
                    Modifier::empty(),
                    text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
                );
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().horizontal_arrangement(LinearArrangement::SpaceBetween),
                    move || {
                        PillButton(
                            "Cancel".into(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().test_tag("history-date-dismiss"),
                            on_cancel,
                        );
                        if let Some(day) = chosen {
                            PillButton(
                                "Jump".into(),
                                palette.accent,
                                palette.text_on_accent,
                                Modifier::empty().test_tag("history-date-apply"),
                                move || on_pick(day),
                            );
                        }
                    },
                );
            },
        );
    });
}

#[composable]
fn PickerDialog(
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    content: impl Fn() + Copy + 'static,
) {
    ViewModelStoreOwner(move || {
        crate::glass::GlassDialog(
            DialogSpec::default().with_alignment(Alignment::CENTER),
            move |_| on_cancel(),
            move || {
                LiquidTheme(palette.liquid_theme(), move || {
                    content();
                });
            },
        );
    });
}

#[composable]
fn PickerBody(
    initial: Option<i32>,
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    on_pick: impl Fn(i32) + Copy + 'static,
) {
    let now = remember(schedule_now).with(|now| *now);
    let today = parts(now).0;
    let (day, hour, minute) = parts(initial.map_or_else(
        // The minute after the next one, so that it is still ahead when the user confirms it.
        || (now.div_euclid(MINUTE) + 2) * MINUTE,
        i64::from,
    ));
    let calendar = rememberLiquidDatePickerState(Some(day), today);
    let time = rememberLiquidTimePickerState(hour, minute, None);
    let clock = rememberMutableStateOf(|| false);
    let invalid = rememberMutableStateOf(|| false);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    Column(
        Modifier::empty()
            .width_in(0.0, 400.0)
            .fill_max_width()
            .background(palette.sidebar_bg)
            .rounded_corners(18.0)
            .vertical_scroll(scroll, false)
            .padding(14.0)
            .test_tag("schedule-picker"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            let selected = calendar.selected();
            let title = selected.map_or_else(
                || "Choose a date".into(),
                |d| label(d, time.hour(), time.minute()),
            );
            Text(
                title,
                Modifier::empty(),
                text_style(16.0, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            if clock.get() {
                LiquidTimePicker(
                    time,
                    Modifier::empty().fill_max_width().test_tag("schedule-time"),
                );
            } else {
                LiquidDatePicker(
                    calendar,
                    today,
                    Modifier::empty().fill_max_width().test_tag("schedule-date"),
                );
            }
            if invalid.get() {
                Text(
                    "Choose a later date and time.",
                    Modifier::empty().test_tag("schedule-error"),
                    text_style(13.0, FontWeight::MEDIUM, palette.danger_red),
                );
            }

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpaceBetween),
                move || {
                    PillButton(
                        "Cancel".into(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty().test_tag("schedule-dismiss"),
                        on_cancel,
                    );
                    if clock.get() {
                        PillButton(
                            "Date".into(),
                            palette.surface,
                            palette.accent_text,
                            Modifier::empty().test_tag("schedule-back"),
                            move || clock.set(false),
                        );
                        PillButton(
                            "Set time".into(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty().test_tag("schedule-apply"),
                            move || {
                                let at = calendar.selected().and_then(|d| {
                                    let seconds = d.unix_days() * DAY
                                        + i64::from(time.hour()) * HOUR
                                        + i64::from(time.minute()) * MINUTE;
                                    scheduled_timestamp(seconds, schedule_now())
                                });
                                if let Some(ts) = at {
                                    on_pick(ts);
                                } else {
                                    invalid.set(true);
                                }
                            },
                        );
                    } else {
                        PillButton(
                            "Choose time".into(),
                            palette.accent_soft,
                            palette.accent_text,
                            Modifier::empty().test_tag("schedule-next"),
                            move || clock.set(true),
                        );
                    }
                },
            );
        },
    );
}
