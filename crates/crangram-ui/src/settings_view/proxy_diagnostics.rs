// Liquid Glass Proxy & Connection Diagnostics settings dialog: MTProto / SOCKS5 proxy CRUD,
// per-network rules, TCP proxy probe, DC RTT diagnostics, and stale access recovery (X05).

use std::sync::Arc;

use crangram_client::{
    ProxyDiagnosticsState, ProxyDraft, ProxyEnableAction, ProxyEndpoint, ProxyKind,
    ProxyNetworkProfile, StaleAccessState,
};
use cranpose::{
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec,
        ScrollState, Text, TextFieldBuffer, TextFieldState, TextObfuscationMode, VerticalAlignment,
        composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, ViewModelStoreOwner, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    presentation::ProxyDiagnosticsViewModel,
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButton,
        PillButtonEnabled, SecureFieldSpec, StyledSecureField, StyledTextField,
        glass_modal_modifier,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProxyProtocolChoice {
    MtProto,
    Socks5,
}

#[composable]
pub(crate) fn ProxyDiagnosticsDialog(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    ViewModelStoreOwner(move || {
        let vm = viewModel("proxy-diagnostics-settings", move |scope| {
            ProxyDiagnosticsViewModel::new(scope, services.get().telegram.clone())
        });
        let state = vm.get().state().collectAsStateWithLifecycle().get();
        ProxyDiagnosticsBody(state, vm, palette, on_close);
    });
}

#[composable]
fn ProxyDiagnosticsBody(
    state: Arc<ProxyDiagnosticsState>,
    vm: Handle<ProxyDiagnosticsViewModel>,
    palette: CrangramPalette,
    on_close: Callback,
) {
    let protocol = rememberMutableStateOf(|| ProxyProtocolChoice::MtProto);
    let server_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let port_field = remember(|| TextFieldState::new("443")).with(|s| *s);
    let secret_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let user_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let pass_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let on_wifi = rememberMutableStateOf(|| true);
    let on_cell = rememberMutableStateOf(|| true);
    let on_roam = rememberMutableStateOf(|| false);
    let local_err = rememberMutableStateOf(|| Option::<String>::None);
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    crate::list_actions::ActionDialog(on_close.clone(), move |place| {
        let state = Arc::clone(&state);
        let on_close = on_close.clone();
        LiquidTheme(palette.liquid_theme(), move || {
            let state = Arc::clone(&state);
            let close_btn = on_close.clone();

            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(310.0, 480.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(380.0, 680.0)
                .padding(16.0)
                .test_tag("proxy-diagnostics-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_row = close_btn.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            let c = close_row.clone();
                            Text(
                                "Proxy & Diagnostics",
                                Modifier::empty(),
                                text_style(16.0, FontWeight::BOLD, palette.text_primary),
                            );
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    32.0,
                                ),
                                Modifier::empty().test_tag("proxy-diag-close"),
                                move || c.call(),
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);

                    if let Some(err) = local_err.get().or_else(|| state.error.clone()) {
                        Text(
                            err,
                            Modifier::empty().test_tag("proxy-diag-error"),
                            text_style(12.5, FontWeight::MEDIUM, palette.danger_red),
                        );
                    } else if let Some(msg) = state.status_message.clone() {
                        Text(
                            msg,
                            Modifier::empty().test_tag("proxy-diag-status"),
                            text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                        );
                    }

                    let st_scroll = Arc::clone(&state);
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let st = Arc::clone(&st_scroll);
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 0.0, 10.0, 0.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                                move || {
                                    DiagnosticsCard(Arc::clone(&st), vm, palette);
                                    GlassHairline(palette, 2.0, 2.0);
                                    ProxyRoutingCard(Arc::clone(&st), vm, palette);
                                    GlassHairline(palette, 2.0, 2.0);
                                    AddProxySection(
                                        AddProxyFields {
                                            protocol,
                                            server_field,
                                            port_field,
                                            secret_field,
                                            user_field,
                                            pass_field,
                                            on_wifi,
                                            on_cell,
                                            on_roam,
                                            local_err,
                                        },
                                        vm,
                                        palette,
                                    );
                                },
                            );
                            CrangramVerticalScrollbar(
                                scroll,
                                palette,
                                Modifier::empty().align(Alignment::CENTER_END),
                            );
                        },
                    );
                },
            );
        });
    });
}

#[composable]
fn DiagnosticsCard(
    state: Arc<ProxyDiagnosticsState>,
    vm: Handle<ProxyDiagnosticsViewModel>,
    palette: CrangramPalette,
) {
    let diag = state.diagnostics.clone();
    Column(
        Modifier::empty()
            .fill_max_width()
            .rounded_corners(14.0)
            .background(palette.surface)
            .padding(12.0)
            .test_tag("proxy-diagnostics-card"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let route = if diag.proxy_effective {
                format!(
                    "Proxy ({})",
                    diag.effective_proxy_label.as_deref().unwrap_or("active")
                )
            } else {
                "Direct".to_owned()
            };
            let rtt_text = diag
                .last_rtt_ms
                .map_or_else(|| "—".to_owned(), |ms| format!("{ms} ms"));
            let nearest = diag
                .nearest_dc
                .map_or_else(|| "—".to_owned(), |dc| format!("DC {dc}"));
            Text(
                format!(
                    "DC {} · Nearest: {nearest} · RTT: {rtt_text} · Route: {route}",
                    diag.home_dc
                ),
                Modifier::empty().test_tag("proxy-diag-summary"),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            if diag.disconnect_count > 0 || diag.last_disconnect_reason.is_some() {
                Text(
                    format!(
                        "Disconnects: {} · Last: {}",
                        diag.disconnect_count,
                        diag.last_disconnect_reason.as_deref().unwrap_or("none")
                    ),
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }

            match &diag.stale_access {
                StaleAccessState::Detected { reason, .. } => {
                    let stale_reason = reason.clone();
                    Column(
                        Modifier::empty()
                            .fill_max_width()
                            .rounded_corners(10.0)
                            .background(palette.surface_elevated)
                            .padding(8.0)
                            .test_tag("proxy-stale-recovery-card"),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                        move || {
                            Text(
                                format!("Stale access data detected: {stale_reason}"),
                                Modifier::empty(),
                                text_style(12.5, FontWeight::BOLD, palette.danger_red),
                            );
                            PillButton(
                                "Reset Access & Reconnect".to_owned(),
                                palette.danger_red,
                                palette.text_on_accent,
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("proxy-recover-access-btn"),
                                move || vm.get().on_recover_stale_access(),
                            );
                        },
                    );
                }
                StaleAccessState::Recovering => {
                    Text(
                        "Recovering stale access credentials…",
                        Modifier::empty().test_tag("proxy-stale-recovering"),
                        text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                }
                StaleAccessState::Recovered { .. } => {
                    Text(
                        "Access credentials recovered.",
                        Modifier::empty().test_tag("proxy-stale-recovered"),
                        text_style(12.5, FontWeight::MEDIUM, palette.accent_text),
                    );
                }
                StaleAccessState::Healthy => {}
            }

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    PillButtonEnabled(
                        if diag.probing_dc {
                            "Testing…"
                        } else {
                            "Run Diagnostics"
                        }
                        .to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        !diag.probing_dc,
                        Modifier::empty().weight(1.0).test_tag("proxy-run-diag-btn"),
                        move || vm.get().on_run_diagnostics(),
                    );
                    PillButton(
                        "Reset DC Auth".to_owned(),
                        palette.surface_elevated,
                        palette.text_secondary,
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("proxy-reset-auth-btn"),
                        move || vm.get().on_recover_stale_access(),
                    );
                },
            );
        },
    );
}

#[composable]
fn ProxyRoutingCard(
    state: Arc<ProxyDiagnosticsState>,
    vm: Handle<ProxyDiagnosticsViewModel>,
    palette: CrangramPalette,
) {
    let use_proxy = state.use_proxy;
    let net_profile = state.network_profile;
    let active_id = state.active_proxy_id;
    let probing_id = state.probing_proxy_id;
    let proxies = state.proxies.clone();

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            PillButton(
                if use_proxy {
                    "Use Proxy: ON"
                } else {
                    "Use Proxy: OFF"
                }
                .to_owned(),
                if use_proxy {
                    palette.accent
                } else {
                    palette.surface
                },
                if use_proxy {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("proxy-use-toggle"),
                move || {
                    vm.get().on_set_use_proxy(if use_proxy {
                        ProxyEnableAction::Disable
                    } else {
                        ProxyEnableAction::Enable
                    });
                },
            );

            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for (prof, tag) in [
                        (ProxyNetworkProfile::WiFi, "proxy-net-wifi"),
                        (ProxyNetworkProfile::Cellular, "proxy-net-cellular"),
                        (ProxyNetworkProfile::Roaming, "proxy-net-roaming"),
                    ] {
                        let sel = net_profile == prof;
                        PillButton(
                            prof.label().to_owned(),
                            if sel {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            if sel {
                                palette.accent_text
                            } else {
                                palette.text_secondary
                            },
                            Modifier::empty().weight(1.0).test_tag(tag),
                            move || vm.get().on_set_network_profile(prof),
                        );
                    }
                },
            );

            if proxies.is_empty() {
                Text(
                    "No proxies configured yet.",
                    Modifier::empty(),
                    text_style(12.0, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                for proxy in &proxies {
                    SavedProxyRow(
                        proxy.clone(),
                        active_id == Some(proxy.id),
                        probing_id == Some(proxy.id),
                        vm,
                        palette,
                    );
                }
            }
        },
    );
}

#[composable]
fn SavedProxyRow(
    proxy: ProxyEndpoint,
    selected: bool,
    probing: bool,
    vm: Handle<ProxyDiagnosticsViewModel>,
    palette: CrangramPalette,
) {
    let id = proxy.id;
    let title = format!(
        "{} · {}{}",
        proxy.protocol_label(),
        proxy.endpoint_label(),
        if selected { " ✓" } else { "" }
    );
    let ping_str = if probing {
        "Probing…".to_owned()
    } else if let Some(ms) = proxy.last_ping_ms {
        format!("{ms} ms")
    } else if let Some(err) = &proxy.last_probe_error {
        err.clone()
    } else {
        "Not tested".to_owned()
    };

    Column(
        Modifier::empty()
            .fill_max_width()
            .rounded_corners(12.0)
            .background(if selected {
                palette.accent_soft
            } else {
                palette.surface
            })
            .padding(8.0)
            .test_tag(format!("proxy-row-{id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            Text(
                title.clone(),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
            );
            Text(
                ping_str.clone(),
                Modifier::empty(),
                text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    PillButton(
                        if selected { "Selected" } else { "Select" }.to_owned(),
                        palette.surface_elevated,
                        palette.accent_text,
                        Modifier::empty().test_tag(format!("proxy-select-{id}")),
                        move || vm.get().on_select_proxy(id),
                    );
                    PillButtonEnabled(
                        "Ping".to_owned(),
                        palette.surface_elevated,
                        palette.text_primary,
                        !probing,
                        Modifier::empty().test_tag(format!("proxy-ping-{id}")),
                        move || vm.get().on_probe_proxy(id),
                    );
                    PillButton(
                        "Remove".to_owned(),
                        palette.surface_elevated,
                        palette.danger_red,
                        Modifier::empty().test_tag(format!("proxy-remove-{id}")),
                        move || vm.get().on_remove_proxy(id),
                    );
                },
            );
        },
    );
}

#[derive(Clone, Copy, PartialEq)]
struct AddProxyFields {
    protocol: cranpose::prelude::MutableState<ProxyProtocolChoice>,
    server_field: TextFieldState,
    port_field: TextFieldState,
    secret_field: TextFieldState,
    user_field: TextFieldState,
    pass_field: TextFieldState,
    on_wifi: cranpose::prelude::MutableState<bool>,
    on_cell: cranpose::prelude::MutableState<bool>,
    on_roam: cranpose::prelude::MutableState<bool>,
    local_err: cranpose::prelude::MutableState<Option<String>>,
}

#[composable]
fn AddProxySection(
    fields: AddProxyFields,
    vm: Handle<ProxyDiagnosticsViewModel>,
    palette: CrangramPalette,
) {
    let proto = fields.protocol.get();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                "Add Proxy",
                Modifier::empty(),
                text_style(13.0, FontWeight::BOLD, palette.text_primary),
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    for (choice, label, tag) in [
                        (
                            ProxyProtocolChoice::MtProto,
                            "MTProto",
                            "proxy-proto-mtproto",
                        ),
                        (ProxyProtocolChoice::Socks5, "SOCKS5", "proxy-proto-socks5"),
                    ] {
                        let sel = proto == choice;
                        PillButton(
                            label.to_owned(),
                            if sel { palette.accent } else { palette.surface },
                            if sel {
                                palette.text_on_accent
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().weight(1.0).test_tag(tag),
                            move || fields.protocol.set(choice),
                        );
                    }
                },
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    StyledTextField(
                        fields.server_field,
                        InputFieldSpec::single_line("Server IP / host"),
                        Modifier::empty().weight(2.0).test_tag("proxy-add-server"),
                        palette,
                    );
                    StyledTextField(
                        fields.port_field,
                        InputFieldSpec::single_line("Port"),
                        Modifier::empty().weight(1.0).test_tag("proxy-add-port"),
                        palette,
                    );
                },
            );
            match proto {
                ProxyProtocolChoice::MtProto => {
                    StyledSecureField(
                        fields.secret_field,
                        SecureFieldSpec::new(
                            "MTProto secret (32+ chars)",
                            TextObfuscationMode::Hidden,
                        ),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("proxy-add-secret"),
                        palette,
                    );
                }
                ProxyProtocolChoice::Socks5 => {
                    StyledTextField(
                        fields.user_field,
                        InputFieldSpec::single_line("Username (optional)"),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("proxy-add-user"),
                        palette,
                    );
                    StyledSecureField(
                        fields.pass_field,
                        SecureFieldSpec::new("Password (optional)", TextObfuscationMode::Hidden),
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("proxy-add-pass"),
                        palette,
                    );
                }
            }
            PillButton(
                "Add Proxy".to_owned(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("proxy-add-submit"),
                move || {
                    let Ok(port) = fields.port_field.text().trim().parse::<u16>() else {
                        fields
                            .local_err
                            .set(Some("Enter a valid port (1–65535).".into()));
                        return;
                    };
                    fields.local_err.set(None);
                    let kind = match fields.protocol.get() {
                        ProxyProtocolChoice::MtProto => ProxyKind::MtProto {
                            secret: fields.secret_field.text(),
                        },
                        ProxyProtocolChoice::Socks5 => ProxyKind::Socks5 {
                            username: Some(fields.user_field.text()),
                            password: Some(fields.pass_field.text()),
                        },
                    };
                    vm.get().on_add_proxy(ProxyDraft {
                        server: fields.server_field.text(),
                        port,
                        kind,
                        enabled_on_wifi: fields.on_wifi.get(),
                        enabled_on_cellular: fields.on_cell.get(),
                        enabled_on_roaming: fields.on_roam.get(),
                    });
                    fields.secret_field.edit(TextFieldBuffer::clear);
                    fields.pass_field.edit(TextFieldBuffer::clear);
                },
            );
        },
    );
}
