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
    GroupCallOffer, GroupPrivacy, OPUS_FRAME_SAMPLES, OPUS_PAYLOAD_TYPE, RtpMarker, RtpPacket,
    SrtpContext, SrtpRole, TgCallsError, UnprotectOutcome, group_control::Control, is_rtcp_packet,
    verify_cert_fingerprint,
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
    /// Negotiated video formats. The first H.264 profile drives the camera.
    pub video_formats: super::GroupVideoFormats,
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
    control: Control,
    formats: super::GroupVideoFormats,
    camera: Option<(u32, u8)>,
    recovery: Option<super::group_rtx::History>,
    keyframe: bool,
    bitrate: u32,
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
        let profile = answer
            .video_formats
            .payloads
            .iter()
            .find(|p| p.codec == super::VideoRxCodec::H264);
        let camera = offer
            .camera_sources()
            .zip(profile.map(|p| p.primary))
            .filter(|(_, pt)| (96..=127).contains(pt) && *pt != OPUS_PAYLOAD_TYPE)
            .map(|([primary, _], pt)| (primary.cast_unsigned(), pt));
        let recovery = offer
            .camera_sources()
            .zip(profile.and_then(|p| p.repair))
            .filter(|(_, rtx)| {
                camera.is_some_and(|(_, pt)| pt != rtx.payload_type)
                    && (96..=127).contains(&rtx.payload_type)
                    && rtx.payload_type != OPUS_PAYLOAD_TYPE
            })
            .map(|(sources, format)| super::group_rtx::History::new(sources, format));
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
            control: Control::Idle,
            formats: std::mem::take(&mut answer.video_formats),
            camera,
            recovery,
            keyframe: true,
            bitrate: super::session::DEFAULT_TX_VIDEO_BITRATE_BPS,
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
            .chain(self.control.deadline())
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
            self.drain_dtls(now)?;
        } else if self.control.deadline().is_some_and(|at| at <= now) {
            self.drain_dtls(now)?;
        }
        Ok(())
    }

    /// True if the join answer includes a supported camera or screen codec.
    #[must_use]
    pub fn can_receive_video(&self) -> bool {
        !self.formats.payloads.is_empty()
    }

    /// A failed data channel leaves the authenticated voice connection usable.
    #[must_use]
    pub fn video_control_failed(&self) -> bool {
        matches!(self.control, Control::Failed)
    }

    /// Update the receiver constraints over Telegram's verified DTLS connection.
    /// A new association needs an independent entropy seed from the caller.
    pub fn video_constraints(
        &mut self,
        message: String,
        seed: Option<zeroize::Zeroizing<[u8; 32]>>,
        nanos: u64,
    ) -> Result<(), TgCallsError> {
        if !self.ready() || !self.can_receive_video() {
            return Err(TgCallsError::Closed);
        }
        let now = self.instant(nanos);
        self.control
            .queue(self.remote.ok_or(TgCallsError::Closed)?, now, message, seed);
        self.drain_dtls(now)?;
        if self.video_control_failed() {
            return Err(TgCallsError::Closed);
        }
        Ok(())
    }

    /// Bind incoming video to the selected participant and advertised layers only.
    pub fn video_receiver(
        &self,
        user: i64,
        sources: Vec<super::GroupVideoSource>,
    ) -> Option<super::GroupVideoReceiver> {
        super::GroupVideoReceiver::new(user, sources, self.formats.clone())
    }

    /// Send feedback for the selected remote publisher through this peer's SRTCP.
    pub fn video_feedback(
        &mut self,
        receiver: &mut super::GroupVideoReceiver,
        now_ms: u64,
    ) -> Result<(), TgCallsError> {
        let (Some(remote), Some(keys)) = (self.remote, &mut self.srtp) else {
            return Err(TgCallsError::Closed);
        };
        receiver.feedback(self.source, now_ms, |report| {
            self.out.push((remote, keys.protect_rtcp(report)?));
            Ok(())
        })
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
                self.drain_dtls(now)?;
            }
            Some(128..=191) if self.remote == Some(from) && self.ready() => {
                let Some(srtp) = &mut self.srtp else {
                    return Ok(None);
                };
                if is_rtcp_packet(data) {
                    if srtp.unprotect_rtcp(data, &mut self.scratch).is_ok() && self.camera.is_some()
                    {
                        let history = &mut self.recovery;
                        let events = super::video_rtp::feedback_with_nacks(
                            &self.scratch,
                            |media, pid, mask| {
                                if let Some(cache) = history.as_mut() {
                                    cache.request(media, pid, mask);
                                }
                            },
                        );
                        for feedback in events {
                            match feedback {
                                super::RtcpFeedbackEvent::KeyframeRequest => self.keyframe = true,
                                super::RtcpFeedbackEvent::RembBitrate(bps) => {
                                    self.bitrate = bps.clamp(
                                        super::session::MIN_TX_VIDEO_BITRATE_BPS,
                                        super::session::MAX_TX_VIDEO_BITRATE_BPS,
                                    )
                                }
                            }
                        }
                    }
                } else if let Ok(UnprotectOutcome::Rtp(packet)) =
                    srtp.unprotect_rtp(data, &mut self.scratch)
                    && (packet.payload_type == OPUS_PAYLOAD_TYPE
                        || (matches!(self.control, Control::Active(_))
                            && self.formats.accepts(packet.payload_type)))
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

    /// Whether this offer has an H.264 camera source and a compatible answer.
    #[must_use]
    pub fn camera_supported(&self) -> bool {
        self.camera.is_some()
    }

    /// Consume the pending keyframe request and read the peer's bitrate estimate.
    pub fn camera_feedback(&mut self) -> (bool, u32) {
        (std::mem::take(&mut self.keyframe), self.bitrate)
    }

    /// Queue one encrypted camera frame. The timestamp uses the H.264 RTP clock.
    /// The caller supplies the verified membership for this visit.
    pub fn send_camera(
        &mut self,
        crypto: &mut crate::conference::Conference,
        annex_b: &[u8],
        timestamp: u32,
        now_ms: u64,
    ) -> Result<(), TgCallsError> {
        self.send_video(GroupPrivacy::Conference(crypto), annex_b, timestamp, now_ms)
            .map(|_| ())
    }

    /// Queue a camera or screen frame on this negotiated SRTP link.
    /// Return true only if the frame produced outbound packets.
    pub fn send_video(
        &mut self,
        privacy: GroupPrivacy<'_>,
        annex_b: &[u8],
        timestamp: u32,
        now_ms: u64,
    ) -> Result<bool, TgCallsError> {
        let (Some((source, pt)), Some(remote), Some(keys)) =
            (self.camera, self.remote, &mut self.srtp)
        else {
            return Err(TgCallsError::Closed);
        };
        let sealed;
        let frame = match privacy {
            GroupPrivacy::Conference(crypto) => {
                let Some(bytes) = super::group_video::seal(crypto, annex_b, now_ms)? else {
                    self.keyframe = true;
                    return Ok(false);
                };
                sealed = bytes;
                sealed.as_slice()
            }
            GroupPrivacy::Room => annex_b,
        };
        let queued = self.out.len();
        for (payload, last) in super::packetize_h264_annex_b(frame) {
            let marker = if last {
                RtpMarker::Set
            } else {
                RtpMarker::Clear
            };
            let packet = keys.protect_rtp(source, pt, timestamp, marker, &payload)?;
            if let Some(history) = &mut self.recovery {
                history.retain(&packet, timestamp, marker, now_ms, payload);
            }
            self.out.push((remote, packet));
        }
        Ok(self.out.len() > queued)
    }

    /// Clear retained packets whenever consent or the current membership ends.
    pub fn stop_camera(&mut self) {
        if let Some(history) = &mut self.recovery {
            history.clear();
        }
        self.keyframe = true;
    }

    /// Serve authenticated loss feedback while the verified camera is active.
    pub fn recover_camera(&mut self, now_ms: u64) -> Result<(), TgCallsError> {
        if let (Some(remote), Some(keys), Some(history)) =
            (self.remote, &mut self.srtp, &mut self.recovery)
        {
            history.flush(keys, now_ms, |packet| self.out.push((remote, packet)))?;
        }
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
            self.drain_dtls(now)?;
        }
        Ok(())
    }

    fn drain_dtls(&mut self, now: Instant) -> Result<(), TgCallsError> {
        let remote = self.remote.ok_or(TgCallsError::Closed)?;
        self.scratch.resize(self.scratch.capacity().max(2048), 0);
        loop {
            match self.dtls.poll_output(&mut self.scratch) {
                Output::Packet(packet) => self.out.push((remote, packet.to_vec())),
                Output::BufferTooSmall { needed } => self.scratch.resize(needed, 0),
                Output::Timeout(when) => {
                    self.deadline = Some(when);
                    if self.verified && self.established && self.control.flush(now, &mut self.dtls)
                    {
                        continue;
                    }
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
                Output::ApplicationData(data) if self.verified && self.established => {
                    self.control.input(now, data)
                }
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
