use core::net::SocketAddr;

const P2P_ALIVE_TIMEOUT_MS: u64 = 3_000;
const REFLECTOR_ALIVE_TIMEOUT_MS: u64 = 6_000;
const P2P_RTT_MARGIN_MS: f32 = 20.0;
const RTT_EWMA_PREV_WEIGHT: f32 = 0.875;
const RTT_EWMA_NEW_WEIGHT: f32 = 0.125;
const MIN_OPUS_BITRATE_BPS: i32 = 16_000;
const MAX_OPUS_BITRATE_BPS: i32 = 48_000;

/// Transport path classification for a call UDP endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointKind {
    /// Telegram relay/reflector server identified by a 16-byte `peer_tag`.
    Reflector,
    /// Direct peer-to-peer UDP socket candidate.
    PeerToPeer,
}

/// Reachability, routing tag, and quality telemetry for a single UDP endpoint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CallEndpoint {
    /// Server-assigned connection ID (or synthetic local ID for P2P candidates).
    pub id: i64,
    /// Destination socket address.
    pub addr: SocketAddr,
    /// 16-byte reflector routing tag (zeroed for direct P2P endpoints).
    pub peer_tag: [u8; 16],
    /// Relay versus direct peer-to-peer classification.
    pub kind: EndpointKind,
    /// EWMA round-trip time estimate in milliseconds (`0.0` before first measurement).
    pub rtt_ms: f32,
    /// Timestamp in milliseconds when the last authenticated packet arrived from this endpoint.
    pub last_rx_ms: u64,
    /// Total datagrams sent to this endpoint.
    pub packets_sent: u64,
    /// Total unacknowledged packets attributed as lost on this endpoint.
    pub packets_lost: u64,
}

#[derive(Debug, Clone, Copy)]
struct TrackedEndpoint {
    endpoint: CallEndpoint,
    seen_rx: bool,
}

/// Table of reflector and P2P candidates with failover selection and adaptive bitrate policy.
#[derive(Debug, Clone, Default)]
pub struct EndpointTable {
    entries: Vec<TrackedEndpoint>,
}

impl EndpointTable {
    /// Creates an empty endpoint table.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Replaces the endpoint list with `endpoints`.
    pub fn replace(&mut self, endpoints: Vec<CallEndpoint>) {
        self.entries.clear();
        self.entries.reserve(endpoints.len());
        for endpoint in endpoints {
            let seen_rx = endpoint.last_rx_ms > 0;
            self.entries.push(TrackedEndpoint { endpoint, seen_rx });
        }
    }

    /// Inserts or updates an endpoint matching `endpoint.id`.
    pub fn upsert(&mut self, endpoint: CallEndpoint) {
        let seen_rx = endpoint.last_rx_ms > 0;
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|entry| entry.endpoint.id == endpoint.id)
        {
            existing.endpoint = endpoint;
            existing.seen_rx = seen_rx;
        } else {
            self.entries.push(TrackedEndpoint { endpoint, seen_rx });
        }
    }

    /// Returns `true` when no endpoints are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns an iterator over all registered endpoints.
    pub fn iter(&self) -> impl Iterator<Item = &CallEndpoint> {
        self.entries.iter().map(|entry| &entry.endpoint)
    }

    /// Finds an endpoint ID matching `addr`, falling back to a non-zero `peer_tag`.
    #[must_use]
    pub fn match_incoming(&self, addr: SocketAddr, peer_tag: [u8; 16]) -> Option<i64> {
        if let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.endpoint.addr == addr)
        {
            return Some(entry.endpoint.id);
        }
        if peer_tag != [0; 16] {
            return self
                .entries
                .iter()
                .find(|entry| entry.endpoint.peer_tag == peer_tag)
                .map(|entry| entry.endpoint.id);
        }
        None
    }

    /// Picks the best healthy endpoint at `now_ms`.
    ///
    /// Prefers an alive P2P candidate (heard within 3 s) when its RTT is competitive with the
    /// best healthy reflector; otherwise fails over seamlessly to the lowest-RTT reflector.
    #[must_use]
    pub fn select_best(&self, now_ms: u64) -> Option<&CallEndpoint> {
        let best_p2p = self.best_of(EndpointKind::PeerToPeer, true, now_ms);
        let best_alive_reflector = self.best_of(EndpointKind::Reflector, true, now_ms);

        if let Some(p2p) = best_p2p {
            let p2p_competitive = match best_alive_reflector {
                Some(reflector) if reflector.rtt_ms > 0.0 && p2p.rtt_ms > 0.0 => {
                    p2p.rtt_ms <= reflector.rtt_ms + P2P_RTT_MARGIN_MS
                }
                _ => true,
            };
            if p2p_competitive {
                return Some(p2p);
            }
        }
        if best_alive_reflector.is_some() {
            return best_alive_reflector;
        }
        // Before any endpoint replies (or across a brief drop), fall back to best known reflector.
        self.best_of(EndpointKind::Reflector, false, now_ms)
            .or_else(|| self.best_of(EndpointKind::PeerToPeer, false, now_ms))
    }

    /// Records an authenticated packet arrival on `endpoint_id`.
    pub fn record_rx(&mut self, endpoint_id: i64, now_ms: u64) {
        if let Some(entry) = self.find_mut(endpoint_id) {
            entry.endpoint.last_rx_ms = now_ms;
            entry.seen_rx = true;
        }
    }

    /// Records an outbound datagram sent via `endpoint_id`.
    pub fn record_sent(&mut self, endpoint_id: i64) {
        if let Some(entry) = self.find_mut(endpoint_id) {
            entry.endpoint.packets_sent = entry.endpoint.packets_sent.saturating_add(1);
        }
    }

    /// Records an unacknowledged packet attributed as lost on `endpoint_id`.
    pub fn record_lost(&mut self, endpoint_id: i64) {
        if let Some(entry) = self.find_mut(endpoint_id) {
            entry.endpoint.packets_lost = entry.endpoint.packets_lost.saturating_add(1);
        }
    }

    /// Updates the EWMA round-trip time estimate for `endpoint_id`.
    pub fn record_rtt(&mut self, endpoint_id: i64, sample_ms: f32) {
        if !sample_ms.is_finite() || sample_ms < 0.0 {
            return;
        }
        if let Some(entry) = self.find_mut(endpoint_id) {
            let current = entry.endpoint.rtt_ms;
            entry.endpoint.rtt_ms = if current <= 0.0 {
                sample_ms
            } else {
                current * RTT_EWMA_PREV_WEIGHT + sample_ms * RTT_EWMA_NEW_WEIGHT
            };
        }
    }

    /// Computes an adaptive Opus target bitrate in `16_000..=48_000` bps from loss and RTT.
    #[must_use]
    pub fn recommended_bitrate_bps(&self, loss_rate: f32, rtt_ms: f32) -> i32 {
        let loss = if loss_rate.is_finite() {
            loss_rate.max(0.0)
        } else {
            0.0
        };
        let rtt = if rtt_ms.is_finite() {
            rtt_ms.max(0.0)
        } else {
            0.0
        };

        let by_loss = if loss >= 0.15 {
            16_000
        } else if loss >= 0.08 {
            24_000
        } else if loss >= 0.04 {
            28_000
        } else if loss >= 0.015 {
            36_000
        } else {
            48_000
        };

        let by_rtt = if rtt > 350.0 {
            20_000
        } else if rtt > 250.0 {
            28_000
        } else if rtt > 150.0 {
            36_000
        } else if rtt > 80.0 {
            42_000
        } else {
            48_000
        };

        by_loss
            .min(by_rtt)
            .clamp(MIN_OPUS_BITRATE_BPS, MAX_OPUS_BITRATE_BPS)
    }

    fn find_mut(&mut self, endpoint_id: i64) -> Option<&mut TrackedEndpoint> {
        self.entries
            .iter_mut()
            .find(|entry| entry.endpoint.id == endpoint_id)
    }

    fn best_of(
        &self,
        kind: EndpointKind,
        require_alive: bool,
        now_ms: u64,
    ) -> Option<&CallEndpoint> {
        let timeout_ms = match kind {
            EndpointKind::PeerToPeer => P2P_ALIVE_TIMEOUT_MS,
            EndpointKind::Reflector => REFLECTOR_ALIVE_TIMEOUT_MS,
        };
        let mut best: Option<&CallEndpoint> = None;
        for entry in &self.entries {
            if entry.endpoint.kind != kind {
                continue;
            }
            if require_alive
                && (!entry.seen_rx || now_ms.saturating_sub(entry.endpoint.last_rx_ms) > timeout_ms)
            {
                continue;
            }
            best = match best {
                None => Some(&entry.endpoint),
                Some(current) if is_better_rtt(&entry.endpoint, current) => Some(&entry.endpoint),
                Some(current) => Some(current),
            };
        }
        best
    }
}

fn is_better_rtt(candidate: &CallEndpoint, current: &CallEndpoint) -> bool {
    match (candidate.rtt_ms > 0.0, current.rtt_ms > 0.0) {
        (true, false) => true,
        (false, true) => false,
        (true, true) => candidate.rtt_ms < current.rtt_ms,
        (false, false) => false,
    }
}
