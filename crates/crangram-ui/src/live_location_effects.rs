//! Automatic edits for confirmed shares from this installation.

use std::{collections::HashMap, time::Duration};

use crangram_client::{AccountKey, ChatId, ClientCommand};
use cranpose::prelude::{
    CollectEvents, DisposableEffect, composable, key, local_lifecycle_state, rememberEventStream,
    rememberKeyed, rememberMutableStateOf,
};
use cranpose_coroflow::{CollectFlow, Handle, StateFlowCollect};
use cranpose_services::{
    LocationAccuracy, LocationPermission, LocationStatus, acquire_background_work,
    location_permission, observe_location, unix_time_ms,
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
        .collectAsState()
        .read(|a| a.active_account);
    if let Some(account) = account {
        let receipts = services
            .get()
            .telegram
            .device_locations()
            .collectAsState()
            .get();
        key(account, move || {
            let now = (unix_time_ms() / 1_000) as i64;
            AccountShares(services, account, receipts.active(account, now));
        });
    }
}

#[composable]
pub(crate) fn AccountShares(
    services: Handle<AppServices>,
    account: AccountKey,
    receipts: impl Iterator<Item = (ChatId, i64, i64, Option<i64>)>,
) {
    let tracked = rememberMutableStateOf(HashMap::<(ChatId, i64), TrackedLiveShare>::new);
    let now_secs = (unix_time_ms() / 1_000) as i64;
    let mut previous = tracked.get_non_reactive();
    let mut current = HashMap::with_capacity(previous.len());
    for (chat, message_id, sent, expires_at_secs) in receipts {
        if expires_at_secs.is_some_and(|end| end <= now_secs) {
            continue;
        }
        let id = (chat, message_id);
        let sent_ms = sent.unsigned_abs().saturating_mul(1_000);
        let mut share = previous.remove(&id).unwrap_or(TrackedLiveShare {
            chat,
            message_id,
            expires_at_secs,
            earliest_fix_ms: sent_ms,
            last_sent: None,
        });
        share.earliest_fix_ms = share.earliest_fix_ms.max(sent_ms);
        share.expires_at_secs = expires_at_secs;
        current.insert(id, share);
    }
    if tracked.read(|old| *old != current) {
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
    // A visit to system settings can change permission without a provider callback.
    let lifecycle = local_lifecycle_state().current();
    let permission = rememberKeyed(lifecycle, |_| location_permission());
    // A new tracker cannot prove that an earlier cached sample had continuous permission.
    let blocked = rememberMutableStateOf(|| true);
    let acquiring = rememberMutableStateOf(|| false);
    let events = rememberEventStream(permission, move |sender| {
        observe_location(Some(LocationAccuracy::Fine), move |reading| {
            sender.send((reading, unix_time_ms(), location_permission()));
        })
    });
    // Preserve denial and recovery even when both events arrive before the next frame.
    CollectEvents(events, permission, move |(reading, observed_ms, access)| {
        let allowed = access == LocationPermission::Granted
            && location_permission() == LocationPermission::Granted
            && !matches!(
                reading.status,
                LocationStatus::Denied
                    | LocationStatus::NeedsPermission
                    | LocationStatus::Unavailable
            );
        acquiring.set(
            allowed
                && matches!(
                    reading.status,
                    LocationStatus::Acquiring | LocationStatus::Live
                ),
        );
        if !allowed {
            blocked.set(true);
            return;
        }
        if blocked.get_non_reactive() {
            blocked.set(false);
            tracked.update(|shares| {
                for entry in shares.values_mut() {
                    entry.earliest_fix_ms = entry.earliest_fix_ms.max(observed_ms);
                    entry.last_sent = None;
                }
            });
        }
        let Some(fix) = reading.live_fix().filter(|f| f.timestamp_ms <= observed_ms) else {
            return;
        };
        let now_secs = (unix_time_ms() / 1_000) as i64;
        let captured_secs = (fix.timestamp_ms / 1_000) as i64;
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
            services
                .get()
                .telegram
                .dispatch(ClientCommand::UploadDeviceLocation {
                    account,
                    chat,
                    message_id,
                    captured_ms: fix.timestamp_ms,
                });
        }
    });
    if acquiring.get() {
        DisposableEffect((), |scope| {
            let lease = acquire_background_work("CranGram live location");
            scope.on_dispose(move || drop(lease))
        });
    }
}

fn haversine_meters(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let d_lat = (lat2 - lat1).to_radians();
    let d_lon = (lon2 - lon1).to_radians();
    let a = (d_lat * 0.5).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (d_lon * 0.5).sin().powi(2);
    let c = 2.0 * a.sqrt().clamp(0.0, 1.0).asin();
    EARTH_RADIUS_METERS * c
}
