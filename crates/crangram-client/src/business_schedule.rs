//! Reviewed owner hours in the business's time zone.
use std::sync::Arc;

use crangram_tl::api::types;

use crate::{
    OpeningInterval,
    business_profile::{DAY, WEEK, split_week},
};

/// Telegram's time zone identifiers for the owner's opening hours.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BusinessTimezones {
    /// The settings page has not requested the list yet.
    #[default]
    Idle,
    /// A request is in flight.
    Loading,
    /// A retry is required.
    Unavailable,
    /// The server supplied these identifiers.
    Ready(Arc<[String]>),
}

/// A weekly schedule validated for account.updateBusinessWorkHours.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BusinessSchedule {
    zone: String,
    periods: Vec<(i32, i32)>,
}

impl BusinessSchedule {
    /// Read seven local days from Monday. A blank day means closed.
    /// Separate ranges with commas. An earlier end means the following day.
    pub fn parse(zone: &str, days: [&str; 7]) -> Result<Self, &'static str> {
        let mut ranges = Vec::new();
        for (day, input) in days.iter().enumerate() {
            if input.trim().is_empty() {
                continue;
            }
            for part in input.split(',') {
                let (a, b) = part
                    .split_once(['-', '–'])
                    .ok_or("Use HH:MM-HH:MM for each opening period.")?;
                let start = minute(a, false)?;
                let end = minute(b, true)?;
                if start == end {
                    return Err("Use 00:00-24:00 for a full day.");
                }
                let base = day as i32 * DAY;
                ranges.push((base + start, base + end + if end < start { DAY } else { 0 }));
            }
        }
        Self::normalize(zone, ranges.into_iter())
    }

    pub(crate) fn read(raw: &types::BusinessWorkHours) -> Option<Self> {
        Self::normalize(
            &raw.timezone_id,
            raw.weekly_open
                .iter()
                .map(|v| (v.start_minute, v.end_minute)),
        )
        .ok()
    }

    fn normalize(
        zone: &str,
        ranges: impl Iterator<Item = (i32, i32)>,
    ) -> Result<Self, &'static str> {
        if zone.trim().is_empty() {
            return Err("Choose the business time zone.");
        }
        let mut periods: Vec<(i32, i32)> = Vec::new();
        for (start, end) in ranges {
            if !(0..=WEEK).contains(&start) || end <= start || end > WEEK + DAY {
                return Err("Invalid opening period.");
            }
            let end = end.min(start + WEEK);
            periods.push((start, end.min(WEEK)));
            if end > WEEK {
                periods.push((0, end - WEEK));
            }
        }
        periods.retain(|(start, end)| start < end);
        periods.sort_unstable();
        periods.dedup_by(|next, last| {
            if next.0 > last.1 {
                return false;
            }
            last.1 = last.1.max(next.1);
            true
        });
        // Join Sunday to Monday only when Telegram can represent the result.
        if let [first, .., last] = periods.as_mut_slice()
            && first.0 == 0
            && first.1 < DAY
            && last.1 == WEEK
        {
            last.1 += first.1;
            periods.remove(0);
        }
        match periods.len() {
            0 => Err("Enter opening hours or choose Remove hours."),
            1..=28 => Ok(Self {
                zone: zone.trim().into(),
                periods,
            }),
            _ => Err("Telegram allows up to 28 separate periods per week."),
        }
    }

    /// Telegram ID for the business's time zone.
    #[must_use]
    pub fn timezone(&self) -> &str {
        &self.zone
    }

    /// Editable local ranges with breaks and midnight splits preserved.
    #[must_use]
    pub fn daily_ranges(&self) -> [String; 7] {
        split_week(self.periods.iter().copied()).map(|day| {
            day.into_iter()
                .map(|OpeningInterval { start, end }| {
                    format!(
                        "{:02}:{:02}-{:02}:{:02}",
                        start / 60,
                        start % 60,
                        end / 60,
                        end % 60
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
    }

    pub(crate) fn wire(&self) -> types::BusinessWorkHours {
        types::BusinessWorkHours {
            open_now: false,
            timezone_id: self.zone.clone(),
            weekly_open: self
                .periods
                .iter()
                .map(|&(start_minute, end_minute)| types::BusinessWeeklyOpen {
                    start_minute,
                    end_minute,
                })
                .collect(),
        }
    }
}

fn minute(input: &str, closing: bool) -> Result<i32, &'static str> {
    const INVALID: &str = "Enter a valid time in 24-hour format.";
    let (h, m) = input.trim().split_once(':').ok_or(INVALID)?;
    if !(1..=2).contains(&h.len())
        || m.len() != 2
        || !h.bytes().chain(m.bytes()).all(|v| v.is_ascii_digit())
    {
        return Err(INVALID);
    }
    let hour: i32 = h.parse().map_err(|_| INVALID)?;
    let minute: i32 = m.parse().map_err(|_| INVALID)?;
    if minute >= 60 || (hour >= 24 && !(closing && hour == 24 && minute == 0)) {
        return Err(INVALID);
    }
    Ok(hour * 60 + minute)
}
