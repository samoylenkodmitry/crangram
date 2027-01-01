//! Persist the user-editable fields only. The server owns its queue sizes
//! and upload bitrate. Refresh those fields before replaying an offline edit.
use cranpose_services::blob_store;

use super::{AutoDownloadRuleSet, DataUsageSettingsState, NetworkKind};
use crate::{
    DownloadRuleSync,
    storage::{self, DOWNLOAD_RULES, STORE_NAMESPACE, SessionRecord, account_blob_key},
};

pub(super) const NETWORKS: [NetworkKind; 3] = [
    NetworkKind::WiFi,
    NetworkKind::Cellular,
    NetworkKind::Roaming,
];

type Limits = (i32, i64, i64);
type Switches = (bool, bool, bool, bool, bool);
// Active profile, needs explicit retry (None means confirmed), limits and flags.
type Entry = (bool, Option<bool>, Limits, Switches);

pub(super) fn set(
    state: &mut DataUsageSettingsState,
    network: NetworkKind,
    rules: AutoDownloadRuleSet,
) {
    let slot = match network {
        NetworkKind::WiFi => &mut state.wifi,
        NetworkKind::Cellular => &mut state.cellular,
        NetworkKind::Roaming => &mut state.roaming,
    };
    *slot = AutoDownloadRuleSet {
        photo_size_max: rules.photo_size_max.max(0),
        video_size_max: rules.video_size_max.max(0),
        file_size_max: rules.file_size_max.max(0),
        ..rules
    };
}

fn key(session: &SessionRecord) -> Option<String> {
    session
        .account_key()
        .map(|owner| account_blob_key(owner, DOWNLOAD_RULES))
}

pub(super) fn clear(session: &SessionRecord) {
    if let Some(key) = key(session) {
        let _ = storage::remove_and_flush(&key);
    }
}

pub(super) fn restore(session: &SessionRecord, state: &mut DataUsageSettingsState) {
    let Some(key) = key(session) else { return };
    let bytes = match blob_store().read(STORE_NAMESPACE, &key) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return,
        Err(_) => {
            state.error = Some("Could not read saved download rules.".into());
            return;
        }
    };
    let Ok(entries) = serde_json::from_slice::<[Entry; NETWORKS.len()]>(&bytes) else {
        state.error = Some("Saved download rules are unreadable.".into());
        return;
    };
    for (network, (active, retry, limits, flags)) in NETWORKS.into_iter().zip(entries) {
        if active {
            state.active_network = network;
        }
        if let Some(retry) = retry {
            state.rule_sync.insert(
                network,
                if retry {
                    DownloadRuleSync::Retry
                } else {
                    DownloadRuleSync::Queued
                },
            );
        }
        let (photo_size_max, video_size_max, file_size_max) = limits;
        let (
            disabled,
            video_preload_large,
            audio_preload_next,
            stories_preload,
            phonecalls_less_data,
        ) = flags;
        set(
            state,
            network,
            AutoDownloadRuleSet {
                disabled,
                photo_size_max,
                video_size_max,
                file_size_max,
                video_preload_large,
                audio_preload_next,
                stories_preload,
                phonecalls_less_data,
            },
        );
    }
}

pub(super) fn persist(
    session: &SessionRecord,
    state: &DataUsageSettingsState,
) -> Result<(), String> {
    let key = key(session).ok_or("Sign in to save download rules.")?;
    let entries = NETWORKS.map(|network| -> Entry {
        let r = state.rules_for(network);
        (
            state.active_network == network,
            state
                .rule_sync
                .get(&network)
                .map(|sync| *sync == DownloadRuleSync::Retry),
            (r.photo_size_max, r.video_size_max, r.file_size_max),
            (
                r.disabled,
                r.video_preload_large,
                r.audio_preload_next,
                r.stories_preload,
                r.phonecalls_less_data,
            ),
        )
    });
    let bytes = serde_json::to_vec(&entries).map_err(|_| "Could not encode download rules.")?;
    storage::write_and_flush(&key, &bytes)
        .map_err(|error| format!("Could not save download rules on this device. {error}"))
}
