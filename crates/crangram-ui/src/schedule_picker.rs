//! Calendar and wheel selection for both the composer and existing scheduled messages.

use crangram_client::{HistoryDay, schedule_now, scheduled_timestamp};
use cranpose::{
    liquid::{
        CalendarDate, LiquidDatePicker, LiquidTheme, LiquidTimePicker,
        rememberLiquidDatePickerState, rememberLiquidTimePickerState,
    },
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, ScrollState, Text,
        VerticalAlignment, composable, key, remember, rememberKeyed, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner};
use cranpose_services::{
    LocalTimeResolution, format_utc_offset, local_utc_offset_secs, resolve_local_time,
    utc_to_local_secs,
};

use crate::{
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{Callback, PillButton, glass_modal_modifier},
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

fn label(timestamp: i64) -> String {
    let offset = local_utc_offset_secs(timestamp);
    wall_label(timestamp + i64::from(offset), offset)
}

fn wall_label(local: i64, offset: i32) -> String {
    let (day, hour, minute) = parts(local);
    format!(
        "{:04}-{:02}-{:02} {hour:02}:{minute:02} {}",
        day.year,
        day.month,
        day.day,
        format_utc_offset(offset)
    )
}

pub(crate) fn schedule_label(date: crangram_client::ScheduleDate) -> String {
    match date {
        crangram_client::ScheduleDate::At(at) => active_delivery_label(at),
        crangram_client::ScheduleDate::WhenOnline => "When online".to_owned(),
    }
}

// Queue rows and composer previews can stay composed during a trip to Settings.
pub(crate) fn active_delivery_label(timestamp: i32) -> String {
    let lifecycle = cranpose::prelude::local_lifecycle_state().current();
    rememberKeyed((timestamp, lifecycle), |(timestamp, _)| {
        delivery_label(*timestamp)
    })
}

pub(crate) fn previous_label(at: i32, offset: i32) -> Option<String> {
    let lifecycle = cranpose::prelude::local_lifecycle_state().current();
    rememberKeyed((at, offset, lifecycle), |_| {
        let at = i64::from(at);
        (local_utc_offset_secs(at) != offset)
            .then(|| format!("Originally {}", wall_label(at + i64::from(offset), offset)))
    })
}

pub(crate) fn delivery_label(timestamp: i32) -> String {
    label(i64::from(timestamp))
}

// Resolve the selected day, not the offset at the time the picker opened.
// During a repeated hour, keep the original occurrence until the user changes it.
fn occurrence(resolution: LocalTimeResolution, local: i64, preferred_offset: i64) -> Option<i64> {
    match resolution {
        LocalTimeResolution::Exact(at) => Some(at),
        LocalTimeResolution::Skipped { .. } => None,
        LocalTimeResolution::Ambiguous { earlier, later } => {
            Some(if local - later == preferred_offset {
                later
            } else {
                earlier
            })
        }
    }
}

#[composable]
pub(crate) fn SchedulePicker(
    initial: Option<i32>,
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    on_pick: impl Fn(i32) + Copy + 'static,
) {
    SchedulePickerAtOffset(initial, None, palette, on_cancel, on_pick);
}

#[composable]
pub(crate) fn SchedulePickerAtOffset(
    initial: Option<i32>,
    original_offset: Option<i32>,
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    on_pick: impl Fn(i32) + Copy + 'static,
) {
    PickerDialog(palette, on_cancel, move |panel| {
        PickerBody(panel, initial, original_offset, palette, on_cancel, on_pick);
    });
}

#[composable]
pub(crate) fn HistoryCalendar(
    owner: crate::calendar_days::CalendarOwner,
    initial: HistoryDay,
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    on_pick: impl Fn(HistoryDay) + Copy + 'static,
) {
    DayPicker(
        Some(owner),
        initial,
        palette,
        "Jump to date",
        "Jump",
        on_cancel,
        on_pick,
    );
}

#[composable]
pub(crate) fn DayPicker(
    owner: Option<crate::calendar_days::CalendarOwner>,
    initial: HistoryDay,
    palette: CrangramPalette,
    title: &'static str,
    action: &'static str,
    on_cancel: impl Fn() + Copy + 'static,
    on_pick: impl Fn(HistoryDay) + Copy + 'static,
) {
    PickerDialog(palette, on_cancel, move |panel| {
        let today = remember(|| parts(schedule_now()).0).with(|d| *d);
        let start = CalendarDate::from_unix_days(initial.unix_days());
        let calendar = rememberLiquidDatePickerState(Some(start), today);
        Column(
            panel.padding(12.0).test_tag("history-calendar"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
            move || {
                let chosen = calendar
                    .selected()
                    .map(|d| d.unix_days())
                    .filter(|day| *day <= today.unix_days())
                    .and_then(HistoryDay::from_unix_days);
                Text(
                    title,
                    Modifier::empty(),
                    text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                );
                if let Some(owner) = owner {
                    crate::calendar_days::CalendarDays(owner, calendar, today, palette);
                } else {
                    LiquidDatePicker(calendar, today, Modifier::empty().fill_max_width());
                }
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
                                action.into(),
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
pub(crate) fn PickerDialog(
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    content: impl Fn(Modifier) + Copy + 'static,
) {
    ViewModelStoreOwner(move || {
        crate::list_actions::ActionDialog(Callback::new(on_cancel), move |place| {
            LiquidTheme(palette.liquid_theme(), move || {
                let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
                let panel = glass_modal_modifier(
                    place.padding(10.0).width_in(0.0, 400.0).fill_max_width(),
                    22.0,
                    palette,
                );
                // The scrim must ignore taps on labels and disabled actions inside the sheet.
                content(panel.keep_taps().vertical_scroll(scroll, false));
            });
        });
    });
}

#[composable]
fn PickerBody(
    panel: Modifier,
    initial: Option<i32>,
    original_offset: Option<i32>,
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    on_pick: impl Fn(i32) + Copy + 'static,
) {
    let now = remember(schedule_now).with(|now| *now);
    let lifecycle = cranpose::prelude::local_lifecycle_state().current();
    let today = rememberKeyed(lifecycle, |_| parts(utc_to_local_secs(schedule_now())).0);
    let start = initial.map_or_else(
        // The minute after the next one, so that it is still ahead when the user confirms it.
        || (now.div_euclid(MINUTE) + 2) * MINUTE,
        i64::from,
    );
    let original_wall = remember(|| {
        let offset = original_offset.unwrap_or_else(|| local_utc_offset_secs(start));
        start + i64::from(offset)
    })
    .with(|local| *local);
    let seconds = original_wall.rem_euclid(MINUTE);
    let original_minute = original_wall - seconds;
    let (day, hour, minute) = parts(original_wall);
    let calendar = rememberLiquidDatePickerState(Some(day), today);
    let time = rememberLiquidTimePickerState(hour, minute, None);
    let clock = rememberMutableStateOf(|| false);
    let preferred = rememberMutableStateOf(|| original_wall - start);
    let invalid = rememberMutableStateOf(|| None::<i64>);
    Column(
        panel.padding(14.0).test_tag("schedule-picker"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
        move || {
            let wall = calendar.selected().map(|d| {
                d.unix_days() * DAY
                    + i64::from(time.hour()) * HOUR
                    + i64::from(time.minute()) * MINUTE
            });
            // A lifecycle change refreshes the device rules without replacing the
            // interpretation that the user saw when selecting this wall minute.
            let displayed = key((wall, std::mem::discriminant(&lifecycle)), || {
                rememberMutableStateOf(|| wall.map(resolve_local_time))
            });
            let resolution = displayed.get();
            let first = rememberKeyed(wall, |_| resolution);
            let choice =
                |rules: Option<LocalTimeResolution>| occurrence(rules?, wall?, preferred.get());
            let at = choice(resolution);
            // A confirmed row may first reopen after the process and time zone both changed.
            let original = start - seconds;
            let original_moved = wall == Some(original_minute)
                && match resolution {
                    Some(LocalTimeResolution::Exact(at)) => at != original,
                    Some(LocalTimeResolution::Ambiguous { earlier, later }) => {
                        earlier != original && later != original
                    }
                    Some(LocalTimeResolution::Skipped { .. }) => true,
                    None => false,
                };
            let previous = if original_moved {
                Some(original)
            } else {
                choice(first)
            };
            let changed = original_moved || first != resolution;
            let skipped = matches!(resolution, Some(LocalTimeResolution::Skipped { .. }));
            let title = wall.zip(at).map_or_else(
                || {
                    if skipped {
                        "This time does not exist on this date.".into()
                    } else {
                        "Choose a date".into()
                    }
                },
                |(local, utc)| wall_label(local, (local - utc) as i32),
            );
            Text(
                title,
                Modifier::empty().test_tag(if skipped {
                    "schedule-skipped"
                } else {
                    "schedule-label"
                }),
                text_style(
                    16.0,
                    FontWeight::SEMI_BOLD,
                    if skipped {
                        palette.danger_red
                    } else {
                        palette.text_primary
                    },
                ),
            );
            if let (Some(local), Some(LocalTimeResolution::Ambiguous { earlier, later })) =
                (wall, resolution)
            {
                let (other, tag) = if at == Some(later) {
                    (earlier, "schedule-earlier")
                } else {
                    (later, "schedule-later")
                };
                PillButton(
                    format!("Use {} instead", format_utc_offset((local - other) as i32)),
                    palette.surface,
                    palette.accent_text,
                    Modifier::empty().test_tag(tag),
                    move || preferred.set(local - other),
                );
            }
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
            if changed {
                Text(
                    if original_moved {
                        format!(
                            "Time zone changed. Originally {}",
                            wall_label(original_wall, (original_wall - start) as i32)
                        )
                    } else {
                        "Time zone changed. Check the new time.".to_owned()
                    },
                    Modifier::empty().test_tag("schedule-zone-change"),
                    text_style(13.0, FontWeight::MEDIUM, palette.danger_red),
                );
                if let Some(utc) = previous.filter(|&utc| Some(utc) != at) {
                    PillButton(
                        format!("Keep original · {}", label(utc)),
                        palette.surface,
                        palette.accent_text,
                        Modifier::empty().test_tag("schedule-keep-instant"),
                        move || {
                            let local = utc_to_local_secs(utc);
                            let (day, hour, minute) = parts(local);
                            calendar.select(Some(day));
                            time.set_time(hour, minute);
                            preferred.set(local - utc);
                            invalid.set(None);
                        },
                    );
                }
            }
            if at.is_some() && invalid.get() == at {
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
                        if let (Some(local), Some(utc)) = (wall, at) {
                            PillButton(
                                if changed {
                                    "Use local time"
                                } else {
                                    "Set time"
                                }
                                .into(),
                                palette.accent_soft,
                                palette.accent_text,
                                Modifier::empty().test_tag("schedule-apply"),
                                move || {
                                    let current = resolve_local_time(local);
                                    if Some(current) != resolution {
                                        displayed.set(Some(current));
                                        return;
                                    }
                                    // The wheels edit minutes. Keep the original precision for both zone choices.
                                    let send_at = if utc == original || local == original_minute {
                                        utc + seconds
                                    } else {
                                        utc
                                    };
                                    if let Some(ts) = scheduled_timestamp(send_at, schedule_now()) {
                                        on_pick(ts);
                                    } else {
                                        invalid.set(Some(utc));
                                    }
                                },
                            );
                        }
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

#[composable]
pub(crate) fn RepeatChoice(
    vm: Handle<crate::presentation::ChatViewModel>,
    selected: Option<crangram_client::ScheduleRepeat>,
    palette: CrangramPalette,
) {
    let premium = vm
        .get()
        .account()
        .collectAsStateWithLifecycle()
        .read(|profile| profile.as_ref().is_some_and(|account| account.premium));
    if !premium && selected.is_none() {
        return;
    }
    let open = rememberMutableStateOf(|| false);
    PillButton(
        "Repeat".into(),
        palette.surface,
        palette.accent_text,
        Modifier::empty().test_tag("composer-repeat"),
        move || open.set(true),
    );
    if open.get() {
        RepeatPicker(
            selected,
            if premium {
                &crangram_client::ScheduleRepeat::ALL
            } else {
                &[]
            },
            palette,
            move || open.set(false),
            move |period| {
                vm.get().on_repeat(period);
                open.set(false);
            },
        );
    }
}

#[composable]
pub(crate) fn RepeatPicker(
    selected: Option<crangram_client::ScheduleRepeat>,
    available: &'static [crangram_client::ScheduleRepeat],
    palette: CrangramPalette,
    on_cancel: impl Fn() + Copy + 'static,
    on_pick: impl Fn(Option<crangram_client::ScheduleRepeat>) + Copy + 'static,
) {
    PickerDialog(palette, on_cancel, move |panel| {
        Column(
            panel.padding(12.0).test_tag("schedule-repeat"),
            ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
            move || {
                Row(
                    Modifier::empty().fill_max_width(),
                    RowSpec::new().vertical_alignment(VerticalAlignment::CenterVertically),
                    move || {
                        Text(
                            "Repeat message",
                            Modifier::empty().weight(1.0),
                            text_style(17.0, FontWeight::SEMI_BOLD, palette.text_primary),
                        );
                        PillButton(
                            "Cancel".into(),
                            palette.surface,
                            palette.text_secondary,
                            Modifier::empty().test_tag("repeat-cancel"),
                            on_cancel,
                        );
                    },
                );
                let choices = available.iter().copied().map(Some);
                for period in std::iter::once(None).chain(choices) {
                    let active = selected == period;
                    let label = period.map_or_else(
                        || "Once".to_owned(),
                        |every| {
                            let name = crate::presentation::period_label(every);
                            let days = i64::from(every.seconds()) / DAY;
                            if days >= 30 {
                                format!("{name} ({days} days)")
                            } else {
                                name.to_owned()
                            }
                        },
                    );
                    PillButton(
                        label,
                        if active {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        if active {
                            palette.accent_text
                        } else {
                            palette.text_primary
                        },
                        Modifier::empty().fill_max_width(),
                        move || on_pick(period),
                    );
                }
            },
        );
    });
}
