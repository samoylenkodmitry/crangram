//! Contact and static/live location sharing models and validation (`M11`).

use crate::ChatId;

/// Minimum Telegram live-location duration in seconds (1 minute).
pub const MIN_LIVE_LOCATION_SECS: i32 = 60;
/// Maximum initial finite period and largest single extension in seconds.
pub const MAX_LIVE_LOCATION_SECS: i32 = 86_400;
/// Telegram wire value for a share that the sender must explicitly stop.
pub const LIVE_LOCATION_UNTIL_STOPPED: i32 = i32::MAX;
/// Telegram limits the new expiry to ninety days from the time of the edit.
const MAX_EXTENSION_HORIZON_SECS: i64 = 90 * MAX_LIVE_LOCATION_SECS as i64;
/// Minimum Telegram live-location proximity alert radius in meters.
pub const MIN_PROXIMITY_RADIUS_METERS: i32 = 1;
/// Maximum Telegram live-location proximity alert radius in meters (100 km).
pub const MAX_PROXIMITY_RADIUS_METERS: i32 = 100_000;

/// One nearby place returned by Telegram's inline venue search bot (`messages.getInlineBotResults`).
#[derive(Clone, Debug, PartialEq)]
pub struct VenueSearchResult {
    /// Place display name.
    pub title: String,
    /// Street address or neighborhood summary.
    pub address: String,
    /// Latitude in degrees (`-90.0..=90.0`).
    pub lat: f64,
    /// Longitude in degrees (`-180.0..=180.0`).
    pub lon: f64,
    /// Upstream provider identifier (e.g. `"foursquare"`).
    pub provider: String,
    /// Provider-specific venue identifier.
    pub venue_id: String,
    /// Optional provider category slug (e.g. `"food/coffee"`).
    pub venue_type: String,
}

/// Active nearby-venue lookup state surfaced to the location picker dialog.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VenueSearchState {
    /// Query text submitted for the latest lookup.
    pub query: String,
    /// Latitude around which venues were queried, if any.
    pub lat: Option<f64>,
    /// Longitude around which venues were queried, if any.
    pub lon: Option<f64>,
    /// Whether a venue search RPC is currently in flight.
    pub loading: bool,
    /// Human-readable error from the latest lookup, if it failed.
    pub error: Option<String>,
    /// Matching nearby places returned by Telegram.
    pub results: Vec<VenueSearchResult>,
}

/// Payload for sending a named venue pin (`InputMediaVenue`).
#[derive(Clone, Debug, PartialEq)]
pub struct VenueShareDraft {
    /// Target conversation.
    pub chat: ChatId,
    /// Latitude in degrees (`-90.0..=90.0`).
    pub lat: f64,
    /// Longitude in degrees (`-180.0..=180.0`).
    pub lon: f64,
    /// Venue display name.
    pub title: String,
    /// Street address.
    pub address: String,
    /// Upstream provider identifier (e.g. `"foursquare"`).
    pub provider: String,
    /// Provider-specific venue identifier.
    pub venue_id: String,
    /// Optional venue category slug.
    pub venue_type: String,
    /// Optional message ID being replied to.
    pub reply_to_id: Option<i64>,
    /// Optional forum topic root message ID.
    pub topic_id: Option<i32>,
}

/// Payload for sending a contact card (`InputMediaContact`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContactShareDraft {
    /// Target conversation.
    pub chat: ChatId,
    /// Contact phone number.
    pub phone: String,
    /// Contact first name (required).
    pub first_name: String,
    /// Optional contact last name.
    pub last_name: String,
    /// Optional vCard payload.
    pub vcard: String,
    /// Optional message ID being replied to.
    pub reply_to_id: Option<i64>,
    /// Optional forum topic root message ID.
    pub topic_id: Option<i32>,
}

/// Static pin or live-updating location share mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocationShareMode {
    /// Single static geographic pin (`InputMediaGeoPoint`).
    Static,
    /// Live location sharing with server expiration (`InputMediaGeoLive`).
    Live {
        /// Initial period in seconds (`60..=86400`) or [`LIVE_LOCATION_UNTIL_STOPPED`].
        period_secs: i32,
        /// Optional compass heading in degrees (`1..=360`).
        heading: Option<i32>,
        /// Optional proximity alert radius in meters.
        proximity_radius: Option<i32>,
    },
}

/// Payload for sending a static or live location message.
#[derive(Clone, Debug, PartialEq)]
pub struct LocationShareDraft {
    /// Target conversation.
    pub chat: ChatId,
    /// Latitude in degrees (`-90.0..=90.0`).
    pub lat: f64,
    /// Longitude in degrees (`-180.0..=180.0`).
    pub lon: f64,
    /// Static or live sharing mode.
    pub mode: LocationShareMode,
    /// Optional message ID being replied to.
    pub reply_to_id: Option<i64>,
    /// Optional forum topic root message ID.
    pub topic_id: Option<i32>,
}

/// Action on an active outgoing live-location message (`messages.editMessage`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LiveLocationAction {
    /// Updates coordinates and/or arrival alert radius while keeping the live share active.
    Update {
        /// Updated latitude in degrees (`-90.0..=90.0`).
        lat: f64,
        /// Updated longitude in degrees (`-180.0..=180.0`).
        lon: f64,
        /// Optional compass heading (`1..=360`).
        heading: Option<i32>,
        /// Optional proximity alert update in meters (`Some(0)` cancels an active alert,
        /// `Some(1..=100_000)` sets or updates the alert radius, `None` keeps existing state).
        proximity_radius: Option<i32>,
    },
    /// Extends the original share while retaining its last confirmed position.
    Extend {
        /// New total from the original send time, or [`LIVE_LOCATION_UNTIL_STOPPED`].
        period_secs: i32,
    },
    /// Stops live location sharing immediately (`stopped = true`).
    Stop,
}

/// Validates geographic coordinates are finite and in valid WGS-84 bounds.
///
/// # Errors
/// Returns a human-readable error if latitude or longitude is non-finite or out of range.
pub fn validate_coordinates(lat: f64, lon: f64) -> Result<(), String> {
    if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
        return Err("Latitude must be between -90 and 90 degrees".into());
    }
    if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
        return Err("Longitude must be between -180 and 180 degrees".into());
    }
    Ok(())
}

/// Whether zero is permitted as a clear sentinel during proximity alert validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProximityValidationMode {
    /// Reject zero; used when creating a new live share.
    RequirePositive,
    /// Permit zero (`Some(0)`) to clear an active alert during `messages.editMessage`.
    AllowClear,
}

/// Validates a live-location proximity alert radius in meters.
///
/// # Errors
/// Returns a human-readable error if the radius is outside Telegram's supported range.
pub fn validate_proximity_radius(
    radius: Option<i32>,
    mode: ProximityValidationMode,
) -> Result<(), String> {
    let Some(meters) = radius else {
        return Ok(());
    };
    if mode == ProximityValidationMode::AllowClear && meters == 0 {
        return Ok(());
    }
    if !(MIN_PROXIMITY_RADIUS_METERS..=MAX_PROXIMITY_RADIUS_METERS).contains(&meters) {
        return Err("Proximity alert radius must be between 1 and 100000 meters".into());
    }
    Ok(())
}

/// Formats a live-location proximity alert radius in meters for display (e.g. `"500 m"`, `"1 km"`).
#[must_use]
pub fn format_proximity_radius(meters: i32) -> String {
    if meters >= 1_000 && meters % 1_000 == 0 {
        format!("{} km", meters / 1_000)
    } else if meters >= 1_000 {
        format!("{:.1} km", f64::from(meters) / 1_000.0)
    } else {
        format!("{meters} m")
    }
}

/// Unix expiry for a finite live share. Stopped and indefinite shares have no timer.
#[must_use]
pub const fn live_location_deadline(sent_date: i64, period_secs: i32) -> Option<i64> {
    if period_secs <= 0 || period_secs == LIVE_LOCATION_UNTIL_STOPPED {
        return None;
    }
    Some(sent_date.saturating_add(period_secs as i64))
}

/// Returns `true` when a live location message sent at `sent_date` (Unix seconds) with
/// `period_secs` is still active at `now_secs` (neither stopped nor expired).
#[must_use]
pub const fn is_live_location_active(sent_date: i64, period_secs: i32, now_secs: i64) -> bool {
    period_secs == LIVE_LOCATION_UNTIL_STOPPED
        || matches!(live_location_deadline(sent_date, period_secs), Some(deadline) if deadline > now_secs)
}

/// Checks an edit against the original send time and the current server period.
#[must_use]
pub fn can_extend_live_location(sent_date: i64, current: i32, requested: i32, now: i64) -> bool {
    if requested <= current || !is_live_location_active(sent_date, current, now) {
        return false;
    }
    requested == LIVE_LOCATION_UNTIL_STOPPED
        || (requested - current <= MAX_LIVE_LOCATION_SECS
            && sent_date.saturating_add(i64::from(requested))
                <= now.saturating_add(MAX_EXTENSION_HORIZON_SECS))
}
