// Automatic background live-location updates backed by Cranpose's `rememberLocation`
// and `acquire_background_work` services (`README.md:728`).

use std::{collections::HashMap, time::Duration};

use crangram_client::{AccountKey, ChatId, ClientCommand, LiveLocationAction};
use cranpose::prelude::{
    DisposableEffect, LaunchedEffect, composable, key, rememberMutableStateOf,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect};
use cranpose_services::{
    LocationAccuracy, LocationPermission, LocationStatus, acquire_background_work,
    location_permission, rememberLocation, unix_time_ms,
};

use crate::data::AppServices;

const MIN_DISPATCH_DISTANCE_METERS: f64 = 15.0;
const MIN_DISPATCH_INTERVAL_MS: u64 = 15_000;
const EARTH_RADIUS_METERS: f64 = 6_371_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct TrackedLiveShare {
    chat: ChatId,
    message_id: i64,
    expires_at_secs: Option<i64>,
    earliest_fix_ms: u64,
    last_sent: Option<(u64, f64, f64)>,
}

#[composable]
pub(crate) fn LiveLocationEffects(services: Handle<AppServices>) {
    let account = services
        .get()
        .telegram
        .accounts()
        .collectAsStateWithLifecycle()
        .get()
        .active_account;
    if let Some(account) = account {
        key(account, move || AccountShares(services, account));
    }
}

#[composable]
fn AccountShares(services: Handle<AppServices>, account: AccountKey) {
    let tracked = rememberMutableStateOf(HashMap::<(ChatId, i64), TrackedLiveShare>::new);
    let messages_slice = services
        .get()
        .telegram
        .messages()
        .collectAsStateWithLifecycle()
        .get();

    let now_secs = i64::try_from(unix_time_ms() / 1_000).unwrap_or(i64::MAX);
    let local = &messages_slice.device_locations;
    let mut current = tracked.get_non_reactive();
    let before = current.len();
    current.retain(|&(chat, id), _| local.allows(account, chat, id, now_secs));
    let mut changed = current.len() != before;
    for (chat, message_id, sent, expires_at_secs) in local.active(account, now_secs) {
        let share = current.entry((chat, message_id)).or_insert_with(|| {
            changed = true;
            TrackedLiveShare {
                chat,
                message_id,
                expires_at_secs,
                earliest_fix_ms: sent.unsigned_abs().saturating_mul(1_000),
                last_sent: None,
            }
        });
        if share.expires_at_secs != expires_at_secs {
            share.expires_at_secs = expires_at_secs;
            changed = true;
        }
    }
    if changed {
        tracked.set(current);
    }

    let (active, next) = tracked.read(|shares| {
        (
            !shares.is_empty(),
            shares
                .values()
                .filter_map(|share| share.expires_at_secs)
                .min(),
        )
    });
    if let Some(expiry) = next {
        // A stationary device may never emit another position. Schedule only the nearest deadline.
        CollectFlow(
            expiry,
            coroflow::flow(async move |emitter| {
                let deadline_ms = expiry.unsigned_abs().saturating_mul(1_000);
                coroflow::delay(Duration::from_millis(
                    deadline_ms.saturating_sub(unix_time_ms()),
                ))
                .await;
                emitter.emit(expiry).await;
            }),
            move |elapsed| {
                tracked.update(|shares| {
                    shares.retain(|_, share| share.expires_at_secs.is_none_or(|end| end > elapsed))
                });
            },
        );
    }
    if active {
        ActiveLiveLocationTracker(services, account, tracked);
    }
}

#[composable]
fn ActiveLiveLocationTracker(
    services: Handle<AppServices>,
    account: AccountKey,
    tracked: cranpose::prelude::MutableState<HashMap<(ChatId, i64), TrackedLiveShare>>,
) {
    let reading = rememberLocation(Some(LocationAccuracy::Fine)).value();
    if matches!(
        reading.status,
        LocationStatus::Acquiring | LocationStatus::Live
    ) && location_permission() == LocationPermission::Granted
    {
        DisposableEffect((), |scope| {
            let lease = acquire_background_work("CranGram live location");
            scope.on_dispose(move || drop(lease))
        });
    }
    let fix_key = reading
        .fix
        .map(|f| (f.latitude.to_bits(), f.longitude.to_bits(), f.timestamp_ms));
    LaunchedEffect((reading.status, fix_key), async move |_| {
        let now_ms = unix_time_ms();
        if matches!(
            reading.status,
            LocationStatus::Denied | LocationStatus::NeedsPermission | LocationStatus::Unavailable
        ) || location_permission() != LocationPermission::Granted
        {
            // Providers can replay a cached position when access returns.
            tracked.update(|shares| {
                for entry in shares.values_mut() {
                    entry.earliest_fix_ms = entry.earliest_fix_ms.max(now_ms.saturating_add(1));
                }
            });
            return;
        }
        let Some(fix) = reading.live_fix() else {
            return;
        };
        let now_secs = i64::try_from(now_ms / 1_000).unwrap_or(i64::MAX);
        let captured_secs = i64::try_from(fix.timestamp_ms / 1_000).unwrap_or(i64::MAX);
        let heading = fix.heading_deg.and_then(|deg| {
            if deg.is_finite() {
                let rounded = deg.round() as i32;
                let normalized = rounded.rem_euclid(360);
                Some(if normalized == 0 { 360 } else { normalized })
            } else {
                None
            }
        });

        let mut map = tracked.get_non_reactive();
        let mut updates = Vec::new();
        let mut mutated = false;
        map.retain(|_, entry| {
            if entry.expires_at_secs.is_some_and(|end| end <= now_secs) {
                mutated = true;
                return false;
            }
            if fix.timestamp_ms < entry.earliest_fix_ms
                || entry
                    .expires_at_secs
                    .is_some_and(|end| captured_secs >= end)
            {
                return true;
            }
            // A newer sample supersedes older readings even when movement is too small to send.
            entry.earliest_fix_ms = fix.timestamp_ms.saturating_add(1);
            mutated = true;
            if entry.last_sent.is_none_or(|(sent, lat, lon)| {
                fix.timestamp_ms.saturating_sub(sent) >= MIN_DISPATCH_INTERVAL_MS
                    || haversine_meters(lat, lon, fix.latitude, fix.longitude)
                        >= MIN_DISPATCH_DISTANCE_METERS
            }) {
                entry.last_sent = Some((fix.timestamp_ms, fix.latitude, fix.longitude));
                updates.push((entry.chat, entry.message_id));
            }
            true
        });
        if mutated {
            tracked.set(map);
        }
        for (chat, message_id) in updates {
            if services.get().telegram.accounts().value().active_account != Some(account)
                || location_permission() != LocationPermission::Granted
            {
                break;
            }
            if !services
                .get()
                .telegram
                .messages()
                .value()
                .device_locations
                .allows(account, chat, message_id, now_secs)
            {
                continue;
            }
            services
                .get()
                .telegram
                .dispatch(ClientCommand::UpdateLiveLocation {
                    chat,
                    message_id,
                    action: LiveLocationAction::Update {
                        lat: fix.latitude,
                        lon: fix.longitude,
                        heading,
                        proximity_radius: None,
                    },
                });
        }
    });
}

fn haversine_meters(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let d_lat = (lat2 - lat1).to_radians();
    let d_lon = (lon2 - lon1).to_radians();
    let a = (d_lat * 0.5).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (d_lon * 0.5).sin().powi(2);
    let c = 2.0 * a.sqrt().clamp(0.0, 1.0).asin();
    EARTH_RADIUS_METERS * c
}
