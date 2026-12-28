//! Calendar and wheel selection for both the composer and existing scheduled messages.

use crangram_client::{schedule_now, scheduled_timestamp};
use cranpose::{
    liquid::{
        CalendarDate, LiquidDatePicker, LiquidTheme, LiquidThemeSpec, LiquidTimePicker, SchemeMode,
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
    ViewModelStoreOwner(move || {
        crate::glass::GlassDialog(
            DialogSpec::default().with_alignment(Alignment::CENTER),
            move |_| on_cancel(),
            move || {
                let scheme = if palette.is_dark {
                    SchemeMode::Dark
                } else {
                    SchemeMode::Light
                };
                LiquidTheme(
                    LiquidThemeSpec::system_with_accent(scheme, palette.accent),
                    move || {
                        PickerBody(initial, palette, on_cancel, on_pick);
                    },
                );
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
        || {
            // Use the first whole minute outside Telegram's immediate-send window.
            let next = (now.div_euclid(MINUTE) + 1) * MINUTE;
            if scheduled_timestamp(next, now).is_some() {
                next
            } else {
                next + MINUTE
            }
        },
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
