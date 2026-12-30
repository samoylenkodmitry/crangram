//! Offline integration tests for automatic download rules per network and media kind,
//! plus persisted local data usage totals and reset (`M13`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    AutoDownloadRuleSet, ClientCommand, DataUsageTotals, MediaUsageKind, NetworkKind,
    TransferDirection, format_byte_size,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        functions::account::{GetAutoDownloadSettings, SaveAutoDownloadSettings},
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_tl_rules(
    disabled: bool,
    photo_max: i32,
    video_max: i64,
    file_max: i64,
    less_data: bool,
) -> types::AutoDownloadSettings {
    types::AutoDownloadSettings {
        disabled,
        video_preload_large: !less_data,
        audio_preload_next: !less_data,
        phonecalls_less_data: less_data,
        stories_preload: !less_data,
        photo_size_max: photo_max,
        video_size_max: video_max,
        file_size_max: file_max,
        video_upload_maxbitrate: 0,
        small_queue_active_operations_max: 4,
        large_queue_active_operations_max: 2,
    }
}

#[test]
fn auto_download_rules_load_save_per_network_and_gating_work() {
    let saved_reqs = Arc::new(Mutex::new(Vec::<SaveAutoDownloadSettings>::new()));
    let saved_srv = Arc::clone(&saved_reqs);

    let mut s = SignedIn::new(move |query| {
        if GetAutoDownloadSettings::from_bytes(query).is_ok() {
            let resp = types::account::AutoDownloadSettings {
                low: sample_tl_rules(false, 512_000, 0, 0, true),
                medium: sample_tl_rules(false, 2_097_152, 5_242_880, 1_048_576, false),
                high: sample_tl_rules(false, 10_485_760, 52_428_800, 20_971_520, false),
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = SaveAutoDownloadSettings::from_bytes(query) {
            lock(&saved_srv).push(req);
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::LoadAutoDownloadSettings);
    assert!(s.tick_until(|c| c.snapshot_ref().data_usage.loaded_from_server));

    let snap = s.client.snapshot();
    assert_eq!(snap.data_usage.roaming.photo_size_max, 512_000);
    assert_eq!(snap.data_usage.cellular.video_size_max, 5_242_880);
    assert_eq!(snap.data_usage.wifi.file_size_max, 20_971_520);

    // Wi-Fi allows 40 MB video; switching active network to Roaming blocks videos and large photos.
    assert!(
        snap.data_usage
            .allows_auto_download(MediaUsageKind::Videos, 40_000_000)
    );
    s.client
        .dispatch(ClientCommand::SetActiveNetwork(NetworkKind::Roaming));
    assert!(s.tick_until(|c| c.snapshot_ref().data_usage.active_network == NetworkKind::Roaming));
    let roaming_snap = s.client.snapshot();
    assert!(
        !roaming_snap
            .data_usage
            .allows_auto_download(MediaUsageKind::Videos, 1_000)
    );
    assert!(
        roaming_snap
            .data_usage
            .allows_auto_download(MediaUsageKind::Photos, 200_000)
    );
    assert!(
        !roaming_snap
            .data_usage
            .allows_auto_download(MediaUsageKind::Photos, 800_000)
    );

    // Save customized Cellular rules (low=false, high=false) and Roaming rules (low=true, high=false).
    let custom_cellular = AutoDownloadRuleSet {
        disabled: false,
        photo_size_max: 1_048_576,
        video_size_max: 0,
        file_size_max: 1_048_576,
        video_preload_large: false,
        audio_preload_next: true,
        stories_preload: false,
        phonecalls_less_data: true,
    };
    s.client.dispatch(ClientCommand::SaveAutoDownloadRules {
        network: NetworkKind::Cellular,
        rules: custom_cellular,
    });
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().data_usage;
        !st.saving && st.cellular == custom_cellular
    }));

    let disabled_roaming = AutoDownloadRuleSet {
        disabled: true,
        ..AutoDownloadRuleSet::default_roaming()
    };
    s.client.dispatch(ClientCommand::SaveAutoDownloadRules {
        network: NetworkKind::Roaming,
        rules: disabled_roaming,
    });
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().data_usage;
        !st.saving && st.roaming.disabled
    }));

    let sent = lock(&saved_reqs);
    assert_eq!(sent.len(), 2);
    assert!(!sent[0].low && !sent[0].high);
    assert_eq!(sent[0].settings.photo_size_max, 1_048_576);
    assert!(sent[1].low && !sent[1].high);
    assert!(sent[1].settings.disabled);
}

#[test]
fn data_usage_totals_encode_decode_format_and_reset_cleanly() {
    let mut totals = DataUsageTotals::default();
    totals.record(MediaUsageKind::Photos, TransferDirection::Received, 2048);
    totals.record(MediaUsageKind::Videos, TransferDirection::Sent, 1_572_864);
    totals.record(MediaUsageKind::Files, TransferDirection::Received, 512);
    totals.since_unix_secs = 1_770_000_000;

    assert_eq!(totals.photos.bytes_received, 2048);
    assert_eq!(totals.videos.bytes_sent, 1_572_864);
    assert_eq!(totals.total_received, 2560);
    assert_eq!(totals.total_sent, 1_572_864);
    assert_eq!(format_byte_size(512), "512 B");
    assert_eq!(format_byte_size(2048), "2.0 KB");
    assert_eq!(format_byte_size(1_572_864), "1.5 MB");

    let encoded = totals.encode_bytes();
    assert_eq!(DataUsageTotals::decode_bytes(&encoded), Some(totals));

    let mut s = SignedIn::new(|_| Reply::Silence);
    s.client.dispatch(ClientCommand::ResetDataUsage);
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().data_usage;
        st.usage.total_bytes() == 0
            && st
                .status_message
                .as_deref()
                .is_some_and(|m| m.contains("reset"))
    }));
}

#[test]
fn cache_retention_prunes_expired_media_blobs_and_preserves_recent_ones() {
    use crangram_client::{
        CacheRetention,
        storage::{load_media, record_media_timestamp, save_media},
    };

    let mut s = SignedIn::new(|_| Reply::Silence);
    let now = cranpose_services::unix_time_ms() / 1000;

    save_media("retention_old_blob", b"old-payload").expect("save old");
    record_media_timestamp("retention_old_blob", now.saturating_sub(3 * 86_400));
    save_media("retention_fresh_blob", b"fresh-payload").expect("save fresh");
    record_media_timestamp("retention_fresh_blob", now.saturating_sub(60));

    s.client
        .dispatch(ClientCommand::SetCacheRetention(CacheRetention::OneDay));
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().data_usage;
        st.cache_retention == CacheRetention::OneDay && st.last_pruned_count >= 1
    }));

    assert_eq!(
        load_media("retention_old_blob").expect("read old"),
        None,
        "media older than 1 day must be evicted"
    );
    assert_eq!(
        load_media("retention_fresh_blob").expect("read fresh"),
        Some(b"fresh-payload".to_vec()),
        "recent media within 1 day must be preserved"
    );
}
