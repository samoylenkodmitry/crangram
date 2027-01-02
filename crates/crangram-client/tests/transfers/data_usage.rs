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
fn local_playback_choices_survive_restart_without_changing_transfer_permissions() {
    use crangram_client::{AutoplayMedia, MediaAutoplay, TelegramClient};
    let mut app = SignedIn::new(|_| Reply::Silence);
    let initial = app.client.snapshot().data_usage;
    assert!(initial.autoplay.gifs);
    assert!(!initial.autoplay.videos);
    for change in [AutoplayMedia::Gifs(false), AutoplayMedia::Videos(true)] {
        app.client.dispatch(ClientCommand::SetMediaAutoplay(change));
    }
    app.client = TelegramClient::new();
    let restored = app.client.snapshot().data_usage;
    assert_eq!(
        restored.autoplay,
        MediaAutoplay {
            gifs: false,
            videos: true
        }
    );
    assert_eq!(restored.wifi, initial.wifi);
    assert_eq!(restored.cellular, initial.cellular);
    assert_eq!(restored.roaming, initial.roaming);
    assert_eq!(restored.rule_sync, initial.rule_sync);
}

#[test]
fn download_rules_survive_restart_and_wait_for_an_explicit_retry_after_rejection() {
    use crangram_client::{DownloadRuleSync, TelegramClient};
    let saves = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&saves);
    let mut app = SignedIn::new(move |query| {
        if GetAutoDownloadSettings::from_bytes(query).is_ok() {
            let mut low = sample_tl_rules(false, 512_000, 0, 0, true);
            low.video_upload_maxbitrate = 900_000;
            low.large_queue_active_operations_max = 7;
            return Reply::Result(
                types::account::AutoDownloadSettings {
                    low,
                    medium: sample_tl_rules(false, 2_097_152, 5_242_880, 1_048_576, false),
                    high: sample_tl_rules(false, 10_485_760, 52_428_800, 20_971_520, false),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = SaveAutoDownloadSettings::from_bytes(query) {
            let mut sent = lock(&recorded);
            sent.push(req);
            return Reply::Result((sent.len() > 1).to_bytes());
        }
        Reply::Silence
    });
    let network = NetworkKind::Roaming;
    let rules = AutoDownloadRuleSet {
        disabled: true,
        ..AutoDownloadRuleSet::default_roaming()
    };
    // Save before the new connection has completed its handshake.
    app.client = TelegramClient::new();
    app.client
        .dispatch(ClientCommand::SetActiveNetwork(network));
    app.client
        .dispatch(ClientCommand::SaveAutoDownloadRules { network, rules });
    app.client = TelegramClient::new();
    assert!(app.tick_until(|client| {
        client.snapshot_ref().data_usage.rule_sync.get(&network) == Some(&DownloadRuleSync::Retry)
    }));
    let state = &app.client.snapshot_ref().data_usage;
    assert_eq!(state.active_network, network);
    assert_eq!(state.roaming, rules);
    assert!(state.error.is_some());
    assert!(state.status_message.is_none());

    app.client = TelegramClient::new();
    assert!(app.tick_until(|client| client.snapshot_ref().connection.can_submit_message()));
    app.client.dispatch(ClientCommand::LoadAutoDownloadSettings);
    assert!(app.tick_until(|client| client.snapshot_ref().data_usage.loaded_from_server));
    assert_eq!(lock(&saves).len(), 1);
    assert_eq!(app.client.snapshot_ref().data_usage.roaming, rules);
    app.client
        .dispatch(ClientCommand::SaveAutoDownloadRules { network, rules });
    assert!(app.tick_until(|client| client.snapshot_ref().data_usage.rule_sync.is_empty()));
    let sent = lock(&saves);
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|request| request.low
        && request.settings.disabled
        && request.settings.video_upload_maxbitrate == 900_000
        && request.settings.large_queue_active_operations_max == 7));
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
fn cache_retention_prunes_expired_media_blobs_refreshes_on_load_and_isolates_accounts() {
    use crangram_client::{
        AccountKey, AuthStage, CacheRetention, TelegramClient,
        storage::{
            STORE_NAMESPACE, load_account_session, load_media, media_blob_key,
            record_media_timestamp, save_account_session, save_media, save_session,
        },
    };
    use crangram_mtproto::{DcId, Environment};
    use cranpose_services::blob_store;

    use super::support::AUTH_KEY;

    const ACCOUNT_A: AccountKey = AccountKey::new(Environment::Production, 5);
    const ACCOUNT_B: AccountKey = AccountKey::new(Environment::Production, 200);

    let mut s = SignedIn::new(|_| Reply::Silence);
    let now = cranpose_services::unix_time_ms() / 1000;
    let three_days_ago = now.saturating_sub(3 * 86_400);

    // 1. Single-account refresh-on-read: loading an old blob updates its last-use timestamp so it
    //    survives retention pruning while an unread old blob is evicted.
    save_media("retention_old_blob", b"old-payload").expect("save old");
    record_media_timestamp("retention_old_blob", three_days_ago);
    save_media("retention_refreshed_blob", b"refreshed-payload").expect("save refreshed");
    record_media_timestamp("retention_refreshed_blob", three_days_ago);
    assert_eq!(
        load_media("retention_refreshed_blob").expect("read refreshed"),
        Some(b"refreshed-payload".to_vec())
    );
    save_media("retention_fresh_blob", b"fresh-payload").expect("save fresh");
    record_media_timestamp("retention_fresh_blob", now.saturating_sub(60));

    s.client
        .dispatch(ClientCommand::SetCacheRetention(CacheRetention::OneDay));
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().data_usage;
        st.cache_retention == CacheRetention::OneDay && st.last_pruned_count >= 1
    }));

    assert_eq!(
        blob_store()
            .read(STORE_NAMESPACE, &media_blob_key("retention_old_blob"))
            .expect("raw read old"),
        None,
        "unread media older than 1 day must be evicted"
    );
    assert_eq!(
        blob_store()
            .read(STORE_NAMESPACE, &media_blob_key("retention_refreshed_blob"))
            .expect("raw read refreshed"),
        Some(b"refreshed-payload".to_vec()),
        "media read via load_media must refresh its last-use timestamp and survive pruning"
    );
    assert_eq!(
        blob_store()
            .read(STORE_NAMESPACE, &media_blob_key("retention_fresh_blob"))
            .expect("raw read fresh"),
        Some(b"fresh-payload".to_vec()),
        "recent media within 1 day must be preserved"
    );

    // 2. Multi-account isolation: register Account B with Forever retention and backdated media,
    //    then switch back to Account A (OneDay) and verify Account A only evicts its own media and
    //    never deletes Account B's private or shared media.
    let mut rec_b = load_account_session(ACCOUNT_A)
        .expect("read A session")
        .expect("A session present");
    rec_b.user_id = Some(ACCOUNT_B.user_id);
    rec_b.auth_key = Some(AUTH_KEY);
    rec_b.home_dc = DcId(2);
    save_account_session(ACCOUNT_B, &rec_b).expect("save B session");
    save_session(&rec_b).expect("activate B session");
    s.client = TelegramClient::new();
    assert!(s.tick_until(|c| {
        let snap = c.snapshot_ref();
        matches!(snap.auth, AuthStage::Authorized)
            && snap.accounts.active_account == Some(ACCOUNT_B)
    }));

    let chat = crangram_client::ChatId::Channel(55);
    let shared_photo = crangram_client::storage::message_media_cache_key(chat, 20);
    let unique_photo = crangram_client::storage::message_media_cache_key(chat, 21);
    save_media(&shared_photo, b"photo").expect("B photo");
    save_media("acct_b_only_old", b"b-private").expect("save B only");
    record_media_timestamp("acct_b_only_old", three_days_ago);
    save_media("shared_ab_old", b"shared-payload").expect("save shared");
    record_media_timestamp("shared_ab_old", three_days_ago);

    // Switch back to Account A (still OneDay retention), record an expired A-only blob and an
    // expired reference to the shared blob, then trigger pruning.
    s.client.dispatch(ClientCommand::SwitchAccount(ACCOUNT_A));
    assert!(s.tick_until(|c| c.snapshot_ref().accounts.active_account == Some(ACCOUNT_A)));

    s.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    save_media(&unique_photo, b"local").expect("A photo");
    record_media_timestamp(&shared_photo, now);
    let usage = s.client.storage_scan().measure();
    assert_eq!(usage.account, Some(ACCOUNT_A));
    assert!(
        usage
            .chats
            .iter()
            .any(|row| row.chat == chat && row.bytes == 5)
    );
    assert!(usage.shared_bytes >= 5);
    s.client.dispatch(ClientCommand::ClearChatCache {
        account: ACCOUNT_B,
        chat,
    });
    assert_eq!(
        s.client.storage_scan().measure(),
        usage,
        "a delayed confirmation from another account cannot clear local copies"
    );
    s.client.dispatch(ClientCommand::ClearChatCache {
        account: ACCOUNT_A,
        chat,
    });
    assert_eq!(
        load_media(&shared_photo).expect("lookup").as_deref(),
        Some(b"photo".as_slice())
    );
    assert!(load_media(&unique_photo).expect("lookup").is_none());
    s.client.dispatch(ClientCommand::OpenChat(None));
    save_media("acct_a_only_old", b"a-private").expect("save A only");
    record_media_timestamp("acct_a_only_old", three_days_ago);
    record_media_timestamp("shared_ab_old", three_days_ago);

    s.client.dispatch(ClientCommand::PruneExpiredCache);
    assert!(s.tick_until(|c| c.snapshot_ref().data_usage.last_pruned_count >= 1));

    assert_eq!(
        blob_store()
            .read(STORE_NAMESPACE, &media_blob_key("acct_a_only_old"))
            .expect("raw read A only"),
        None,
        "Account A's own expired blob must be evicted"
    );
    assert_eq!(
        blob_store()
            .read(STORE_NAMESPACE, &media_blob_key("acct_b_only_old"))
            .expect("raw read B only"),
        Some(b"b-private".to_vec()),
        "Account A's retention rule must NEVER evict Account B's blobs"
    );
    assert_eq!(
        blob_store()
            .read(STORE_NAMESPACE, &media_blob_key("shared_ab_old"))
            .expect("raw read shared"),
        Some(b"shared-payload".to_vec()),
        "shared blob still referenced by Account B must survive Account A's pruning"
    );

    // Once Account B also enables OneDay retention, both B-only and shared blobs can now be evicted.
    s.client.dispatch(ClientCommand::SwitchAccount(ACCOUNT_B));
    assert!(s.tick_until(|c| c.snapshot_ref().accounts.active_account == Some(ACCOUNT_B)));
    s.client
        .dispatch(ClientCommand::SetCacheRetention(CacheRetention::OneDay));
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().data_usage;
        st.cache_retention == CacheRetention::OneDay && st.last_pruned_count >= 2
    }));

    assert_eq!(
        blob_store()
            .read(STORE_NAMESPACE, &media_blob_key("acct_b_only_old"))
            .expect("raw read B only after B prune"),
        None
    );
    assert_eq!(
        blob_store()
            .read(STORE_NAMESPACE, &media_blob_key("shared_ab_old"))
            .expect("raw read shared after B prune"),
        None
    );
}

#[test]
fn chat_cache_exceptions_survive_restart_and_can_shorten_or_extend_the_default() {
    use crangram_client::{
        AuthStage, CacheRetention, CacheScope, ChatId, TelegramClient,
        storage::message_media_cache_key,
    };
    let mut app = SignedIn::new(|_| Reply::Silence);
    let chat = ChatId::Channel(55);
    let other = ChatId::User(55);
    let data = message_media_cache_key(chat, 19);
    let neighbor = message_media_cache_key(other, 19);
    app.client
        .dispatch(ClientCommand::SetCacheRetention(CacheRetention::Forever));
    app.client.dispatch(ClientCommand::SetCacheException {
        scope: CacheScope::Chat(chat),
        retention: Some(CacheRetention::OneDay),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .data_usage
            .cache_exceptions
            .get(&CacheScope::Chat(chat))
            == Some(&CacheRetention::OneDay)
    }));
    old(&data);
    old(&neighbor);
    app.client = TelegramClient::new();
    assert!(app.tick_until(|c| {
        let snapshot = c.snapshot_ref();
        matches!(snapshot.auth, AuthStage::Authorized)
            && snapshot.data_usage.cache_retention == CacheRetention::Forever
            && snapshot
                .data_usage
                .cache_exceptions
                .get(&CacheScope::Chat(chat))
                == Some(&CacheRetention::OneDay)
    }));
    assert!(!cached(&data), "restart honors a shorter exception");
    assert!(
        cached(&neighbor),
        "equal numeric IDs refer to different chats"
    );

    app.client.dispatch(ClientCommand::SetCacheException {
        scope: CacheScope::Chat(chat),
        retention: Some(CacheRetention::Forever),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .data_usage
            .cache_exceptions
            .get(&CacheScope::Chat(chat))
            == Some(&CacheRetention::Forever)
    }));
    old(&data);
    app.client
        .dispatch(ClientCommand::SetCacheRetention(CacheRetention::OneDay));
    assert!(
        app.tick_until(|c| c.snapshot_ref().data_usage.cache_retention == CacheRetention::OneDay)
    );
    assert!(cached(&data));
    assert!(!cached(&neighbor));
    app.client.dispatch(ClientCommand::PruneExpiredCache);
    assert!(app.tick_until(|c| c.snapshot_ref().data_usage.last_pruned_count == 0));
    assert!(cached(&data), "manual cleanup must respect Forever");
    old(&neighbor);
    app.client.dispatch(ClientCommand::SetCacheException {
        scope: CacheScope::Chat(chat),
        retention: None,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().data_usage.cache_exceptions.is_empty()));
    assert!(
        !cached(&data),
        "removing the override restores the account interval"
    );
    assert!(
        cached(&neighbor),
        "a chat edit must leave other chats untouched"
    );
    app.client.dispatch(ClientCommand::PruneExpiredCache);
    assert!(app.tick_until(|_| !cached(&neighbor)));
}

fn cached(key: &str) -> bool {
    use crangram_client::storage::{STORE_NAMESPACE, media_blob_key};
    cranpose_services::blob_store()
        .read(STORE_NAMESPACE, &media_blob_key(key))
        .expect("media")
        .is_some()
}

fn old(key: &str) {
    use crangram_client::{
        CacheRetention,
        storage::{record_media_timestamp, save_media},
    };
    save_media(key, b"local copy").expect("save");
    let age = CacheRetention::OneWeek
        .max_age_secs()
        .expect("finite interval");
    record_media_timestamp(
        key,
        (cranpose_services::unix_time_ms() / 1000).saturating_sub(age),
    );
}

#[test]
fn cache_categories_separate_broadcasts_from_supergroups_and_keep_chat_exceptions() {
    use crangram_client::{
        CacheRetention, CacheScope, ChatId, TelegramClient, storage::message_media_cache_key,
    };
    use crangram_tl::api::{enums, functions};

    use super::support::channel::{ChannelKind, channel, dialog_for_channel};

    let mut app = SignedIn::new(|body| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(body)
            && req.folder_id != Some(1)
        {
            let list = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![dialog_for_channel(71), dialog_for_channel(72)],
                messages: Vec::new(),
                topics: None,
                chats: vec![
                    channel(71, "Reading group", ChannelKind::Supergroup),
                    channel(72, "Announcements", ChannelKind::Broadcast),
                ],
                users: Vec::new(),
            }));
            return Reply::Result(list.to_bytes());
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));
    let supergroup = message_media_cache_key(ChatId::Channel(71), 1);
    let news = message_media_cache_key(ChatId::Channel(72), 1);
    let direct = message_media_cache_key(ChatId::User(71), 1);
    let basic = message_media_cache_key(ChatId::Group(71), 1);
    let keep = ChatId::Group(72);
    let quiet = message_media_cache_key(keep, 1);
    app.client
        .dispatch(ClientCommand::SetCacheRetention(CacheRetention::Forever));
    app.client.dispatch(ClientCommand::SetCacheException {
        scope: CacheScope::Chat(keep),
        retention: Some(CacheRetention::Forever),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().data_usage.cache_exceptions.len() == 1));
    for key in [&supergroup, &news, &direct, &basic, &quiet] {
        old(key);
    }
    app.client.dispatch(ClientCommand::SetCacheException {
        scope: CacheScope::Groups,
        retention: Some(CacheRetention::OneDay),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().data_usage.last_pruned_count == 2));
    assert!(!cached(&supergroup) && !cached(&basic));
    assert!(cached(&direct) && cached(&news) && cached(&quiet));
    app.client.dispatch(ClientCommand::SetCacheException {
        scope: CacheScope::Channels,
        retention: Some(CacheRetention::OneDay),
    });
    assert!(app.tick_until(|_| !cached(&news)));
    assert!(cached(&quiet) && cached(&direct));
    app.client.dispatch(ClientCommand::SetCacheException {
        scope: CacheScope::Channels,
        retention: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .data_usage
            .category_retention(CacheScope::Channels)
            == CacheRetention::Forever
    }));
    old(&news);
    old(&basic);
    old(&supergroup);
    let reopened = message_media_cache_key(ChatId::Channel(71), 2);
    old(&reopened);
    app.client = TelegramClient::new();
    assert!(
        cached(&supergroup) && cached(&news),
        "unknown peers must wait for Telegram"
    );
    crangram_client::storage::record_media_timestamp(
        &reopened,
        cranpose_services::unix_time_ms() / 1000,
    );
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.dialogs.len() >= 2
            && snap.data_usage.category_retention(CacheScope::Groups) == CacheRetention::OneDay
    }));
    assert_eq!(
        app.client.snapshot_ref().data_usage.pending_retention_chats,
        0
    );
    assert!(!cached(&supergroup), "the group rule should run after sync");
    assert!(
        cached(&reopened),
        "a fresh access beats the deferred decision"
    );
    assert!(!cached(&basic));
    assert!(
        cached(&news),
        "a confirmed broadcast must not inherit the group interval"
    );
    assert!(cached(&quiet));
    app.client.dispatch(ClientCommand::SetCacheException {
        scope: CacheScope::Private,
        retention: Some(CacheRetention::OneDay),
    });
    assert!(app.tick_until(|_| !cached(&direct)));
    assert!(cached(&quiet));
}
