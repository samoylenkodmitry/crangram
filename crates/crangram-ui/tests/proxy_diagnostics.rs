//! Headless UI tests for Proxy & Diagnostics settings: stale access recovery,
//! DC diagnostics, per-network proxy toggle, and adding/pinging/removing proxies (`X05`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ClientCommand, ConnectionDiagnostics, ProxyDiagnosticsState, ProxyEnableAction, ProxyEndpoint,
    ProxyKind, ProxyNetworkProfile, StaleAccessState,
};
use scroll::scroll_to;
use support::{conversation, render};

#[test]
fn proxy_diagnostics_stale_recovery_per_network_and_add_proxy_dispatch_commands() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.proxy_diagnostics = ProxyDiagnosticsState {
        proxies: vec![ProxyEndpoint {
            id: 7,
            server: "203.0.113.10".into(),
            port: 443,
            kind: ProxyKind::MtProto {
                secret: "ee0123456789abcdef0123456789abcdef".into(),
            },
            enabled_on_wifi: true,
            enabled_on_cellular: true,
            enabled_on_roaming: false,
            last_ping_ms: Some(42),
            last_probe_error: None,
        }],
        active_proxy_id: Some(7),
        use_proxy: false,
        network_profile: ProxyNetworkProfile::WiFi,
        probing_proxy_id: None,
        diagnostics: ConnectionDiagnostics {
            home_dc: 2,
            nearest_dc: Some(4),
            country_code: Some("NL".into()),
            proxy_effective: false,
            effective_proxy_label: None,
            last_rtt_ms: Some(38),
            disconnect_count: 1,
            last_disconnect_reason: Some("AUTH_KEY_UNREGISTERED".into()),
            probing_dc: false,
            stale_access: StaleAccessState::Detected {
                reason: "AUTH_KEY_UNREGISTERED".into(),
                detected_at_secs: 1_770_000_000,
            },
        },
        status_message: None,
        error: None,
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-proxy-diagnostics", 600.0);
    assert!(robot.find_by_tag("settings-proxy-diagnostics").click());
    robot.wait_for_motion();

    robot
        .find_by_tag("proxy-diagnostics-dialog")
        .assert_exists();
    robot
        .find_by_tag("proxy-stale-recovery-card")
        .assert_exists();
    assert!(robot.find_by_tag("proxy-recover-access-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("proxy-run-diag-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("proxy-use-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("proxy-net-cellular").click());
    robot.wait_for_motion();

    let dialog = robot
        .find_by_tag("proxy-diagnostics-dialog")
        .bounds()
        .expect("dialog bounds");
    let bottom = dialog.y + dialog.height - 16.0;
    scroll_to(&mut robot, "proxy-ping-7", bottom);
    assert!(robot.find_by_tag("proxy-ping-7").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("proxy-remove-7").click());
    robot.wait_for_motion();

    scroll_to(&mut robot, "proxy-add-submit", bottom);
    assert!(robot.find_by_tag("proxy-add-server").click());
    robot.shell_mut().on_paste("198.51.100.9");
    robot.wait_for_motion();
    assert!(robot.find_by_tag("proxy-add-secret").click());
    robot
        .shell_mut()
        .on_paste("ee0123456789abcdef0123456789abcdef");
    robot.wait_for_motion();
    assert!(robot.find_by_tag("proxy-add-submit").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::RecoverStaleAccess)),
        "expected RecoverStaleAccess, got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::RunConnectionDiagnostics)),
        "expected RunConnectionDiagnostics, got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::SetUseProxy(ProxyEnableAction::Enable))),
        "expected SetUseProxy(Enable), got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::SetProxyNetworkProfile(ProxyNetworkProfile::Cellular)
        )),
        "expected SetProxyNetworkProfile(Cellular), got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::ProbeProxy(7))),
        "expected ProbeProxy(7), got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::RemoveProxy(7))),
        "expected RemoveProxy(7), got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::AddProxy(draft) if draft.server == "198.51.100.9" && draft.port == 443
        )),
        "expected AddProxy(198.51.100.9:443), got {cmds:?}"
    );
}
