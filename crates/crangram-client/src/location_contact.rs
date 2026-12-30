//! Contact and static/live location sharing models and validation (`M11`).

use crate::ChatId;

/// Minimum Telegram live-location duration in seconds (1 minute).
pub const MIN_LIVE_LOCATION_SECS: i32 = 60;
/// Maximum Telegram live-location duration in seconds (24 hours).
pub const MAX_LIVE_LOCATION_SECS: i32 = 86_400;
/// Default Telegram inline venue search bot username when `help.getConfig` omits one.
pub const DEFAULT_VENUE_SEARCH_USERNAME: &str = "foursquare";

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
        /// Sharing period in seconds (`60..=86400`, e.g. `900`, `3600`, `28800`).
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
    /// Updates coordinates while keeping the live share active.
    Update {
        /// Updated latitude in degrees (`-90.0..=90.0`).
        lat: f64,
        /// Updated longitude in degrees (`-180.0..=180.0`).
        lon: f64,
        /// Optional compass heading (`1..=360`).
        heading: Option<i32>,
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

/// Unix seconds when Telegram ends a share. A stopped share has no deadline.
#[must_use]
pub const fn live_location_deadline(sent_date: i64, period_secs: i32) -> Option<i64> {
    if period_secs <= 0 {
        return None;
    }
    Some(sent_date.saturating_add(period_secs as i64))
}

/// Returns `true` when a live location message sent at `sent_date` (Unix seconds) with
/// `period_secs` is still active at `now_secs` (neither stopped nor expired).
#[must_use]
pub const fn is_live_location_active(sent_date: i64, period_secs: i32, now_secs: i64) -> bool {
    matches!(live_location_deadline(sent_date, period_secs), Some(deadline) if deadline > now_secs)
}
