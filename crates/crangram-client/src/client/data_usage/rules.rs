use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};

use super::{AutoDownloadRuleSet, DirtySlices, NetworkKind, TelegramClient, profiles, set_error};
use crate::{
    DownloadRuleSync,
    client::{PendingRpc, format_rpc_error, tracked_rpc},
};

pub(in crate::client) fn handle_load_settings(c: &mut TelegramClient) {
    if !c.link.is_ready() {
        return;
    }
    if c.data_usage.state.loading || c.data_usage.state.saving {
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

fn encode_rules(
    rules: AutoDownloadRuleSet,
    original: &types::AutoDownloadSettings,
) -> types::AutoDownloadSettings {
    types::AutoDownloadSettings {
        disabled: rules.disabled,
        video_preload_large: rules.video_preload_large,
        audio_preload_next: rules.audio_preload_next,
        phonecalls_less_data: rules.phonecalls_less_data,
        stories_preload: rules.stories_preload,
        photo_size_max: rules.photo_size_max,
        video_size_max: rules.video_size_max,
        file_size_max: rules.file_size_max,
        video_upload_maxbitrate: original.video_upload_maxbitrate,
        small_queue_active_operations_max: original.small_queue_active_operations_max,
        large_queue_active_operations_max: original.large_queue_active_operations_max,
    }
}

fn preset(
    server: &types::account::AutoDownloadSettings,
    network: NetworkKind,
) -> &types::AutoDownloadSettings {
    match network {
        NetworkKind::WiFi => &server.high,
        NetworkKind::Cellular => &server.medium,
        NetworkKind::Roaming => &server.low,
    }
}

pub(in crate::client) fn on_settings_loaded(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.data_usage.load_seq || !c.data_usage.state.loading {
        return;
    }
    let state = &mut c.data_usage.state;
    state.loading = false;
    let Ok(server) = types::account::AutoDownloadSettings::from_bytes(body) else {
        set_error(
            c,
            "Unexpected auto-download settings payload from Telegram.".into(),
        );
        return;
    };
    for network in profiles::NETWORKS {
        let remote = decode_rules(preset(&server, network));
        if !state.rule_sync.contains_key(&network) {
            profiles::set(state, network, remote);
        } else if remote == state.rules_for(network) {
            // A disconnect can lose the response to a successful save.
            state.rule_sync.remove(&network);
        }
    }
    c.data_usage.server = Some(server);
    state.loaded_from_server = true;
    state.error = profiles::persist(&c.session, state).err();
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
    resume(c);
}

pub(in crate::client) fn handle_set_active_network(c: &mut TelegramClient, network: NetworkKind) {
    let state = &mut c.data_usage.state;
    if state.active_network == network {
        return;
    }
    let previous = std::mem::replace(&mut state.active_network, network);
    if let Err(error) = profiles::persist(&c.session, state) {
        state.active_network = previous;
        set_error(c, error);
        return;
    }
    state.error = None;
    state.status_message = Some(format!(
        "Active auto-download profile: {}.",
        network.label()
    ));
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(in crate::client) fn handle_save_rules(
    c: &mut TelegramClient,
    network: NetworkKind,
    rules: AutoDownloadRuleSet,
) {
    let state = &mut c.data_usage.state;
    let before = state.rules_for(network);
    let previous = state.rule_sync.insert(network, DownloadRuleSync::Queued);
    profiles::set(state, network, rules);
    if let Err(error) = profiles::persist(&c.session, state) {
        profiles::set(state, network, before);
        if let Some(sync) = previous {
            state.rule_sync.insert(network, sync);
        } else {
            state.rule_sync.remove(&network);
        }
        set_error(c, error);
        return;
    }
    state.error = None;
    state.status_message = None;
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
    resume(c);
}

// Only readiness, an explicit user action or a completed RPC advances the queue.
pub(in crate::client) fn resume(c: &mut TelegramClient) {
    let usage = &mut c.data_usage;
    if !c.link.is_ready() || usage.state.loading || usage.state.saving {
        return;
    }
    let Some(network) = usage
        .state
        .rule_sync
        .iter()
        .find_map(|(&network, &status)| (status == DownloadRuleSync::Queued).then_some(network))
    else {
        return;
    };
    let Some(server) = usage.server.as_ref() else {
        handle_load_settings(c);
        return;
    };
    let rules = usage.state.rules_for(network);
    usage.save_seq = usage.save_seq.wrapping_add(1);
    let req = functions::account::SaveAutoDownloadSettings {
        low: network == NetworkKind::Roaming,
        high: network == NetworkKind::WiFi,
        settings: encode_rules(rules, preset(server, network)),
    };
    if let Err(error) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SaveAutoDownloadSettings {
            seq: usage.save_seq,
            network,
        },
    ) {
        set_error(c, error);
        return;
    }
    usage.sent = Some((network, rules));
    usage.state.saving = true;
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}

pub(in crate::client) fn on_rules_saved(
    c: &mut TelegramClient,
    seq: u64,
    network: NetworkKind,
    body: &[u8],
) {
    let result = match bool::from_bytes(body) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!("Telegram rejected the {} rules.", network.label())),
        Err(_) => Err(format!(
            "Telegram did not confirm the {} rules.",
            network.label()
        )),
    };
    finish(c, seq, network, result);
}

pub(in crate::client) fn on_save_error(
    c: &mut TelegramClient,
    seq: u64,
    network: NetworkKind,
    error: &RpcErrorInfo,
) {
    finish(c, seq, network, Err(format_rpc_error(error)));
}

pub(in crate::client) fn on_load_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq == c.data_usage.load_seq && c.data_usage.state.loading {
        c.data_usage.state.loading = false;
        set_error(c, format_rpc_error(error));
    }
}

fn finish(c: &mut TelegramClient, seq: u64, network: NetworkKind, result: Result<(), String>) {
    let usage = &mut c.data_usage;
    let Some((sent_network, sent_rules)) = usage.sent else {
        return;
    };
    if seq != usage.save_seq || network != sent_network {
        return;
    }
    usage.sent = None;
    let state = &mut usage.state;
    state.saving = false;
    if state.rules_for(network) == sent_rules {
        match result {
            Ok(()) => {
                state.rule_sync.remove(&network);
                state.status_message =
                    Some(format!("Saved {} auto-download rules.", network.label()));
            }
            Err(error) => {
                state.rule_sync.insert(network, DownloadRuleSync::Retry);
                state.status_message = None;
                state.error = Some(error);
            }
        }
        if let Err(error) = profiles::persist(&c.session, state) {
            state.error = Some(error);
        }
    }
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
    resume(c);
}
