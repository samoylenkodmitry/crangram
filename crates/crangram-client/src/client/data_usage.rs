// Client RPC orchestration for account.getAutoDownloadSettings,
// account.saveAutoDownloadSettings, and persisted local data usage tracking (M13).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};
use cranpose_services::{blob_store, unix_time_ms};

use super::{PendingRpc, TelegramClient, downloads, format_rpc_error, tracked_rpc};
use crate::{
    AutoDownloadRuleSet, CacheRetention, CacheScope, ChatId, DataUsageSettingsState,
    DataUsageTotals, DirtySlices, MediaUsageKind, NetworkKind, TransferDirection,
    media::{CloudDocKind, DownloadTarget},
};

const STORE_NAMESPACE: &str = "crangram";
const DATA_USAGE_KEY: &str = "data_usage_v1";

#[derive(Clone, Debug)]
pub(crate) struct DataUsageRuntime {
    pub(crate) state: DataUsageSettingsState,
    pub(crate) load_seq: u64,
    pub(crate) save_seq: u64,
}

impl DataUsageRuntime {
    pub(crate) fn for_session(session: &crate::storage::SessionRecord) -> Self {
        let (cache_retention, cache_exceptions) =
            crate::storage::load_cache_retention_for_session(session);
        Self {
            state: DataUsageSettingsState {
                usage: load_persisted_totals(session),
                cache_retention,
                cache_exceptions,
                ..DataUsageSettingsState::default()
            },
            load_seq: 0,
            save_seq: 0,
        }
    }
}

pub(crate) fn reload_for_session(c: &mut TelegramClient) {
    c.data_usage = DataUsageRuntime::for_session(&c.session);
}

pub(crate) fn reset_memory(c: &mut TelegramClient) {
    c.data_usage = DataUsageRuntime {
        state: DataUsageSettingsState::default(),
        load_seq: 0,
        save_seq: 0,
    };
}

pub(crate) fn handle_load_settings(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    if c.data_usage.state.loading {
        return;
    }
    c.data_usage.load_seq = c.data_usage.load_seq.wrapping_add(1);
    let seq = c.data_usage.load_seq;
    c.data_usage.state.loading = true;
    c.data_usage.state.error = None;
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetAutoDownloadSettings,
        PendingRpc::GetAutoDownloadSettings { seq },
    ) {
        c.data_usage.state.loading = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(crate) fn on_settings_loaded(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.data_usage.load_seq {
        return;
    }
    c.data_usage.state.loading = false;
    let Ok(resp) = types::account::AutoDownloadSettings::from_bytes(body) else {
        set_error(
            c,
            "Unexpected auto-download settings payload from Telegram.".into(),
        );
        return;
    };
    c.data_usage.state.roaming = decode_rules(&resp.low);
    c.data_usage.state.cellular = decode_rules(&resp.medium);
    c.data_usage.state.wifi = decode_rules(&resp.high);
    c.data_usage.state.loaded_from_server = true;
    c.data_usage.state.error = None;
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(crate) fn handle_set_active_network(c: &mut TelegramClient, network: NetworkKind) {
    if c.data_usage.state.active_network == network {
        return;
    }
    c.data_usage.state.active_network = network;
    c.data_usage.state.status_message = Some(format!(
        "Active auto-download profile: {}.",
        network.label()
    ));
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(crate) fn handle_save_rules(
    c: &mut TelegramClient,
    network: NetworkKind,
    rules: AutoDownloadRuleSet,
) {
    let clamped = AutoDownloadRuleSet {
        photo_size_max: rules.photo_size_max.max(0),
        video_size_max: rules.video_size_max.max(0),
        file_size_max: rules.file_size_max.max(0),
        ..rules
    };
    match network {
        NetworkKind::WiFi => c.data_usage.state.wifi = clamped,
        NetworkKind::Cellular => c.data_usage.state.cellular = clamped,
        NetworkKind::Roaming => c.data_usage.state.roaming = clamped,
    }
    c.data_usage.state.error = None;
    c.data_usage.state.status_message = None;

    if !c.link.is_ready() {
        c.data_usage.state.status_message = Some(format!(
            "Saved {} rules locally (will sync when connected).",
            network.label()
        ));
        c.mark_dirty_slices(DirtySlices::DATA_USAGE);
        return;
    }

    c.data_usage.save_seq = c.data_usage.save_seq.wrapping_add(1);
    let seq = c.data_usage.save_seq;
    c.data_usage.state.saving = true;
    let req = functions::account::SaveAutoDownloadSettings {
        low: network == NetworkKind::Roaming,
        high: network == NetworkKind::WiFi,
        settings: encode_rules(clamped),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SaveAutoDownloadSettings { seq, network },
    ) {
        c.data_usage.state.saving = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(crate) fn on_rules_saved(c: &mut TelegramClient, seq: u64, network: NetworkKind) {
    if seq != c.data_usage.save_seq {
        return;
    }
    c.data_usage.state.saving = false;
    c.data_usage.state.error = None;
    c.data_usage.state.status_message =
        Some(format!("Saved {} auto-download rules.", network.label()));
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(crate) fn handle_reset_usage(c: &mut TelegramClient) {
    let now = unix_time_ms() / 1000;
    c.data_usage.state.usage.reset(now);
    persist_totals(&c.session, &c.data_usage.state.usage);
    c.data_usage.state.error = None;
    c.data_usage.state.status_message = Some("Data usage statistics reset.".into());
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

// Only a full sweep may touch unclassified files. During sign-in the channel
// directory can be empty. Never assume a supergroup is a broadcast channel.
fn retention_for(
    c: &TelegramClient,
    owner: Option<ChatId>,
    only: Option<CacheScope>,
) -> Option<CacheRetention> {
    let policy = &c.data_usage.state;
    let Some(chat) = owner else {
        return only.is_none().then_some(policy.cache_retention);
    };
    let scope = CacheScope::Chat(chat);
    if matches!(only, Some(CacheScope::Chat(selected)) if selected != chat) {
        return None;
    }
    if let Some(window) = policy.cache_exceptions.get(&scope) {
        return (only.is_none() || only == Some(scope)).then_some(*window);
    }
    let category = match chat {
        ChatId::User(_) => Some(CacheScope::Private),
        ChatId::Group(_) => Some(CacheScope::Groups),
        ChatId::Secret(_) => None,
        ChatId::Channel(id) => {
            let Some(info) = c.chats.get(&id).filter(|entry| entry.is_channel) else {
                let groups = policy.category_retention(CacheScope::Groups);
                let channels = policy.category_retention(CacheScope::Channels);
                return (groups == channels && (only.is_none() || only == Some(scope)))
                    .then_some(groups);
            };
            Some(if info.is_broadcast {
                CacheScope::Channels
            } else {
                CacheScope::Groups
            })
        }
    };
    if only.is_some() && only != Some(scope) && only != category {
        return None;
    }
    Some(category.map_or(policy.cache_retention, |kind| {
        policy.category_retention(kind)
    }))
}

fn prune_expired(
    c: &mut TelegramClient,
    only: Option<CacheScope>,
) -> Result<usize, crate::error::ClientError> {
    let policy = &c.data_usage.state;
    let default = policy.cache_retention;
    if default == CacheRetention::Forever && policy.cache_exceptions.values().all(|r| *r == default)
    {
        return Ok(0);
    }
    let keep = downloads::retained_files(c);
    let removed = crate::storage::prune_media_cache_for_session(
        &c.session,
        unix_time_ms() / 1000,
        |media| retention_for(c, crate::storage::media_owner(media), only)?.max_age_secs(),
        &keep,
    )?;
    if removed > 0 {
        c.cached_media_keys = crate::storage::list_media_keys();
    }
    Ok(removed)
}

// Keep transfer and outgoing data intact. Only evict previews that have a
// download descriptor, plus avatar copies no longer owned by visible peers.
pub(super) fn trim(c: &mut TelegramClient, pressure: cranpose_services::MemoryPressure) {
    use cranpose_services::MemoryPressure;
    let store = &mut c.effects_dice_emoji;
    let mut changed = false;
    for (id, entry) in &mut store.state.previews {
        if matches!(entry, crate::EffectPreview::Ready(_))
            && store.preview_documents.contains_key(id)
        {
            *entry = crate::EffectPreview::Available;
            changed = true;
        }
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::EFFECTS_DICE_EMOJI);
    }
    if pressure == MemoryPressure::UiHidden {
        return;
    }
    let retain = [
        c.active_chat,
        c.chat_info.as_ref().map(|p| p.chat),
        c.session.user_id.map(ChatId::User),
        c.discussion
            .as_ref()
            .and_then(|thread| thread.view.group_chat),
    ]
    .map(|peer| peer.map(ChatId::stable_key));
    c.avatar_cache
        .retain(|key, _| c.dialogs.contains_key(key) || retain.contains(&Some(*key)));
    c.avatar_cache.shrink_to_fit();
    c.queued_avatars.clear();
    c.queued_avatars.shrink_to_fit();
    c.cached_media_keys.shrink_to_fit();
    if pressure == MemoryPressure::Critical {
        for messages in c.messages.values_mut() {
            messages.shrink_to_fit();
        }
        c.messages.shrink_to_fit();
        c.users.shrink_to_fit();
        c.chats.shrink_to_fit();
        c.message_media_ids.shrink_to_fit();
        c.pending_doc_downloads.shrink_to_fit();
        cranpose_services::release_free_memory();
    }
}

pub(crate) fn prune_expired_on_startup(c: &mut TelegramClient) {
    if let Ok(pruned) = prune_expired(c, None)
        && pruned > 0
    {
        c.data_usage.state.last_pruned_count = pruned;
        c.mark_dirty_slices(DirtySlices::DATA_USAGE);
    }
}

pub(crate) fn handle_set_cache_retention(c: &mut TelegramClient, retention: CacheRetention) {
    apply_policy(c, retention, None);
}

pub(crate) fn handle_exception(
    c: &mut TelegramClient,
    scope: CacheScope,
    retention: Option<CacheRetention>,
) {
    if !matches!(scope, CacheScope::Chat(chat) if chat.is_secret()) {
        apply_policy(
            c,
            c.data_usage.state.cache_retention,
            Some((scope, retention)),
        );
    }
}

fn apply_policy(
    c: &mut TelegramClient,
    default: CacheRetention,
    change: Option<(CacheScope, Option<CacheRetention>)>,
) {
    let mut overrides = c.data_usage.state.cache_exceptions.clone();
    if let Some((scope, window)) = change {
        if let Some(window) = window {
            overrides.insert(scope, window);
        } else {
            overrides.remove(&scope);
        }
    }
    // Preserve the previous policy and all files if durable storage rejects the edit.
    if let Err(err) =
        crate::storage::save_cache_retention_for_session(&c.session, default, &overrides)
    {
        c.data_usage.state.status_message = None;
        c.data_usage.state.error = Some(format!("Could not save media retention. {err}"));
        c.mark_dirty_slices(DirtySlices::DATA_USAGE);
        return;
    }
    c.data_usage.state.cache_retention = default;
    c.data_usage.state.cache_exceptions = overrides;
    let status = match change {
        None => format!("Keep media set to {}.", default.label()),
        Some((scope, Some(window))) => {
            format!("{} · Keep media for {}.", scope.label(), window.label())
        }
        Some((scope, None)) => format!("{} · Restored the default interval.", scope.label()),
    };
    report_pruning(c, Some(status), change.map(|(scope, _)| scope));
}

pub(crate) fn handle_prune_expired_cache(c: &mut TelegramClient) {
    report_pruning(c, None, None);
}

fn report_pruning(c: &mut TelegramClient, status: Option<String>, only: Option<CacheScope>) {
    c.data_usage.state.error = None;
    c.data_usage.state.status_message = None;
    match prune_expired(c, only) {
        Ok(pruned) => {
            c.data_usage.state.last_pruned_count = pruned;
            c.data_usage.state.status_message = Some(if pruned == 0 {
                status.unwrap_or_else(|| "No expired cached media to remove.".into())
            } else {
                let prefix = status.map_or_else(String::new, |s| format!("{s} "));
                format!("{prefix}Removed {pruned} expired items.")
            });
        }
        Err(err) => {
            c.data_usage.state.error = Some(format!("Failed to prune old media cache: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(crate) fn record_completed_download(
    c: &mut TelegramClient,
    target: &DownloadTarget,
    bytes: usize,
) {
    let kind = match target {
        DownloadTarget::PeerAvatar { .. }
        | DownloadTarget::EffectSticker { .. }
        | DownloadTarget::CustomEmojiAsset { .. }
        | DownloadTarget::CloudPhoto { .. }
        | DownloadTarget::CloudDocumentThumb { .. } => MediaUsageKind::Photos,
        DownloadTarget::Ringtone { .. } => MediaUsageKind::AudioVoice,
        DownloadTarget::CloudDocument { kind, .. } => match kind {
            CloudDocKind::Video | CloudDocKind::Motion { .. } => MediaUsageKind::Videos,
            CloudDocKind::Voice | CloudDocKind::Audio => MediaUsageKind::AudioVoice,
            CloudDocKind::File => MediaUsageKind::Files,
            CloudDocKind::Sticker => MediaUsageKind::Photos,
        },
        DownloadTarget::SecretFile {
            is_photo, is_voice, ..
        } => {
            if *is_photo {
                MediaUsageKind::Photos
            } else if *is_voice {
                MediaUsageKind::AudioVoice
            } else {
                MediaUsageKind::Files
            }
        }
    };
    record_bytes(c, kind, TransferDirection::Received, bytes as u64);
}

pub(crate) fn record_bytes(
    c: &mut TelegramClient,
    kind: MediaUsageKind,
    direction: TransferDirection,
    bytes: u64,
) {
    if bytes == 0 {
        return;
    }
    if c.data_usage.state.usage.since_unix_secs == 0 {
        c.data_usage.state.usage.since_unix_secs = unix_time_ms() / 1000;
    }
    c.data_usage.state.usage.record(kind, direction, bytes);
    persist_totals(&c.session, &c.data_usage.state.usage);
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.data_usage.state.loading = false;
    c.data_usage.state.saving = false;
    set_error(c, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let had_work = c.data_usage.state.loading || c.data_usage.state.saving;
    c.data_usage.load_seq = c.data_usage.load_seq.wrapping_add(1);
    c.data_usage.save_seq = c.data_usage.save_seq.wrapping_add(1);
    c.data_usage.state.loading = false;
    c.data_usage.state.saving = false;
    if had_work {
        c.mark_dirty_slices(DirtySlices::DATA_USAGE);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    let key = crate::storage::scoped_key_for_session(&c.session, DATA_USAGE_KEY);
    let store = blob_store();
    let _ = store.remove(STORE_NAMESPACE, &key);
    let _ = store.flush();
    reset_memory(c);
}

fn decode_rules(tl: &types::AutoDownloadSettings) -> AutoDownloadRuleSet {
    AutoDownloadRuleSet {
        disabled: tl.disabled,
        photo_size_max: tl.photo_size_max.max(0),
        video_size_max: tl.video_size_max.max(0),
        file_size_max: tl.file_size_max.max(0),
        video_preload_large: tl.video_preload_large,
        audio_preload_next: tl.audio_preload_next,
        stories_preload: tl.stories_preload,
        phonecalls_less_data: tl.phonecalls_less_data,
    }
}

fn encode_rules(rules: AutoDownloadRuleSet) -> types::AutoDownloadSettings {
    types::AutoDownloadSettings {
        disabled: rules.disabled,
        video_preload_large: rules.video_preload_large,
        audio_preload_next: rules.audio_preload_next,
        phonecalls_less_data: rules.phonecalls_less_data,
        stories_preload: rules.stories_preload,
        photo_size_max: rules.photo_size_max,
        video_size_max: rules.video_size_max,
        file_size_max: rules.file_size_max,
        video_upload_maxbitrate: 0,
        small_queue_active_operations_max: 4,
        large_queue_active_operations_max: 2,
    }
}

fn load_persisted_totals(session: &crate::storage::SessionRecord) -> DataUsageTotals {
    let key = crate::storage::scoped_key_for_session(session, DATA_USAGE_KEY);
    match blob_store().read(STORE_NAMESPACE, &key) {
        Ok(Some(bytes)) => DataUsageTotals::decode_bytes(&bytes).unwrap_or_default(),
        _ => DataUsageTotals::default(),
    }
}

fn persist_totals(session: &crate::storage::SessionRecord, totals: &DataUsageTotals) {
    let key = crate::storage::scoped_key_for_session(session, DATA_USAGE_KEY);
    let store = blob_store();
    let encoded = totals.encode_bytes();
    if let Err(err) = store.write(STORE_NAMESPACE, &key, &encoded) {
        log::warn!("failed to persist data usage totals: {err}");
        return;
    }
    let _ = store.flush();
}

fn set_error(c: &mut TelegramClient, message: String) {
    c.data_usage.state.error = Some(message);
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}
