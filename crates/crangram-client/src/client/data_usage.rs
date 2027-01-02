// Client RPC orchestration for account.getAutoDownloadSettings,
// account.saveAutoDownloadSettings, and persisted local data usage tracking (M13).

mod autoplay;
pub(super) use autoplay::set_autoplay;
pub(super) mod deferred_saves;
mod profiles;
mod retention;
mod rules;
use crangram_tl::api::types;
use cranpose_services::{blob_store, unix_time_ms};
use retention::prune_expired;
pub(super) use retention::resolve_retention;
pub(super) use rules::{
    handle_load_settings, handle_save_rules, handle_set_active_network, on_load_error,
    on_rules_saved, on_save_error, on_settings_loaded, resume,
};

use super::{TelegramClient, downloads};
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
    deferred: retention::Deferred,
    server: Option<types::account::AutoDownloadSettings>,
    sent: Option<(NetworkKind, AutoDownloadRuleSet)>,
    load_seq: u64,
    save_seq: u64,
    // When the totals first changed since they were saved.
    unsaved_since_ms: Option<u64>,
}

impl DataUsageRuntime {
    pub(crate) fn for_session(session: &crate::storage::SessionRecord) -> Self {
        let (cache_retention, cache_exceptions) =
            crate::storage::load_cache_retention_for_session(session);
        let mut state = DataUsageSettingsState {
            usage: load_persisted_totals(session),
            cache_retention,
            cache_exceptions,
            ..DataUsageSettingsState::default()
        };
        profiles::restore(session, &mut state);
        autoplay::restore(session, &mut state);
        Self {
            state,
            server: None,
            sent: None,
            deferred: Default::default(),
            load_seq: 0,
            save_seq: 0,
            unsaved_since_ms: None,
        }
    }
}

pub(crate) fn reload_for_session(c: &mut TelegramClient) {
    c.data_usage = DataUsageRuntime::for_session(&c.session);
}

pub(crate) fn reset_memory(c: &mut TelegramClient) {
    c.data_usage = DataUsageRuntime {
        state: DataUsageSettingsState::default(),
        server: None,
        sent: None,
        deferred: Default::default(),
        load_seq: 0,
        save_seq: 0,
        unsaved_since_ms: None,
    };
}

// Inspect the Cranpose snapshot only when deciding on a new automatic request.
// A metered hotspot must also satisfy the mobile limit. Keep explicit roaming rules.
pub(super) fn allows_transfer(c: &TelegramClient, kind: MediaUsageKind, bytes: u64) -> bool {
    use cranpose_services::{Connectivity, Metering, network_status};

    let state = &c.data_usage.state;
    let network = network_status();
    network.connectivity != Connectivity::Offline
        && state.allows_auto_download(kind, bytes)
        && (network.metering != Metering::Metered
            || state.active_network != NetworkKind::WiFi
            || state.cellular.allows_auto_download(kind, bytes))
}

pub(crate) fn handle_reset_usage(c: &mut TelegramClient) {
    let now = unix_time_ms() / 1000;
    c.data_usage.state.usage.reset(now);
    c.data_usage.unsaved_since_ms = None;
    persist_totals(&c.session, &c.data_usage.state.usage);
    c.data_usage.state.error = None;
    c.data_usage.state.status_message = Some("Data usage statistics reset.".into());
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

// Keep transfer and outgoing data intact. Only evict previews that have a
// download descriptor, plus avatar copies no longer owned by visible peers.
pub(super) fn trim(c: &mut TelegramClient, pressure: cranpose_services::MemoryPressure) {
    use cranpose_services::MemoryPressure;
    // The system may end an app that it asks for memory, or that nobody sees.
    deferred_saves::save_now(c);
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
    match prune_expired(c, None) {
        Ok(pruned) if pruned > 0 || !c.data_usage.deferred.is_empty() => {
            c.data_usage.state.last_pruned_count = pruned;
            c.mark_dirty_slices(DirtySlices::DATA_USAGE);
        }
        Ok(_) => {}
        Err(err) => set_error(c, format!("Could not clean up expired media. {err}")),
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

pub(super) fn cache_cleared(c: &mut TelegramClient) {
    c.data_usage.deferred.clear();
    c.data_usage.state.pending_retention_chats = 0;
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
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
            c.data_usage.state.status_message = if pruned == 0 {
                status.or_else(|| {
                    c.data_usage
                        .deferred
                        .is_empty()
                        .then(|| "No expired cached media to remove.".into())
                })
            } else {
                let prefix = status.map_or_else(String::new, |s| format!("{s} "));
                Some(format!("{prefix}Removed {pruned} expired items."))
            };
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
    deferred_saves::note_totals(c);
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let had_work = c.data_usage.state.loaded_from_server
        || c.data_usage.state.loading
        || c.data_usage.state.saving;
    c.data_usage.load_seq = c.data_usage.load_seq.wrapping_add(1);
    c.data_usage.save_seq = c.data_usage.save_seq.wrapping_add(1);
    c.data_usage.state.loading = false;
    c.data_usage.state.saving = false;
    c.data_usage.server = None;
    c.data_usage.sent = None;
    c.data_usage.state.loaded_from_server = false;
    if had_work {
        c.mark_dirty_slices(DirtySlices::DATA_USAGE);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    profiles::clear(&c.session);
    autoplay::clear(&c.session);
    let key = crate::storage::scoped_key_for_session(&c.session, DATA_USAGE_KEY);
    let store = blob_store();
    let _ = store.remove(STORE_NAMESPACE, &key);
    let _ = store.flush();
    reset_memory(c);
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
