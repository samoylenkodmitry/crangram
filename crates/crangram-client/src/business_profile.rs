//! Published business details from Telegram user profiles.
use crangram_tl::api::{enums, types};

pub(crate) const DAY: i32 = 24 * 60;
pub(crate) const WEEK: i32 = 7 * DAY;

/// Telegram's latest business location and schedule for a contact.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusinessProfile {
    /// Public address, if the business provided one.
    pub address: Option<String>,
    /// Public map coordinates, if valid.
    pub location: Option<BusinessPoint>,
    /// The weekly schedule in the time zone of the business.
    pub hours: Option<BusinessHours>,
}

/// Geographical coordinates in millionths of a degree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BusinessPoint {
    latitude: i32,
    longitude: i32,
}

impl BusinessPoint {
    /// Validates a latitude and longitude in degrees before retaining a map pin.
    #[must_use]
    pub fn new(latitude: f64, longitude: f64) -> Option<Self> {
        crate::validate_coordinates(latitude, longitude).ok()?;
        Some(Self {
            latitude: (latitude * 1_000_000.).round() as i32,
            longitude: (longitude * 1_000_000.).round() as i32,
        })
    }

    /// Returns latitude and longitude in degrees.
    #[must_use]
    pub fn degrees(self) -> (f64, f64) {
        (
            f64::from(self.latitude) / 1_000_000.,
            f64::from(self.longitude) / 1_000_000.,
        )
    }
}

/// Result of the optional time zone lookup for the active business.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BusinessZone {
    /// Display only the original hours until the user requests conversion.
    #[default]
    Original,
    /// A request for Telegram's time zone catalog is pending.
    Loading,
    /// Current UTC offset of this business in seconds.
    Offset(i32),
    /// No valid offset was supplied. The user can retry.
    Unavailable,
}

/// Weekly opening hours, ordered from Monday to Sunday.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusinessHours {
    /// The Telegram time zone identifier, without conversion to device time.
    pub timezone: String,
    /// Whether conversion to the viewer's time zone is available.
    pub zone: BusinessZone,
    /// The server's open flag at profile load.
    pub open_at_load: bool,
    /// Sorted, disjoint intervals per day. Empty rows indicate closed days.
    pub days: [Vec<OpeningInterval>; 7],
}

/// An interval within one local day. Midnight at the end of a day is 24:00.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpeningInterval {
    /// Start minute in the business's local day.
    pub start: u16,
    /// End minute in the business's local day.
    pub end: u16,
}

impl BusinessProfile {
    /// Whether the contact published any business details.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.address.is_none() && self.location.is_none() && self.hours.is_none()
    }

    pub(crate) fn place(full: &types::UserFull) -> (Option<String>, Option<BusinessPoint>) {
        let place = full.business_location.as_ref();
        let address = place
            .map(|p| p.address.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let location = place.and_then(|p| p.geo_point.as_ref()).and_then(|point| {
            let enums::GeoPoint::GeoPoint(coords) = point else {
                return None;
            };
            BusinessPoint::new(coords.lat, coords.long)
        });
        (address, location)
    }

    pub(crate) fn read(full: &types::UserFull) -> Self {
        let (address, location) = Self::place(full);
        Self {
            address,
            location,
            hours: full
                .business_work_hours
                .as_ref()
                .and_then(BusinessHours::read),
        }
    }
}

impl BusinessHours {
    fn read(raw: &types::BusinessWorkHours) -> Option<Self> {
        let timezone = raw.timezone_id.trim();
        if timezone.is_empty() {
            return None;
        }
        let days = split_week(raw.weekly_open.iter().filter_map(|interval| {
            let from = interval.start_minute;
            let until = interval.end_minute;
            ((0..=WEEK).contains(&from) && until > from && until <= WEEK + DAY)
                .then_some((from, until))
        }));
        days.iter().any(|row| !row.is_empty()).then(|| Self {
            timezone: timezone.to_owned(),
            zone: BusinessZone::Original,
            open_at_load: raw.open_now,
            days,
        })
    }

    /// Shifts the published schedule using the current UTC offsets of the two locations.
    /// A missing offset never implies that the business uses UTC.
    #[must_use]
    pub fn in_offset(&self, seconds: i32) -> Option<[Vec<OpeningInterval>; 7]> {
        let BusinessZone::Offset(source) = self.zone else {
            return None;
        };
        let shift = seconds.checked_sub(source)?;
        if shift % 60 != 0 {
            return None;
        }
        let minutes = shift / 60;
        Some(split_week(self.days.iter().enumerate().flat_map(
            |(index, day)| {
                let midnight = index as i32 * DAY + minutes;
                day.iter().map(move |period| {
                    let from = (midnight + i32::from(period.start)).rem_euclid(WEEK);
                    let duration = i32::from(period.end) - i32::from(period.start);
                    (from, from + duration)
                })
            },
        )))
    }
}

pub(crate) fn split_week(intervals: impl Iterator<Item = (i32, i32)>) -> [Vec<OpeningInterval>; 7] {
    let mut days: [Vec<OpeningInterval>; 7] = Default::default();
    for (mut from, until) in intervals {
        // Splitting first handles both overnight openings and Sunday wraparound.
        while from < until {
            let day = from / DAY;
            let boundary = (day + 1) * DAY;
            let end = until.min(boundary);
            days[(day % 7) as usize].push(OpeningInterval {
                start: (from % DAY) as u16,
                end: (end - day * DAY) as u16,
            });
            from = end;
        }
    }
    for row in &mut days {
        row.sort_unstable_by_key(|part| part.start);
        row.dedup_by(|next, prior| {
            if next.start > prior.end {
                return false;
            }
            prior.end = prior.end.max(next.end);
            true
        });
    }
    days
}
