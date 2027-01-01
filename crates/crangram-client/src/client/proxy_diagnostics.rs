// Client runtime for proxy configuration, per-network activation, cooperative TCP proxy probing,
// help.getNearestDc RPC diagnostics, and visible recovery from stale access data (X05).

use core::net::{IpAddr, SocketAddr};

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};
use cranpose_services::{TcpStreamHandle, blob_store, sockets, unix_time_ms};

use super::{PendingRpc, TelegramClient, format_rpc_error, tracked_rpc};
use crate::{
    ConnectionDiagnostics, ConnectionStatus, DirtySlices, MAX_SAVED_PROXIES, ProxyDiagnosticsState,
    ProxyDraft, ProxyEnableAction, ProxyEndpoint, ProxyNetworkProfile, StaleAccessState,
    decode_proxies, encode_proxies, validate_proxy_draft,
};

const STORE_NAMESPACE: &str = "crangram";
const PROXIES_KEY: &str = "crangram_proxies_v1";
const PROBE_TIMEOUT_MS: u64 = 5_000;

pub(crate) struct ActiveTcpProbe {
    pub(crate) proxy_id: u64,
    pub(crate) tcp: TcpStreamHandle,
    pub(crate) started_ms: u64,
}

pub(crate) struct ProxyDiagnosticsRuntime {
    pub(crate) state: ProxyDiagnosticsState,
    pub(crate) next_proxy_id: u64,
    pub(crate) diag_seq: u64,
    pub(crate) diag_started_ms: Option<u64>,
    pub(crate) active_probe: Option<ActiveTcpProbe>,
}

impl Default for ProxyDiagnosticsRuntime {
    fn default() -> Self {
        let (use_proxy, active_proxy_id, proxies) = load_persisted_proxies();
        let next_proxy_id = proxies
            .iter()
            .map(|p| p.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let mut state = ProxyDiagnosticsState {
            proxies,
            active_proxy_id,
            use_proxy,
            network_profile: ProxyNetworkProfile::WiFi,
            probing_proxy_id: None,
            diagnostics: ConnectionDiagnostics::default(),
            status_message: None,
            error: None,
        };
        refresh_effective_proxy_fields(&mut state);
        Self {
            state,
            next_proxy_id,
            diag_seq: 0,
            diag_started_ms: None,
            active_probe: None,
        }
    }
}

pub(crate) fn handle_add_proxy(c: &mut TelegramClient, draft: ProxyDraft) {
    if c.proxy_diag.state.proxies.len() >= MAX_SAVED_PROXIES {
        set_error(
            c,
            "Saved proxy limit reached (32). Remove one first.".into(),
        );
        return;
    }
    let clean = match validate_proxy_draft(&draft) {
        Ok(valid) => valid,
        Err(msg) => {
            set_error(c, msg.to_owned());
            return;
        }
    };
    let id = c.proxy_diag.next_proxy_id;
    c.proxy_diag.next_proxy_id = c.proxy_diag.next_proxy_id.saturating_add(1);
    let label = format!("{}:{}", clean.server, clean.port);
    c.proxy_diag.state.proxies.push(ProxyEndpoint {
        id,
        server: clean.server,
        port: clean.port,
        kind: clean.kind,
        enabled_on_wifi: clean.enabled_on_wifi,
        enabled_on_cellular: clean.enabled_on_cellular,
        enabled_on_roaming: clean.enabled_on_roaming,
        last_ping_ms: None,
        last_probe_error: None,
    });
    if c.proxy_diag.state.active_proxy_id.is_none() {
        c.proxy_diag.state.active_proxy_id = Some(id);
    }
    c.proxy_diag.state.error = None;
    c.proxy_diag.state.status_message = Some(format!("Added proxy {label}."));
    persist_and_apply_proxy(c);
}

pub(crate) fn handle_remove_proxy(c: &mut TelegramClient, proxy_id: u64) {
    let before = c.proxy_diag.state.proxies.len();
    c.proxy_diag.state.proxies.retain(|p| p.id != proxy_id);
    if c.proxy_diag.state.proxies.len() == before {
        return;
    }
    if c.proxy_diag.state.active_proxy_id == Some(proxy_id) {
        c.proxy_diag.state.active_proxy_id = c.proxy_diag.state.proxies.first().map(|p| p.id);
        if c.proxy_diag.state.active_proxy_id.is_none() {
            c.proxy_diag.state.use_proxy = false;
        }
    }
    if c.proxy_diag
        .active_probe
        .as_ref()
        .is_some_and(|p| p.proxy_id == proxy_id)
    {
        if let Some(mut probe) = c.proxy_diag.active_probe.take() {
            let _ = probe.tcp.shutdown();
        }
        c.proxy_diag.state.probing_proxy_id = None;
    }
    c.proxy_diag.state.error = None;
    c.proxy_diag.state.status_message = Some("Removed proxy.".into());
    persist_and_apply_proxy(c);
}

pub(crate) fn handle_select_proxy(c: &mut TelegramClient, proxy_id: u64) {
    if !c.proxy_diag.state.proxies.iter().any(|p| p.id == proxy_id) {
        set_error(c, "Selected proxy does not exist.".into());
        return;
    }
    c.proxy_diag.state.active_proxy_id = Some(proxy_id);
    c.proxy_diag.state.error = None;
    c.proxy_diag.state.status_message = Some("Selected active proxy.".into());
    persist_and_apply_proxy(c);
}

pub(crate) fn handle_set_use_proxy(c: &mut TelegramClient, action: ProxyEnableAction) {
    let enable = action == ProxyEnableAction::Enable;
    if enable && c.proxy_diag.state.active_proxy_id.is_none() {
        set_error(
            c,
            "Add and select a proxy before enabling proxy mode.".into(),
        );
        return;
    }
    c.proxy_diag.state.use_proxy = enable;
    c.proxy_diag.state.error = None;
    c.proxy_diag.state.status_message = Some(if enable {
        "Proxy routing enabled.".into()
    } else {
        "Switched to direct Telegram connection.".into()
    });
    persist_and_apply_proxy(c);
}

pub(crate) fn handle_set_network_profile(c: &mut TelegramClient, profile: ProxyNetworkProfile) {
    if c.proxy_diag.state.network_profile == profile {
        return;
    }
    c.proxy_diag.state.network_profile = profile;
    c.proxy_diag.state.error = None;
    c.proxy_diag.state.status_message =
        Some(format!("Proxy network profile: {}.", profile.label()));
    persist_and_apply_proxy(c);
}

pub(crate) fn handle_probe_proxy(c: &mut TelegramClient, proxy_id: u64) {
    let Some(proxy) = c
        .proxy_diag
        .state
        .proxies
        .iter()
        .find(|p| p.id == proxy_id)
        .cloned()
    else {
        set_error(c, "Proxy not found for connectivity test.".into());
        return;
    };
    if let Some(mut old) = c.proxy_diag.active_probe.take() {
        let _ = old.tcp.shutdown();
    }
    let Ok(ip) = proxy.server.parse::<IpAddr>() else {
        if let Some(entry) = c
            .proxy_diag
            .state
            .proxies
            .iter_mut()
            .find(|p| p.id == proxy_id)
        {
            entry.last_ping_ms = None;
            entry.last_probe_error = Some("Use an IP address for direct TCP ping probe.".into());
        }
        c.proxy_diag.state.probing_proxy_id = None;
        c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
        return;
    };
    let addr = SocketAddr::from((ip, proxy.port));
    match sockets().connect_tcp(addr) {
        Ok(mut tcp) => {
            let wake = c.wake.clone();
            if let Err(err) = tcp.on_ready(move |_| {
                let _ = wake.try_send(());
            }) && !matches!(err, cranpose_services::SocketError::Unsupported)
            {
                finish_probe_error(c, proxy_id, err.to_string());
                return;
            }
            c.proxy_diag.active_probe = Some(ActiveTcpProbe {
                proxy_id,
                tcp,
                started_ms: unix_time_ms(),
            });
            c.proxy_diag.state.probing_proxy_id = Some(proxy_id);
            c.proxy_diag.state.error = None;
            c.proxy_diag.state.status_message =
                Some(format!("Probing {}…", proxy.endpoint_label()));
        }
        Err(err) => {
            if let Some(entry) = c
                .proxy_diag
                .state
                .proxies
                .iter_mut()
                .find(|p| p.id == proxy_id)
            {
                entry.last_ping_ms = None;
                entry.last_probe_error = Some(err.to_string());
            }
            c.proxy_diag.state.probing_proxy_id = None;
        }
    }
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}

pub(super) fn deadline(c: &TelegramClient) -> Option<u64> {
    c.proxy_diag
        .active_probe
        .as_ref()
        .map(|p| p.started_ms.saturating_add(PROBE_TIMEOUT_MS))
}

pub(crate) fn tick_probe(c: &mut TelegramClient, now_ms: u64) {
    let Some(mut probe) = c.proxy_diag.active_probe.take() else {
        return;
    };
    let elapsed = now_ms.saturating_sub(probe.started_ms);
    if elapsed >= PROBE_TIMEOUT_MS {
        let _ = probe.tcp.shutdown();
        finish_probe_error(c, probe.proxy_id, "Proxy probe timed out.".into());
        return;
    }
    match probe.tcp.poll_connect() {
        Ok(false) => {
            c.proxy_diag.active_probe = Some(probe);
        }
        Ok(true) => {
            let _ = probe.tcp.shutdown();
            let rtt = u32::try_from(elapsed).unwrap_or(u32::MAX);
            if let Some(entry) = c
                .proxy_diag
                .state
                .proxies
                .iter_mut()
                .find(|p| p.id == probe.proxy_id)
            {
                entry.last_ping_ms = Some(rtt);
                entry.last_probe_error = None;
            }
            c.proxy_diag.state.probing_proxy_id = None;
            c.proxy_diag.state.status_message = Some(format!("Proxy reachable ({rtt} ms)."));
            c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
        }
        Err(err) => {
            let _ = probe.tcp.shutdown();
            finish_probe_error(c, probe.proxy_id, err.to_string());
        }
    }
}

pub(crate) fn handle_run_diagnostics(c: &mut TelegramClient) {
    c.proxy_diag.state.diagnostics.home_dc = c.session.home_dc.bare_id();
    refresh_effective_proxy_fields(&mut c.proxy_diag.state);
    if !c.link.is_ready() {
        set_error(
            c,
            "Connect to Telegram before running live DC diagnostics.".into(),
        );
        return;
    }
    c.proxy_diag.diag_seq = c.proxy_diag.diag_seq.wrapping_add(1);
    let seq = c.proxy_diag.diag_seq;
    c.proxy_diag.diag_started_ms = Some(unix_time_ms());
    c.proxy_diag.state.diagnostics.probing_dc = true;
    c.proxy_diag.state.error = None;
    c.proxy_diag.state.status_message = Some("Measuring Telegram DC latency…".into());
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::help::GetNearestDc,
        PendingRpc::GetNearestDcDiag { seq },
    ) {
        c.proxy_diag.state.diagnostics.probing_dc = false;
        c.proxy_diag.diag_started_ms = None;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}

pub(crate) fn on_nearest_dc_diag(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    if seq != c.proxy_diag.diag_seq {
        return;
    }
    c.proxy_diag.state.diagnostics.probing_dc = false;
    let rtt = c
        .proxy_diag
        .diag_started_ms
        .take()
        .map(|started| u32::try_from(now_ms.saturating_sub(started)).unwrap_or(u32::MAX));
    let Ok(nearest) = types::NearestDc::from_bytes(body) else {
        set_error(c, "Unexpected nearest-DC response from Telegram.".into());
        return;
    };
    c.proxy_diag.state.diagnostics.home_dc = i16::try_from(nearest.this_dc).unwrap_or(2);
    c.proxy_diag.state.diagnostics.nearest_dc = i16::try_from(nearest.nearest_dc).ok();
    c.proxy_diag.state.diagnostics.country_code = Some(nearest.country);
    c.proxy_diag.state.diagnostics.last_rtt_ms = rtt;
    c.proxy_diag.state.error = None;
    c.proxy_diag.state.status_message = Some(match rtt {
        Some(ms) => format!("DC {} reachable ({ms} ms).", nearest.this_dc),
        None => format!("DC {} reachable.", nearest.this_dc),
    });
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}

pub(crate) fn note_ready(c: &mut TelegramClient) {
    c.proxy_diag.state.diagnostics.home_dc = c.session.home_dc.bare_id();
    refresh_effective_proxy_fields(&mut c.proxy_diag.state);
    if matches!(
        c.proxy_diag.state.diagnostics.stale_access,
        StaleAccessState::Recovering
    ) {
        c.proxy_diag.state.diagnostics.stale_access = StaleAccessState::Recovered {
            recovered_at_secs: unix_time_ms() / 1000,
        };
        c.proxy_diag.state.status_message =
            Some("Recovered stale access data and reconnected.".into());
    }
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}

pub(crate) fn note_stale_access(c: &mut TelegramClient, reason: String) {
    c.proxy_diag.state.diagnostics.stale_access = StaleAccessState::Detected {
        reason: reason.clone(),
        detected_at_secs: unix_time_ms() / 1000,
    };
    c.proxy_diag.state.diagnostics.last_disconnect_reason = Some(reason);
    c.proxy_diag.state.diagnostics.probing_dc = false;
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}

pub(crate) fn note_disconnect(c: &mut TelegramClient, reason: &str) {
    c.proxy_diag.state.diagnostics.disconnect_count = c
        .proxy_diag
        .state
        .diagnostics
        .disconnect_count
        .saturating_add(1);
    c.proxy_diag.state.diagnostics.last_disconnect_reason = Some(reason.to_owned());
    c.proxy_diag.state.diagnostics.probing_dc = false;
    c.proxy_diag.diag_seq = c.proxy_diag.diag_seq.wrapping_add(1);
    c.proxy_diag.diag_started_ms = None;
    if is_stale_access_reason(reason) {
        c.proxy_diag.state.diagnostics.stale_access = StaleAccessState::Detected {
            reason: reason.to_owned(),
            detected_at_secs: unix_time_ms() / 1000,
        };
    }
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}

pub(crate) fn handle_recover_stale_access(c: &mut TelegramClient) {
    c.proxy_diag.diag_seq = c.proxy_diag.diag_seq.wrapping_add(1);
    c.proxy_diag.diag_started_ms = None;
    c.proxy_diag.state.diagnostics.probing_dc = false;
    c.proxy_diag.state.diagnostics.stale_access = StaleAccessState::Recovering;
    c.proxy_diag.state.error = None;
    c.proxy_diag.state.status_message =
        Some("Clearing stale authorization key and reconnecting…".into());

    c.session.auth_key = None;
    c.session.server_salt = 0;
    super::accounts::persist_active_session(c);
    c.pending_rpcs.clear();
    c.link.reset_auth();
    apply_effective_proxy_addr(c);
    c.link.connect_now(unix_time_ms());
    c.connection = ConnectionStatus::Connecting;
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS.union(DirtySlices::CONNECTION));
}

pub(crate) fn on_rpc_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.proxy_diag.state.diagnostics.probing_dc = false;
    c.proxy_diag.diag_started_ms = None;
    set_error(c, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let had_work = c.proxy_diag.state.diagnostics.probing_dc;
    c.proxy_diag.diag_seq = c.proxy_diag.diag_seq.wrapping_add(1);
    c.proxy_diag.diag_started_ms = None;
    c.proxy_diag.state.diagnostics.probing_dc = false;
    if had_work {
        c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
    }
}

pub(crate) fn clear_session_diagnostics(c: &mut TelegramClient) {
    if let Some(mut probe) = c.proxy_diag.active_probe.take() {
        let _ = probe.tcp.shutdown();
    }
    c.proxy_diag.state.probing_proxy_id = None;
    c.proxy_diag.diag_seq = c.proxy_diag.diag_seq.wrapping_add(1);
    c.proxy_diag.diag_started_ms = None;
    c.proxy_diag.state.diagnostics.probing_dc = false;
    c.proxy_diag.state.diagnostics.last_rtt_ms = None;
    c.proxy_diag.state.diagnostics.nearest_dc = None;
    c.proxy_diag.state.diagnostics.country_code = None;
    // Preserve saved proxies across logout so users behind restricted networks can still sign in.
    refresh_effective_proxy_fields(&mut c.proxy_diag.state);
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}

fn finish_probe_error(c: &mut TelegramClient, proxy_id: u64, msg: String) {
    if let Some(entry) = c
        .proxy_diag
        .state
        .proxies
        .iter_mut()
        .find(|p| p.id == proxy_id)
    {
        entry.last_ping_ms = None;
        entry.last_probe_error = Some(msg.clone());
    }
    c.proxy_diag.state.probing_proxy_id = None;
    c.proxy_diag.state.error = Some(msg);
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}

fn persist_and_apply_proxy(c: &mut TelegramClient) {
    c.proxy_diag.state.diagnostics.home_dc = c.session.home_dc.bare_id();
    refresh_effective_proxy_fields(&mut c.proxy_diag.state);
    persist_proxies(
        c.proxy_diag.state.use_proxy,
        c.proxy_diag.state.active_proxy_id,
        &c.proxy_diag.state.proxies,
    );
    apply_effective_proxy_addr(c);
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}

fn apply_effective_proxy_addr(c: &mut TelegramClient) {
    let target_addr = c.proxy_diag.state.effective_proxy().and_then(|p| {
        p.server
            .parse::<IpAddr>()
            .ok()
            .map(|ip| SocketAddr::from((ip, p.port)))
    });
    c.link.set_custom_addr(target_addr);
}

fn refresh_effective_proxy_fields(state: &mut ProxyDiagnosticsState) {
    let label = state.effective_proxy().map(ProxyEndpoint::endpoint_label);
    state.diagnostics.proxy_effective = label.is_some();
    state.diagnostics.effective_proxy_label = label;
}

fn is_stale_access_reason(reason: &str) -> bool {
    let upper = reason.to_ascii_uppercase();
    upper.contains("AUTH_KEY")
        || upper.contains("SESSION_REVOKED")
        || upper.contains("SESSION_EXPIRED")
        || upper.contains("-404")
}

fn load_persisted_proxies() -> (bool, Option<u64>, Vec<ProxyEndpoint>) {
    match blob_store().read(STORE_NAMESPACE, PROXIES_KEY) {
        Ok(Some(bytes)) => decode_proxies(&bytes).unwrap_or((false, None, Vec::new())),
        _ => (false, None, Vec::new()),
    }
}

fn persist_proxies(use_proxy: bool, active_proxy_id: Option<u64>, proxies: &[ProxyEndpoint]) {
    let store = blob_store();
    let mode = if use_proxy {
        ProxyEnableAction::Enable
    } else {
        ProxyEnableAction::Disable
    };
    let encoded = encode_proxies(mode, active_proxy_id, proxies);
    if let Err(err) = store.write(STORE_NAMESPACE, PROXIES_KEY, &encoded) {
        log::warn!("failed to persist proxy configuration: {err}");
        return;
    }
    let _ = store.flush();
}

fn set_error(c: &mut TelegramClient, message: String) {
    c.proxy_diag.state.error = Some(message);
    c.mark_dirty_slices(DirtySlices::PROXY_DIAGNOSTICS);
}
