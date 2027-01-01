use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};

use dimpl::{Dtls, KeyingMaterial, Output, SrtpProfile};
use is::{
    Candidate, IceAgent, IceAgentEvent, IceConnectionState, IceCreds, Protocol,
    stun::{StunMessage, StunPacket},
};
use zeroize::Zeroize;

use super::{
    GroupCallOffer, OPUS_FRAME_SAMPLES, OPUS_PAYLOAD_TYPE, RtpMarker, RtpPacket, SrtpContext,
    SrtpRole, TgCallsError, UnprotectOutcome, is_rtcp_packet, verify_cert_fingerprint,
};

/// A UDP endpoint advertised in Telegram's group join response.
pub struct GroupCandidate {
    /// Remote media endpoint.
    pub address: SocketAddr,
    /// ICE preference for this route.
    pub priority: u32,
    /// ICE candidate foundation.
    pub foundation: String,
    /// ICE type such as host or srflx.
    pub kind: String,
}

/// Server transport negotiated for one group call offer.
pub struct GroupAnswer {
    /// ICE username fragment.
    pub ufrag: String,
    /// Remote ICE password.
    pub password: String,
    /// SHA-256 fingerprints from the authenticated join response.
    pub fingerprints: Vec<String>,
    /// Datagram endpoints of the media server.
    pub candidates: Vec<GroupCandidate>,
}

impl Drop for GroupAnswer {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

/// A controlled ICE endpoint and DTLS server for Telegram's group SFU.
/// The owner supplies the clock and transports all datagrams.
pub struct GroupTransport {
    origin: Instant,
    started: u64,
    ice: IceAgent,
    local: SocketAddr,
    remote: Option<SocketAddr>,
    connected: bool,
    dtls: Dtls,
    deadline: Option<Instant>,
    verified: bool,
    established: bool,
    fingerprints: Vec<String>,
    keying: Option<(KeyingMaterial, SrtpProfile)>,
    srtp: Option<SrtpContext>,
    scratch: Vec<u8>,
    out: Vec<(SocketAddr, Vec<u8>)>,
    source: u32,
    timestamp: u32,
    marker: RtpMarker,
}

fn invalid_answer() -> TgCallsError {
    TgCallsError::InvalidJson("No compatible group audio connection".into())
}

impl GroupTransport {
    /// Consumes the exact offer that Telegram accepted. The local address must be routable.
    pub fn new(
        offer: GroupCallOffer,
        mut answer: GroupAnswer,
        local: SocketAddr,
        started: u64,
    ) -> Result<Self, TgCallsError> {
        let now = Instant::now();
        if answer.ufrag.is_empty() || answer.password.is_empty() || answer.fingerprints.is_empty() {
            return Err(invalid_answer());
        }
        let source = offer.source().cast_unsigned();
        let (mut ice, dtls) = offer.into_transport(now)?;
        ice.add_local_candidate(
            Candidate::host(local, Protocol::Udp).map_err(|_| invalid_answer())?,
        )
        .ok_or_else(invalid_answer)?;
        ice.set_remote_credentials(IceCreds {
            ufrag: std::mem::take(&mut answer.ufrag),
            pass: std::mem::take(&mut answer.password),
        });
        let mut found = false;
        for c in &answer.candidates {
            let addr = c.address;
            if addr.is_ipv4() != local.is_ipv4()
                || addr.port() == 0
                || addr.ip().is_unspecified()
                || addr.ip().is_multicast()
                || addr.ip().is_loopback()
                || !matches!(c.kind.as_str(), "host" | "srflx" | "relay" | "prflx")
                || !c
                    .foundation
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
            {
                continue;
            }
            let sdp = format!(
                "candidate:{} 1 udp {} {} {} typ {}",
                c.foundation,
                c.priority,
                addr.ip(),
                addr.port(),
                c.kind
            );
            if let Ok(candidate) = Candidate::from_sdp_string(&sdp) {
                ice.add_remote_candidate(candidate);
                found = true;
            }
        }
        if !found {
            return Err(invalid_answer());
        }
        let mut session = Self {
            origin: now,
            started,
            ice,
            local,
            remote: None,
            connected: false,
            dtls,
            deadline: None,
            verified: false,
            established: false,
            fingerprints: std::mem::take(&mut answer.fingerprints),
            keying: None,
            srtp: None,
            scratch: Vec::new(),
            out: Vec::new(),
            source,
            timestamp: 0,
            marker: RtpMarker::Set,
        };
        session.ice.handle_timeout(now);
        session.drain_ice(now)?;
        Ok(session)
    }

    /// True only after ICE nomination and certificate verification.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.connected && self.established && self.srtp.is_some() && self.remote.is_some()
    }

    fn instant(&self, nanos: u64) -> Instant {
        self.origin + Duration::from_nanos(nanos.saturating_sub(self.started))
    }

    /// Earliest retransmission or consent deadline supplied by ICE and DTLS.
    pub fn remaining(&mut self, nanos: u64) -> Option<Duration> {
        let now = self.instant(nanos);
        self.ice
            .poll_timeout()
            .into_iter()
            .chain(self.deadline)
            .min()
            .map(|at| at.saturating_duration_since(now))
    }

    /// Dispatches only protocol timers that have expired.
    pub fn advance(&mut self, nanos: u64) -> Result<(), TgCallsError> {
        let now = self.instant(nanos);
        if self.ice.poll_timeout().is_some_and(|at| at <= now) {
            self.ice.handle_timeout(now);
            self.drain_ice(now)?;
        }
        if self.deadline.is_some_and(|at| at <= now) {
            self.dtls
                .handle_timeout(now)
                .map_err(|e| TgCallsError::Dtls(e.to_string()))?;
            self.drain_dtls()?;
        }
        Ok(())
    }

    /// Authenticating incoming RTP here keeps unauthenticated media out of the decoder.
    pub fn receive(
        &mut self,
        from: SocketAddr,
        data: &[u8],
        nanos: u64,
    ) -> Result<Option<RtpPacket<'_>>, TgCallsError> {
        let now = self.instant(nanos);
        match data.first().copied() {
            Some(0..=3) => {
                if let Ok(message) = StunMessage::parse(data) {
                    self.ice.handle_packet(
                        now,
                        StunPacket {
                            proto: Protocol::Udp,
                            source: from,
                            destination: self.local,
                            message,
                        },
                    );
                    self.drain_ice(now)?;
                }
            }
            Some(20..=63) if self.remote == Some(from) => {
                self.dtls
                    .handle_timeout(now)
                    .map_err(|e| TgCallsError::Dtls(e.to_string()))?;
                self.dtls
                    .handle_packet(data)
                    .map_err(|e| TgCallsError::Dtls(e.to_string()))?;
                self.drain_dtls()?;
            }
            Some(128..=191) if self.remote == Some(from) && self.ready() => {
                let Some(srtp) = &mut self.srtp else {
                    return Ok(None);
                };
                if is_rtcp_packet(data) {
                    let _ = srtp.unprotect_rtcp(data, &mut self.scratch);
                } else if let Ok(UnprotectOutcome::Rtp(packet)) =
                    srtp.unprotect_rtp(data, &mut self.scratch)
                    && packet.payload_type == OPUS_PAYLOAD_TYPE
                {
                    return Ok(Some(packet));
                }
            }
            _ => {}
        }
        Ok(None)
    }

    pub(super) fn send(&mut self, payload: &[u8], level: u8) -> Result<(), TgCallsError> {
        let (Some(remote), Some(keys)) = (self.remote, &mut self.srtp) else {
            return Err(TgCallsError::Closed);
        };
        // Telegram assigns extension 1 to the RFC 6464 audio level.
        let marker = std::mem::replace(&mut self.marker, RtpMarker::Clear);
        let bytes = keys.protect_rtp_with_cvo(
            self.source,
            OPUS_PAYLOAD_TYPE,
            self.timestamp,
            marker,
            Some((1, level)),
            payload,
        )?;
        self.timestamp = self.timestamp.wrapping_add(OPUS_FRAME_SAMPLES);
        self.out.push((remote, bytes));
        Ok(())
    }

    /// Takes queued ICE, DTLS and media datagrams in send order.
    pub fn outgoing(&mut self) -> impl Iterator<Item = (SocketAddr, Vec<u8>)> + '_ {
        self.out.drain(..)
    }

    fn drain_ice(&mut self, now: Instant) -> Result<(), TgCallsError> {
        while let Some(tx) = self.ice.poll_transmit() {
            self.out.push((tx.destination, tx.contents.into()));
        }
        while let Some(event) = self.ice.poll_event() {
            match event {
                IceAgentEvent::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                    return Err(TgCallsError::Closed);
                }
                IceAgentEvent::IceConnectionStateChange(state) => {
                    self.connected = state.is_connected()
                }
                IceAgentEvent::NominatedSend { destination, .. } => self.remote = Some(destination),
                _ => {}
            }
        }
        if self.connected && self.remote.is_some() && self.deadline.is_none() && !self.established {
            self.dtls
                .handle_timeout(now)
                .map_err(|e| TgCallsError::Dtls(e.to_string()))?;
            self.drain_dtls()?;
        }
        Ok(())
    }

    fn drain_dtls(&mut self) -> Result<(), TgCallsError> {
        let remote = self.remote.ok_or(TgCallsError::Closed)?;
        self.scratch.resize(self.scratch.capacity().max(2048), 0);
        loop {
            match self.dtls.poll_output(&mut self.scratch) {
                Output::Packet(packet) => self.out.push((remote, packet.to_vec())),
                Output::BufferTooSmall { needed } => self.scratch.resize(needed, 0),
                Output::Timeout(when) => {
                    self.deadline = Some(when);
                    break;
                }
                Output::PeerCert(cert) => {
                    if !self
                        .fingerprints
                        .iter()
                        .any(|fp| verify_cert_fingerprint(cert, fp))
                    {
                        return Err(TgCallsError::FingerprintMismatch);
                    }
                    self.verified = true;
                }
                Output::KeyingMaterial(keys, profile) => self.keying = Some((keys, profile)),
                Output::Connected => self.established = true,
                Output::CloseNotify => return Err(TgCallsError::Closed),
                _ => {}
            }
        }
        if self.established {
            if !self.verified {
                return Err(TgCallsError::FingerprintMismatch);
            }
            if let Some((keys, profile)) = self.keying.take() {
                self.srtp = Some(SrtpContext::from_keying_material(
                    &keys,
                    profile,
                    SrtpRole::Server,
                )?);
            }
        }
        Ok(())
    }
}
