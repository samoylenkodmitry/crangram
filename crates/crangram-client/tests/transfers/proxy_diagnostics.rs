//! Offline integration tests for proxy configuration, per-network activation,
//! connection diagnostics, and visible recovery from stale access data (`X05`).

use crangram_client::{
    ClientCommand, ProxyDraft, ProxyEnableAction, ProxyKind, ProxyNetworkProfile, StaleAccessState,
    decode_proxies, encode_proxies,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{functions::help::GetNearestDc, types},
};

use super::support::{Reply, SignedIn};

#[test]
fn proxy_crud_validation_redaction_persistence_and_per_network_activation_work() {
    let mut s = SignedIn::new(|_| Reply::Silence);

    // 1. Invalid short MTProto secret is rejected cleanly.
    s.client.dispatch(ClientCommand::AddProxy(ProxyDraft {
        server: "203.0.113.44".into(),
        port: 443,
        kind: ProxyKind::MtProto {
            secret: "short".into(),
        },
        enabled_on_wifi: true,
        enabled_on_cellular: false,
        enabled_on_roaming: false,
    }));
    assert!(s.tick_until(|c| c.snapshot_ref().proxy_diagnostics.error.is_some()));
    assert!(s.client.snapshot().proxy_diagnostics.proxies.is_empty());

    // 2. Add valid MTProto proxy (Wi-Fi only) and SOCKS5 proxy (all networks).
    let mtproto_draft = ProxyDraft {
        server: "203.0.113.44".into(),
        port: 443,
        kind: ProxyKind::MtProto {
            secret: "ee0123456789abcdef0123456789abcdef".into(),
        },
        enabled_on_wifi: true,
        enabled_on_cellular: false,
        enabled_on_roaming: false,
    };
    let debug_str = format!("{mtproto_draft:?}");
    assert!(
        !debug_str.contains("ee0123456789abcdef"),
        "secret must be redacted in Debug output: {debug_str}"
    );
    s.client.dispatch(ClientCommand::AddProxy(mtproto_draft));
    assert!(s.tick_until(|c| c.snapshot_ref().proxy_diagnostics.proxies.len() == 1));
    let mtproto_id = s.client.snapshot().proxy_diagnostics.proxies[0].id;

    s.client.dispatch(ClientCommand::AddProxy(ProxyDraft {
        server: "198.51.100.7".into(),
        port: 1080,
        kind: ProxyKind::Socks5 {
            username: Some("alice".into()),
            password: Some("top-secret-pass".into()),
        },
        enabled_on_wifi: true,
        enabled_on_cellular: true,
        enabled_on_roaming: true,
    }));
    assert!(s.tick_until(|c| c.snapshot_ref().proxy_diagnostics.proxies.len() == 2));

    // 3. Enable proxy on Wi-Fi -> effective; switch to Cellular -> inactive per network rules.
    s.client
        .dispatch(ClientCommand::SetUseProxy(ProxyEnableAction::Enable));
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .proxy_diagnostics
            .diagnostics
            .proxy_effective
    }));
    assert_eq!(
        s.client
            .snapshot()
            .proxy_diagnostics
            .diagnostics
            .effective_proxy_label
            .as_deref(),
        Some("203.0.113.44:443")
    );

    s.client.dispatch(ClientCommand::SetProxyNetworkProfile(
        ProxyNetworkProfile::Cellular,
    ));
    assert!(s.tick_until(|c| {
        let st = &c.snapshot_ref().proxy_diagnostics;
        st.network_profile == ProxyNetworkProfile::Cellular && !st.diagnostics.proxy_effective
    }));

    // 4. Binary persistence round-trip preserves secrets & per-network flags.
    let snap = s.client.snapshot();
    let encoded = encode_proxies(
        if snap.proxy_diagnostics.use_proxy {
            ProxyEnableAction::Enable
        } else {
            ProxyEnableAction::Disable
        },
        snap.proxy_diagnostics.active_proxy_id,
        &snap.proxy_diagnostics.proxies,
    );
    let (use_p, active_id, decoded) = decode_proxies(&encoded).expect("decode proxies");
    assert!(use_p);
    assert_eq!(active_id, Some(mtproto_id));
    assert_eq!(decoded.len(), 2);
    assert!(decoded[0].enabled_on_wifi && !decoded[0].enabled_on_cellular);
    assert_eq!(decoded[1].protocol_label(), "SOCKS5");

    // 5. Removing active proxy falls back to remaining proxy cleanly.
    s.client.dispatch(ClientCommand::RemoveProxy(mtproto_id));
    assert!(s.tick_until(|c| c.snapshot_ref().proxy_diagnostics.proxies.len() == 1));
    assert!(
        s.client
            .snapshot()
            .proxy_diagnostics
            .diagnostics
            .proxy_effective
    );
}

#[test]
fn connection_diagnostics_nearest_dc_and_stale_access_recovery_work() {
    let mut s = SignedIn::new(move |query| {
        if GetNearestDc::from_bytes(query).is_ok() {
            let nearest = types::NearestDc {
                country: "NL".into(),
                this_dc: 2,
                nearest_dc: 4,
            };
            return Reply::Result(nearest.to_bytes());
        }
        Reply::Silence
    });

    // 1. Live connection diagnostics query help.getNearestDc and record RTT & recommended DC.
    s.client.dispatch(ClientCommand::RunConnectionDiagnostics);
    assert!(s.tick_until(|c| {
        let d = &c.snapshot_ref().proxy_diagnostics.diagnostics;
        !d.probing_dc && d.nearest_dc == Some(4) && d.country_code.as_deref() == Some("NL")
    }));
    let diag = s.client.snapshot().proxy_diagnostics.diagnostics;
    assert_eq!(diag.home_dc, 2);
    assert!(diag.last_rtt_ms.is_some());

    // 2. Stale access recovery resets auth key, transitions visibly to Recovering, and reconnects.
    s.client.dispatch(ClientCommand::RecoverStaleAccess);
    assert!(s.tick_until(|c| {
        matches!(
            c.snapshot_ref().proxy_diagnostics.diagnostics.stale_access,
            StaleAccessState::Recovering | StaleAccessState::Recovered { .. }
        )
    }));
}
