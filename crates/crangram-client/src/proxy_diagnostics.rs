//! MTProto and SOCKS5 proxy configuration, per-network proxy policy,
//! connection diagnostics, and visible recovery from stale access data (`X05`).

use std::fmt;

use crate::ProxyKind;

/// Maximum number of saved proxy configurations stored locally.
pub const MAX_SAVED_PROXIES: usize = 32;

/// Minimum length of an MTProto proxy secret (16 bytes hex = 32 chars).
pub const MIN_MTPROTO_SECRET_LEN: usize = 32;

/// Network profile controlling per-network proxy activation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProxyNetworkProfile {
    /// Wi-Fi or wired desktop connection.
    #[default]
    WiFi,
    /// Cellular / mobile data connection.
    Cellular,
    /// Roaming / metered fallback network.
    Roaming,
}

impl ProxyNetworkProfile {
    /// Human-readable display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WiFi => "Wi-Fi",
            Self::Cellular => "Cellular",
            Self::Roaming => "Roaming",
        }
    }
}

/// Enable or disable proxy routing globally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyEnableAction {
    /// Route Telegram connections through the selected proxy when allowed on the current network.
    Enable,
    /// Connect directly to Telegram data centers.
    Disable,
}

/// Draft payload for adding a new MTProto or SOCKS5 proxy configuration.
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyDraft {
    /// Hostname or IP address (IPv4 or IPv6).
    pub server: String,
    /// TCP port (`1..=65535`).
    pub port: u16,
    /// Protocol-specific secret or credentials (redacted in `Debug`).
    pub kind: ProxyKind,
    /// Whether this proxy is active while on Wi-Fi.
    pub enabled_on_wifi: bool,
    /// Whether this proxy is active while on Cellular.
    pub enabled_on_cellular: bool,
    /// Whether this proxy is active while Roaming.
    pub enabled_on_roaming: bool,
}

impl fmt::Debug for ProxyDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyDraft")
            .field("server", &self.server)
            .field("port", &self.port)
            .field("kind", &self.kind)
            .field("enabled_on_wifi", &self.enabled_on_wifi)
            .field("enabled_on_cellular", &self.enabled_on_cellular)
            .field("enabled_on_roaming", &self.enabled_on_roaming)
            .finish()
    }
}

/// Saved proxy server entry with per-network toggles and latest probe result.
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyEndpoint {
    /// Local unique identifier.
    pub id: u64,
    /// Hostname or IP address.
    pub server: String,
    /// TCP port.
    pub port: u16,
    /// Protocol-specific secret or credentials (redacted in `Debug`).
    pub kind: ProxyKind,
    /// Whether this proxy applies on Wi-Fi.
    pub enabled_on_wifi: bool,
    /// Whether this proxy applies on Cellular.
    pub enabled_on_cellular: bool,
    /// Whether this proxy applies on Roaming.
    pub enabled_on_roaming: bool,
    /// Latest measured TCP connect RTT in milliseconds, if probed.
    pub last_ping_ms: Option<u32>,
    /// Latest connectivity error observed while probing this proxy.
    pub last_probe_error: Option<String>,
}

impl ProxyEndpoint {
    /// Returns whether this proxy is permitted under `network`.
    #[must_use]
    pub const fn enabled_for_network(&self, network: ProxyNetworkProfile) -> bool {
        match network {
            ProxyNetworkProfile::WiFi => self.enabled_on_wifi,
            ProxyNetworkProfile::Cellular => self.enabled_on_cellular,
            ProxyNetworkProfile::Roaming => self.enabled_on_roaming,
        }
    }

    /// Short protocol badge (`"MTProto"` or `"SOCKS5"`).
    #[must_use]
    pub const fn protocol_label(&self) -> &'static str {
        match self.kind {
            ProxyKind::MtProto { .. } => "MTProto",
            ProxyKind::Socks5 { .. } => "SOCKS5",
        }
    }

    /// Formatted `server:port` label without exposing credentials.
    #[must_use]
    pub fn endpoint_label(&self) -> String {
        format!("{}:{}", self.server, self.port)
    }
}

impl fmt::Debug for ProxyEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyEndpoint")
            .field("id", &self.id)
            .field("server", &self.server)
            .field("port", &self.port)
            .field("kind", &self.kind)
            .field("enabled_on_wifi", &self.enabled_on_wifi)
            .field("enabled_on_cellular", &self.enabled_on_cellular)
            .field("enabled_on_roaming", &self.enabled_on_roaming)
            .field("last_ping_ms", &self.last_ping_ms)
            .field("last_probe_error", &self.last_probe_error)
            .finish()
    }
}

/// Visible recovery state for stale authorization keys, salts, or revoked access data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StaleAccessState {
    /// Access credentials and authorization key are healthy.
    #[default]
    Healthy,
    /// Stale or rejected access data was detected; user recovery is surfaced visibly.
    Detected {
        /// Human-readable diagnostic reason (e.g. `"AUTH_KEY_UNREGISTERED"`).
        reason: String,
        /// Unix timestamp in seconds when detected.
        detected_at_secs: u64,
    },
    /// Client is resetting stale auth keys and re-running DH handshake.
    Recovering,
    /// Fresh session handshake succeeded after stale access recovery.
    Recovered {
        /// Unix timestamp in seconds when recovery completed.
        recovered_at_secs: u64,
    },
}

/// Live Telegram connection health and diagnostic telemetry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectionDiagnostics {
    /// Current home data center ID.
    pub home_dc: i16,
    /// Telegram-recommended nearest data center ID from `help.getNearestDc`, if queried.
    pub nearest_dc: Option<i16>,
    /// ISO country code reported by `help.getNearestDc`, if queried.
    pub country_code: Option<String>,
    /// Whether proxy routing is currently effective for the active network profile.
    pub proxy_effective: bool,
    /// Endpoint label (`server:port`) of the currently effective proxy, if any.
    pub effective_proxy_label: Option<String>,
    /// Latest measured `help.getNearestDc` RPC round-trip time in milliseconds.
    pub last_rtt_ms: Option<u32>,
    /// Number of disconnects observed during this session.
    pub disconnect_count: u32,
    /// Most recent disconnect reason, if any.
    pub last_disconnect_reason: Option<String>,
    /// Whether a diagnostic probe RPC is currently in flight.
    pub probing_dc: bool,
    /// Visible stale access recovery status.
    pub stale_access: StaleAccessState,
}

/// Public snapshot slice for proxy configuration, per-network rules,
/// connection diagnostics, and stale access recovery (`X05`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProxyDiagnosticsState {
    /// Saved MTProto and SOCKS5 proxy endpoints.
    pub proxies: Vec<ProxyEndpoint>,
    /// Currently selected proxy ID, if any.
    pub active_proxy_id: Option<u64>,
    /// Whether proxy routing is enabled by the user.
    pub use_proxy: bool,
    /// Active network profile used to evaluate per-network proxy rules.
    pub network_profile: ProxyNetworkProfile,
    /// Proxy ID currently undergoing a TCP connectivity probe, if any.
    pub probing_proxy_id: Option<u64>,
    /// Live connection diagnostics and stale access recovery status.
    pub diagnostics: ConnectionDiagnostics,
    /// Transient confirmation banner.
    pub status_message: Option<String>,
    /// Inline validation or connectivity error message.
    pub error: Option<String>,
}

impl ProxyDiagnosticsState {
    /// Returns the active proxy if `use_proxy` is enabled and the selected proxy
    /// allows the current `network_profile`.
    #[must_use]
    pub fn effective_proxy(&self) -> Option<&ProxyEndpoint> {
        if !self.use_proxy {
            return None;
        }
        let id = self.active_proxy_id?;
        self.proxies
            .iter()
            .find(|p| p.id == id && p.enabled_for_network(self.network_profile))
    }
}

/// Validates and normalizes a [`ProxyDraft`] before saving or connecting.
pub fn validate_proxy_draft(draft: &ProxyDraft) -> Result<ProxyDraft, &'static str> {
    let server = draft.server.trim();
    if server.is_empty() || server.chars().any(char::is_whitespace) {
        return Err("Enter a valid proxy server hostname or IP address.");
    }
    if draft.port == 0 {
        return Err("Enter a proxy port between 1 and 65535.");
    }
    if !draft.enabled_on_wifi && !draft.enabled_on_cellular && !draft.enabled_on_roaming {
        return Err("Enable the proxy on at least one network profile.");
    }
    let kind = match &draft.kind {
        ProxyKind::MtProto { secret } => {
            let clean = secret.trim();
            if clean.len() < MIN_MTPROTO_SECRET_LEN {
                return Err("MTProto proxy secret must be at least 32 characters.");
            }
            if clean.chars().any(char::is_whitespace) {
                return Err("MTProto proxy secret cannot contain spaces.");
            }
            ProxyKind::MtProto {
                secret: clean.to_owned(),
            }
        }
        ProxyKind::Socks5 { username, password } => ProxyKind::Socks5 {
            username: username
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            password: password
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        },
    };
    Ok(ProxyDraft {
        server: server.to_owned(),
        port: draft.port,
        kind,
        enabled_on_wifi: draft.enabled_on_wifi,
        enabled_on_cellular: draft.enabled_on_cellular,
        enabled_on_roaming: draft.enabled_on_roaming,
    })
}

/// Encodes saved proxies and routing mode into a compact binary blob (`CGPX` v1).
#[must_use]
pub fn encode_proxies(
    mode: ProxyEnableAction,
    active_proxy_id: Option<u64>,
    proxies: &[ProxyEndpoint],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + proxies.len() * 64);
    out.extend_from_slice(b"CGPX");
    out.push(1);
    out.push(u8::from(mode == ProxyEnableAction::Enable));
    out.extend_from_slice(&active_proxy_id.unwrap_or(0).to_le_bytes());
    let count = u32::try_from(proxies.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for p in proxies {
        out.extend_from_slice(&p.id.to_le_bytes());
        write_str(&mut out, &p.server);
        out.extend_from_slice(&p.port.to_le_bytes());
        let net_bits = u8::from(p.enabled_on_wifi)
            | (u8::from(p.enabled_on_cellular) << 1)
            | (u8::from(p.enabled_on_roaming) << 2);
        out.push(net_bits);
        match &p.kind {
            ProxyKind::MtProto { secret } => {
                out.push(0);
                write_str(&mut out, secret);
            }
            ProxyKind::Socks5 { username, password } => {
                out.push(1);
                write_str(&mut out, username.as_deref().unwrap_or_default());
                write_str(&mut out, password.as_deref().unwrap_or_default());
            }
        }
    }
    out
}

/// Decodes a persisted binary blob (`CGPX` v1), returning `None` if malformed.
#[must_use]
pub fn decode_proxies(bytes: &[u8]) -> Option<(bool, Option<u64>, Vec<ProxyEndpoint>)> {
    if bytes.len() < 18 || &bytes[..4] != b"CGPX" || bytes[4] != 1 {
        return None;
    }
    let use_proxy = bytes[5] != 0;
    let raw_active = u64::from_le_bytes(bytes.get(6..14)?.try_into().ok()?);
    let active_proxy_id = (raw_active != 0).then_some(raw_active);
    let count = u32::from_le_bytes(bytes.get(14..18)?.try_into().ok()?) as usize;
    if count > MAX_SAVED_PROXIES {
        return None;
    }
    let mut cursor = 18usize;
    let mut proxies = Vec::with_capacity(count);
    for _ in 0..count {
        let id = u64::from_le_bytes(bytes.get(cursor..cursor + 8)?.try_into().ok()?);
        cursor += 8;
        let server = read_str(bytes, &mut cursor)?;
        let port = u16::from_le_bytes(bytes.get(cursor..cursor + 2)?.try_into().ok()?);
        cursor += 2;
        let net_bits = *bytes.get(cursor)?;
        cursor += 1;
        let kind_tag = *bytes.get(cursor)?;
        cursor += 1;
        let kind = match kind_tag {
            0 => ProxyKind::MtProto {
                secret: read_str(bytes, &mut cursor)?,
            },
            1 => {
                let u = read_str(bytes, &mut cursor)?;
                let p = read_str(bytes, &mut cursor)?;
                ProxyKind::Socks5 {
                    username: (!u.is_empty()).then_some(u),
                    password: (!p.is_empty()).then_some(p),
                }
            }
            _ => return None,
        };
        proxies.push(ProxyEndpoint {
            id,
            server,
            port,
            kind,
            enabled_on_wifi: (net_bits & 1) != 0,
            enabled_on_cellular: (net_bits & 2) != 0,
            enabled_on_roaming: (net_bits & 4) != 0,
            last_ping_ms: None,
            last_probe_error: None,
        });
    }
    Some((use_proxy, active_proxy_id, proxies))
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let len = u32::try_from(s.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn read_str(bytes: &[u8], cursor: &mut usize) -> Option<String> {
    let len = u32::from_le_bytes(bytes.get(*cursor..*cursor + 4)?.try_into().ok()?) as usize;
    *cursor += 4;
    let slice = bytes.get(*cursor..*cursor + len)?;
    *cursor += len;
    String::from_utf8(slice.to_vec()).ok()
}
