use core::{
    fmt, mem,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use std::{sync::Arc, time::Instant};

use crangram_crypto::sha256;
use dimpl::{
    Config, Dtls, DtlsCertificate, KeyingMaterial, Output, SrtpProfile,
    crypto::rust_crypto::default_provider,
};
use hmac::{Hmac, Mac};
use is::{
    Candidate, IceAgent, IceAgentEvent, IceConnectionState, IceCreds, Protocol, Sha1HmacProvider,
    stun::{StunMessage, StunPacket},
};
use sha1::Sha1;

use crate::{
    audio::{
        FRAME_SAMPLES_20MS, JitterBuffer, MAX_OPUS_PACKET, PopResult, VoiceDecoder, VoiceDsp,
        VoiceEncoder,
    },
    tgcalls::{
        DtlsFingerprint, InitialSetup, MediaContent, MediaState, OPUS_CLOCK_RATE,
        OPUS_FRAME_SAMPLES, OPUS_PAYLOAD_TYPE, PayloadType, RtpExtension, RtpMarker,
        SignalingCrypto, SignalingMessage, SrtpContext, SrtpRole, TgCallsError, UnprotectOutcome,
        cert::{generate_self_signed_cert, sha256_fingerprint_colon_hex, verify_cert_fingerprint},
        decode_signaling_message, encode_signaling_message,
        signaling::CallDirection,
    },
};

const STUN_MAGIC: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];
const STUN_ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const STUN_ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;
const DTLS_POLL_BUFFER_LEN: usize = 2048;
const DEFAULT_OPUS_BITRATE_BPS: i32 = 32_000;
const MAX_STUN_PROBES: usize = 16;

/// STUN or TURN ICE server entry matching Telegram's `PhoneConnection::Webrtc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRtcIceServer {
    /// Server socket address.
    pub addr: SocketAddr,
    /// Optional TURN username.
    pub username: Option<String>,
    /// Optional TURN credential.
    pub password: Option<String>,
    /// Whether the server supports TURN relay.
    pub is_turn: bool,
    /// Whether the server supports STUN binding discovery.
    pub is_stun: bool,
}

/// Configuration used to initialize a [`TgCallsSession`].
#[derive(Clone)]
pub struct TgCallsConfig {
    /// `true` for the caller (ICE controlling by default), `false` for the callee.
    pub is_outgoing: bool,
    /// Shared 256-byte Diffie-Hellman call key from MTProto call negotiation.
    pub call_key: [u8; 256],
    /// Caller-supplied entropy used for P-256 key, certificate serial, ICE credentials, and SSRC.
    pub entropy: [u8; 32],
    /// Current Unix timestamp in seconds for certificate validity bounds.
    pub now_unix_secs: u64,
    /// Initial monotonic clock reading in milliseconds.
    pub now_ms: u64,
    /// STUN/TURN servers provided by Telegram call signaling.
    pub ice_servers: Vec<WebRtcIceServer>,
}

impl fmt::Debug for TgCallsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TgCallsConfig")
            .field("is_outgoing", &self.is_outgoing)
            .field("now_unix_secs", &self.now_unix_secs)
            .field("now_ms", &self.now_ms)
            .field("ice_servers", &self.ice_servers.len())
            .finish_non_exhaustive()
    }
}

/// Output events produced by [`TgCallsSession`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TgCallsOutput {
    /// Encrypted `tgcalls/v2` signaling payload to forward via `phone.sendSignalingData`.
    Signaling(Vec<u8>),
    /// UDP datagram (STUN, DTLS, or SRTP) to send to `dest`.
    Udp {
        /// Destination socket address.
        dest: SocketAddr,
        /// Datagram bytes.
        data: Vec<u8>,
    },
    /// ICE, DTLS certificate verification, and SRTP key installation are all complete.
    Connected,
    /// Session closed or failed fatally with a descriptive reason.
    Disconnected(String),
}

#[derive(Debug)]
struct HmacSha1Provider;

impl Sha1HmacProvider for HmacSha1Provider {
    fn sha1_hmac(&self, key: &[u8], payloads: &[&[u8]]) -> [u8; 20] {
        let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(key) else {
            return [0u8; 20];
        };
        for part in payloads {
            mac.update(part);
        }
        mac.finalize().into_bytes().into()
    }
}

static HMAC_SHA1_PROVIDER: HmacSha1Provider = HmacSha1Provider;

struct PendingStunProbe {
    trans_id: [u8; 12],
    local_addr: SocketAddr,
    server_addr: SocketAddr,
}

/// Sans-I/O `tgcalls/v2` + WebRTC audio session combining ICE, DTLS-SRTP, RTP, Opus, and DSP.
pub struct TgCallsSession {
    is_outgoing: bool,
    entropy: [u8; 32],
    base_instant: Instant,
    base_ms: u64,
    last_now_ms: u64,
    ice: IceAgent,
    ice_state: IceConnectionState,
    ice_servers: Vec<WebRtcIceServer>,
    local_addrs: Vec<SocketAddr>,
    nominated_pair: Option<(SocketAddr, SocketAddr)>,
    last_dtls_peer: Option<SocketAddr>,
    dtls: Dtls,
    dtls_started: bool,
    dtls_connected: bool,
    dtls_poll_buf: Vec<u8>,
    local_cert_fingerprint: String,
    remote_fingerprints: Vec<DtlsFingerprint>,
    peer_cert_verified: bool,
    pending_keying: Option<(KeyingMaterial, SrtpProfile)>,
    srtp: Option<SrtpContext>,
    srtp_decrypt_buf: Vec<u8>,
    signaling: SignalingCrypto,
    initial_setup_sent: bool,
    local_ssrc: u32,
    opus_pt: u8,
    tx_timestamp: u32,
    tx_first_packet: bool,
    probe_counter: u32,
    pending_probes: Vec<PendingStunProbe>,
    encoder: VoiceEncoder,
    decoder: VoiceDecoder,
    jitter: JitterBuffer,
    dsp: VoiceDsp,
    encode_buf: [u8; MAX_OPUS_PACKET],
    mic_accum: Vec<f32>,
    speaker_frame: [f32; FRAME_SAMPLES_20MS],
    speaker_pos: usize,
    muted: bool,
    peer_muted: bool,
    pending_media_state: bool,
    connected_emitted: bool,
    closed: bool,
    out_signaling: Vec<Vec<u8>>,
    out_udp: Vec<(SocketAddr, Vec<u8>)>,
    out_events: Vec<TgCallsOutput>,
}

impl fmt::Debug for TgCallsSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TgCallsSession")
            .field("is_outgoing", &self.is_outgoing)
            .field("ice_state", &self.ice_state)
            .field("dtls_started", &self.dtls_started)
            .field("dtls_connected", &self.dtls_connected)
            .field("peer_cert_verified", &self.peer_cert_verified)
            .field("muted", &self.muted)
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

impl TgCallsSession {
    /// Initializes a new sans-I/O `tgcalls/v2` + WebRTC session from `config`.
    pub fn new(config: TgCallsConfig) -> Result<Self, TgCallsError> {
        let cert: DtlsCertificate =
            generate_self_signed_cert(config.entropy, config.now_unix_secs)?;
        let local_cert_fingerprint = sha256_fingerprint_colon_hex(&cert.certificate);

        let dtls_config = Arc::new(
            Config::builder()
                .with_crypto_provider(default_provider())
                .srtp_profiles(&[SrtpProfile::AES128_CM_SHA1_80])
                .use_server_cookie(false)
                .build()
                .map_err(|err| TgCallsError::Dtls(err.to_string()))?,
        );
        let base_instant = Instant::now();
        let mut dtls = Dtls::new_12(dtls_config, cert, base_instant);
        dtls.set_active(config.is_outgoing);

        let local_creds = IceCreds {
            ufrag: derive_ice_token(&config.entropy, b"crangram-ice-ufrag", 16),
            pass: derive_ice_token(&config.entropy, b"crangram-ice-pwd", 24),
        };
        let mut ice = IceAgent::with_hmac(local_creds, &HMAC_SHA1_PROVIDER);
        ice.set_controlling(config.is_outgoing);
        ice.set_control_tie_breaker(derive_tie_breaker(&config.entropy));

        let direction = if config.is_outgoing {
            CallDirection::Outgoing
        } else {
            CallDirection::Incoming
        };
        let signaling = SignalingCrypto::new(config.call_key, direction);

        let mut encoder = VoiceEncoder::new()?;
        encoder.set_bitrate_bps(DEFAULT_OPUS_BITRATE_BPS);
        let decoder = VoiceDecoder::new()?;
        let dsp = VoiceDsp::new(OPUS_CLOCK_RATE as f32)?;

        Ok(Self {
            is_outgoing: config.is_outgoing,
            entropy: config.entropy,
            base_instant,
            base_ms: config.now_ms,
            last_now_ms: config.now_ms,
            ice,
            ice_state: IceConnectionState::New,
            ice_servers: config.ice_servers,
            local_addrs: Vec::new(),
            nominated_pair: None,
            last_dtls_peer: None,
            dtls,
            dtls_started: false,
            dtls_connected: false,
            dtls_poll_buf: vec![0u8; DTLS_POLL_BUFFER_LEN],
            local_cert_fingerprint,
            remote_fingerprints: Vec::new(),
            peer_cert_verified: false,
            pending_keying: None,
            srtp: None,
            srtp_decrypt_buf: Vec::with_capacity(1500),
            signaling,
            initial_setup_sent: false,
            local_ssrc: derive_ssrc(&config.entropy),
            opus_pt: OPUS_PAYLOAD_TYPE,
            tx_timestamp: 0,
            tx_first_packet: true,
            probe_counter: 0,
            pending_probes: Vec::new(),
            encoder,
            decoder,
            jitter: JitterBuffer::with_default_capacity(),
            dsp,
            encode_buf: [0; MAX_OPUS_PACKET],
            mic_accum: Vec::with_capacity(FRAME_SAMPLES_20MS * 2),
            speaker_frame: [0.0; FRAME_SAMPLES_20MS],
            speaker_pos: FRAME_SAMPLES_20MS,
            muted: false,
            peer_muted: false,
            pending_media_state: false,
            connected_emitted: false,
            closed: false,
            out_signaling: Vec::new(),
            out_udp: Vec::new(),
            out_events: Vec::new(),
        })
    }

    /// Registers a local UDP socket address as a host ICE candidate.
    pub fn add_local_candidate(&mut self, addr: SocketAddr) {
        if self.closed {
            return;
        }
        let Ok(candidate) = Candidate::host(addr, Protocol::Udp) else {
            return;
        };
        if let Some(added) = self.ice.add_local_candidate(candidate) {
            let sdp = added.to_sdp_string();
            if !self.local_addrs.contains(&addr) {
                self.local_addrs.push(addr);
            }
            if self.initial_setup_sent {
                self.queue_signaling(&SignalingMessage::Candidates(vec![sdp]));
            }
            self.schedule_stun_probes_for_local(addr);
        }
    }

    /// Replaces the STUN/TURN server list and probes any STUN servers for server-reflexive candidates.
    ///
    /// Note: STUN binding discovery emits `srflx` candidates; full TURN relay allocation is not implemented.
    pub fn set_ice_servers(&mut self, servers: Vec<WebRtcIceServer>) {
        if self.closed {
            return;
        }
        self.ice_servers = servers;
        let locals = self.local_addrs.clone();
        for addr in locals {
            self.schedule_stun_probes_for_local(addr);
        }
    }

    /// Emits the initial `InitialSetup` signaling message along with any registered local candidates.
    pub fn start_initial_setup(&mut self, now_ms: u64) {
        if self.closed {
            return;
        }
        self.advance_clock(now_ms);
        if !self.initial_setup_sent {
            let setup_role = if self.is_outgoing {
                "actpass"
            } else {
                "passive"
            };
            let msg = SignalingMessage::InitialSetup(InitialSetup {
                ufrag: self.ice.local_credentials().ufrag.clone(),
                pwd: self.ice.local_credentials().pass.clone(),
                fingerprints: vec![DtlsFingerprint {
                    hash: "sha-256".to_owned(),
                    setup: setup_role.to_owned(),
                    fingerprint: self.local_cert_fingerprint.clone(),
                }],
                audio: Some(default_audio_content(self.local_ssrc)),
            });
            self.queue_signaling(&msg);
            self.initial_setup_sent = true;

            let locals: Vec<String> = self
                .ice
                .local_candidates()
                .map(|cand| cand.to_sdp_string())
                .collect();
            if !locals.is_empty() {
                self.queue_signaling(&SignalingMessage::Candidates(locals));
            }
            let addrs = self.local_addrs.clone();
            for addr in addrs {
                self.schedule_stun_probes_for_local(addr);
            }
        }
        let now = self.instant_at(self.last_now_ms);
        self.ice.handle_timeout(now);
        self.drain_ice();
    }

    /// Decrypts, authenticates, and applies an incoming `phone.sendSignalingData` payload.
    pub fn handle_signaling(&mut self, bytes: &[u8], now_ms: u64) -> Result<(), TgCallsError> {
        if self.closed {
            return Err(TgCallsError::Closed);
        }
        self.advance_clock(now_ms);
        let (_seq, json) = self.signaling.decrypt(bytes)?;
        let msg = decode_signaling_message(&json)?;
        match msg {
            SignalingMessage::InitialSetup(setup) => self.apply_initial_setup(setup),
            SignalingMessage::Candidates(candidates) => self.apply_remote_candidates(&candidates),
            SignalingMessage::MediaState(state) => self.peer_muted = state.is_muted,
            SignalingMessage::Unknown => {}
        }
        self.tick(now_ms);
        Ok(())
    }

    /// Demultiplexes and processes an incoming UDP datagram per RFC 5764/7983.
    pub fn handle_udp(
        &mut self,
        from: SocketAddr,
        to: SocketAddr,
        data: &[u8],
        now_ms: u64,
    ) -> Result<(), TgCallsError> {
        if self.closed {
            return Err(TgCallsError::Closed);
        }
        self.advance_clock(now_ms);
        let Some(&first) = data.first() else {
            return Ok(());
        };
        let now = self.instant_at(self.last_now_ms);
        match first {
            0..=3 => self.handle_stun_udp(from, to, data, now),
            20..=63 => self.handle_dtls_udp(from, data, now)?,
            128..=191 => self.handle_srtp_udp(data),
            _ => {}
        }
        Ok(())
    }

    /// Buffers capture PCM samples (`i16` mono at 48 kHz), encodes 20 ms frames, and queues SRTP packets.
    pub fn push_mic_pcm(&mut self, pcm: &[i16], now_ms: u64) -> Result<(), TgCallsError> {
        if self.closed {
            return Err(TgCallsError::Closed);
        }
        self.advance_clock(now_ms);
        if self.muted || !self.is_connected() {
            self.mic_accum.clear();
            return Ok(());
        }
        self.mic_accum
            .extend(pcm.iter().map(|&s| f32::from(s) / 32_768.0));

        let Some((_src, dest)) = self.nominated_pair else {
            return Ok(());
        };
        let mut frame = [0.0_f32; FRAME_SAMPLES_20MS];
        while self.mic_accum.len() >= FRAME_SAMPLES_20MS {
            frame.copy_from_slice(&self.mic_accum[..FRAME_SAMPLES_20MS]);
            self.mic_accum.drain(..FRAME_SAMPLES_20MS);
            let _level = self.dsp.process_capture(&mut frame);
            let encoded_len = self.encoder.encode_frame(&frame, &mut self.encode_buf)?;
            let Some(srtp) = &mut self.srtp else {
                break;
            };
            let marker = if self.tx_first_packet {
                RtpMarker::Set
            } else {
                RtpMarker::Clear
            };
            self.tx_first_packet = false;
            let srtp_packet = srtp.protect_rtp(
                self.local_ssrc,
                self.opus_pt,
                self.tx_timestamp,
                marker,
                &self.encode_buf[..encoded_len],
            )?;
            self.tx_timestamp = self.tx_timestamp.wrapping_add(OPUS_FRAME_SAMPLES);
            self.out_udp.push((dest, srtp_packet));
        }
        Ok(())
    }

    /// Fills `out` with decoded mono 48 kHz speaker PCM and updates the echo-cancellation reference.
    pub fn pull_speaker_pcm(&mut self, out: &mut [i16], now_ms: u64) {
        self.advance_clock(now_ms);
        if self.closed || !self.is_connected() {
            out.fill(0);
            return;
        }
        for sample in out {
            if self.speaker_pos >= FRAME_SAMPLES_20MS {
                self.refill_speaker_frame();
            }
            let f = self.speaker_frame[self.speaker_pos];
            self.speaker_pos += 1;
            *sample = (f.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        }
    }

    /// Updates local microphone mute state and queues a `MediaState` signaling update.
    pub fn set_muted(&mut self, muted: bool) {
        if self.muted != muted {
            self.muted = muted;
            self.pending_media_state = true;
            if muted {
                self.mic_accum.clear();
            }
        }
    }

    /// Advances ICE and DTLS timers and emits any queued state updates or retransmissions.
    pub fn tick(&mut self, now_ms: u64) {
        if self.closed {
            return;
        }
        self.advance_clock(now_ms);
        let now = self.instant_at(self.last_now_ms);

        if self.pending_media_state && self.initial_setup_sent {
            self.pending_media_state = false;
            self.queue_signaling(&SignalingMessage::MediaState(MediaState {
                is_muted: self.muted,
                video_state: "inactive".to_owned(),
                video_rotation: 0,
                screencast_state: "inactive".to_owned(),
                is_battery_low: false,
            }));
        }

        self.ice.handle_timeout(now);
        self.drain_ice();

        self.maybe_start_dtls(now);
        if self.dtls_started {
            if let Err(err) = self.dtls.handle_timeout(now) {
                self.fail_session(format!("DTLS timeout failed: {err}"));
                return;
            }
            if let Err(err) = self.drain_dtls() {
                self.fail_session(err.to_string());
            }
        }
    }

    /// Drains pending encrypted signaling datagrams.
    pub fn drain_signaling(&mut self) -> Vec<Vec<u8>> {
        mem::take(&mut self.out_signaling)
    }

    /// Drains pending outbound UDP datagrams as `(destination, payload)` pairs.
    pub fn drain_udp(&mut self) -> Vec<(SocketAddr, Vec<u8>)> {
        mem::take(&mut self.out_udp)
    }

    /// Drains lifecycle and transport events emitted since the previous call.
    pub fn drain_events(&mut self) -> Vec<TgCallsOutput> {
        mem::take(&mut self.out_events)
    }

    /// Returns `true` when ICE is connected, peer certificate fingerprint matched, and SRTP is active.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        !self.closed
            && self.ice_state.is_connected()
            && self.dtls_connected
            && self.peer_cert_verified
            && self.srtp.is_some()
    }

    /// Returns `true` when local microphone capture is muted.
    #[must_use]
    pub const fn is_muted(&self) -> bool {
        self.muted
    }

    /// Returns `true` when the remote peer signaled `isMuted: true`.
    #[must_use]
    pub const fn is_peer_muted(&self) -> bool {
        self.peer_muted
    }

    fn advance_clock(&mut self, now_ms: u64) {
        if now_ms > self.last_now_ms {
            self.last_now_ms = now_ms;
        }
    }

    fn instant_at(&self, now_ms: u64) -> Instant {
        self.base_instant + Duration::from_millis(now_ms.saturating_sub(self.base_ms))
    }

    fn queue_signaling(&mut self, msg: &SignalingMessage) {
        let json = encode_signaling_message(msg);
        let wire = self.signaling.encrypt(&json);
        self.out_signaling.push(wire);
    }

    fn apply_initial_setup(&mut self, setup: InitialSetup) {
        self.ice.set_remote_credentials(IceCreds {
            ufrag: setup.ufrag,
            pass: setup.pwd,
        });
        if let Some(audio) = setup.audio
            && let Some(opus) = audio
                .payload_types
                .iter()
                .find(|pt| pt.name.eq_ignore_ascii_case("opus"))
        {
            self.opus_pt = opus.id;
        }
        let remote_setup = setup.fingerprints.first().map(|fp| fp.setup.as_str());
        if !self.dtls_started {
            let active = match remote_setup {
                Some("active") => false,
                Some("passive") => true,
                _ => self.is_outgoing,
            };
            self.dtls.set_active(active);
        }
        self.remote_fingerprints = setup.fingerprints;
    }

    fn apply_remote_candidates(&mut self, candidates: &[String]) {
        for sdp in candidates {
            let trimmed = sdp.strip_prefix("a=").unwrap_or(sdp).trim();
            if let Ok(candidate) = Candidate::from_sdp_string(trimmed) {
                self.ice.add_remote_candidate(candidate);
            }
        }
    }

    fn handle_stun_udp(&mut self, from: SocketAddr, to: SocketAddr, data: &[u8], now: Instant) {
        if self.try_handle_stun_probe_response(from, data) {
            return;
        }
        let Ok(message) = StunMessage::parse(data) else {
            return;
        };
        let packet = StunPacket {
            proto: Protocol::Udp,
            source: from,
            destination: to,
            message,
        };
        self.ice.handle_packet(now, packet);
        self.drain_ice();
    }

    fn handle_dtls_udp(
        &mut self,
        from: SocketAddr,
        data: &[u8],
        now: Instant,
    ) -> Result<(), TgCallsError> {
        if self.remote_fingerprints.is_empty() {
            return Ok(());
        }
        self.last_dtls_peer = Some(from);
        self.dtls_started = true;
        if let Err(err) = self.dtls.handle_timeout(now) {
            let reason = format!("DTLS clock update failed: {err}");
            self.fail_session(reason);
            return Err(TgCallsError::Dtls(err.to_string()));
        }
        if let Err(err) = self.dtls.handle_packet(data) {
            let reason = format!("DTLS packet failed: {err}");
            self.fail_session(reason);
            return Err(TgCallsError::Dtls(err.to_string()));
        }
        if let Err(err) = self.drain_dtls() {
            self.fail_session(err.to_string());
            return Err(err);
        }
        Ok(())
    }

    fn handle_srtp_udp(&mut self, data: &[u8]) {
        let Some(srtp) = &mut self.srtp else {
            return;
        };
        if let Ok(UnprotectOutcome::Rtp(rtp)) = srtp.unprotect_rtp(data, &mut self.srtp_decrypt_buf)
            && rtp.payload_type == self.opus_pt
        {
            let _ = self
                .jitter
                .push(u32::from(rtp.seq), rtp.payload, self.last_now_ms as f64);
        }
    }

    fn maybe_start_dtls(&mut self, now: Instant) {
        if self.dtls_started || self.remote_fingerprints.is_empty() {
            return;
        }
        if !self.ice_state.is_connected() || self.nominated_pair.is_none() {
            return;
        }
        self.dtls_started = true;
        if let Err(err) = self.dtls.handle_timeout(now) {
            self.fail_session(format!("DTLS start failed: {err}"));
            return;
        }
        if let Err(err) = self.drain_dtls() {
            self.fail_session(err.to_string());
        }
    }

    fn drain_ice(&mut self) {
        while let Some(tx) = self.ice.poll_transmit() {
            self.out_udp.push((tx.destination, tx.contents.into()));
        }
        while let Some(event) = self.ice.poll_event() {
            match event {
                IceAgentEvent::IceConnectionStateChange(state) => {
                    self.ice_state = state;
                    self.maybe_emit_connected();
                }
                IceAgentEvent::NominatedSend {
                    source,
                    destination,
                    ..
                } => {
                    self.nominated_pair = Some((source, destination));
                }
                IceAgentEvent::IceRestart(_) | IceAgentEvent::DiscoveredRecv { .. } => {}
            }
        }
    }

    fn drain_dtls(&mut self) -> Result<(), TgCallsError> {
        let mut pending_cert_verify: Option<Vec<u8>> = None;
        let mut close_notify = false;
        loop {
            match self.dtls.poll_output(&mut self.dtls_poll_buf) {
                Output::Packet(bytes) => {
                    if let Some(dest) = self.nominated_pair.map(|(_, d)| d).or(self.last_dtls_peer)
                    {
                        self.out_udp.push((dest, bytes.to_vec()));
                    }
                }
                Output::BufferTooSmall { needed } => {
                    self.dtls_poll_buf
                        .resize(needed.max(DTLS_POLL_BUFFER_LEN), 0);
                }
                Output::Timeout(_) => break,
                Output::PeerCert(der) => pending_cert_verify = Some(der.to_vec()),
                Output::KeyingMaterial(km, profile) => {
                    self.pending_keying = Some((km, profile));
                }
                Output::Connected => {
                    self.dtls_connected = true;
                }
                Output::ApplicationData(_) => {}
                Output::CloseNotify => {
                    close_notify = true;
                    break;
                }
                _ => {}
            }
        }
        if let Some(der) = pending_cert_verify {
            if !self.matches_remote_fingerprint(&der) {
                return Err(TgCallsError::FingerprintMismatch);
            }
            self.peer_cert_verified = true;
        }
        if self.peer_cert_verified
            && let Some((km, profile)) = self.pending_keying.take()
        {
            let role = if self.dtls.is_active() {
                SrtpRole::Client
            } else {
                SrtpRole::Server
            };
            self.srtp = Some(SrtpContext::from_keying_material(&km, profile, role)?);
        }
        if self.dtls_connected && !self.peer_cert_verified {
            return Err(TgCallsError::FingerprintMismatch);
        }
        self.maybe_emit_connected();
        if close_notify {
            self.fail_session("peer closed DTLS session".to_owned());
        }
        Ok(())
    }

    fn matches_remote_fingerprint(&self, cert_der: &[u8]) -> bool {
        self.remote_fingerprints.iter().any(|fp| {
            fp.hash.eq_ignore_ascii_case("sha-256")
                && verify_cert_fingerprint(cert_der, &fp.fingerprint)
        })
    }

    fn maybe_emit_connected(&mut self) {
        if !self.connected_emitted && self.is_connected() {
            self.connected_emitted = true;
            self.out_events.push(TgCallsOutput::Connected);
        }
    }

    fn fail_session(&mut self, reason: String) {
        if self.closed {
            return;
        }
        self.closed = true;
        let _ = self.dtls.close();
        self.srtp = None;
        self.pending_keying = None;
        self.out_events.push(TgCallsOutput::Disconnected(reason));
    }

    fn refill_speaker_frame(&mut self) {
        match self.jitter.pop() {
            PopResult::Packet(pkt) => {
                if self
                    .decoder
                    .decode_frame(pkt, &mut self.speaker_frame)
                    .is_err()
                {
                    self.decoder.conceal_loss(&mut self.speaker_frame);
                }
            }
            PopResult::Fec(pkt) => {
                if self
                    .decoder
                    .decode_fec(pkt, &mut self.speaker_frame)
                    .is_err()
                {
                    self.decoder.conceal_loss(&mut self.speaker_frame);
                }
            }
            PopResult::Lost => self.decoder.conceal_loss(&mut self.speaker_frame),
            PopResult::Empty => self.speaker_frame.fill(0.0),
        }
        self.dsp.feed_playback_reference(&self.speaker_frame);
        self.speaker_pos = 0;
    }

    fn schedule_stun_probes_for_local(&mut self, local_addr: SocketAddr) {
        let servers: Vec<SocketAddr> = self
            .ice_servers
            .iter()
            .filter(|s| s.is_stun && s.addr.is_ipv4() == local_addr.is_ipv4())
            .map(|s| s.addr)
            .collect();
        for server_addr in servers {
            if self.pending_probes.len() >= MAX_STUN_PROBES {
                break;
            }
            let already_sent = self
                .pending_probes
                .iter()
                .any(|p| p.local_addr == local_addr && p.server_addr == server_addr);
            if already_sent {
                continue;
            }
            let trans_id = self.next_stun_trans_id();
            let mut req = Vec::with_capacity(20);
            req.extend_from_slice(&0x0001_u16.to_be_bytes());
            req.extend_from_slice(&0_u16.to_be_bytes());
            req.extend_from_slice(&STUN_MAGIC);
            req.extend_from_slice(&trans_id);
            self.pending_probes.push(PendingStunProbe {
                trans_id,
                local_addr,
                server_addr,
            });
            self.out_udp.push((server_addr, req));
        }
    }

    fn try_handle_stun_probe_response(&mut self, from: SocketAddr, data: &[u8]) -> bool {
        if data.len() < 20 || data[4..8] != STUN_MAGIC {
            return false;
        }
        let msg_type = u16::from_be_bytes([data[0], data[1]]);
        if msg_type != 0x0101 {
            return false;
        }
        let trans_id = &data[8..20];
        let Some(pos) = self
            .pending_probes
            .iter()
            .position(|p| p.server_addr == from && p.trans_id == trans_id)
        else {
            return false;
        };
        let probe = self.pending_probes.swap_remove(pos);
        if let Some(mapped) = parse_stun_mapped_address(data)
            && let Ok(srflx) = Candidate::server_reflexive(mapped, probe.local_addr, Protocol::Udp)
            && let Some(added) = self.ice.add_local_candidate(srflx)
        {
            let sdp = added.to_sdp_string();
            if self.initial_setup_sent {
                self.queue_signaling(&SignalingMessage::Candidates(vec![sdp]));
            }
        }
        true
    }

    fn next_stun_trans_id(&mut self) -> [u8; 12] {
        let mut input = [0u8; 32 + 18 + 4];
        input[..32].copy_from_slice(&self.entropy);
        input[32..50].copy_from_slice(b"crangram-stun-tid!");
        input[50..54].copy_from_slice(&self.probe_counter.to_le_bytes());
        self.probe_counter = self.probe_counter.wrapping_add(1);
        let digest = sha256(&input);
        let mut id = [0u8; 12];
        id.copy_from_slice(&digest[..12]);
        id
    }
}

fn default_audio_content(ssrc: u32) -> MediaContent {
    MediaContent {
        ssrc,
        payload_types: vec![PayloadType {
            id: OPUS_PAYLOAD_TYPE,
            name: "opus".to_owned(),
            clockrate: OPUS_CLOCK_RATE,
            channels: 2,
            feedback_types: vec!["transport-cc".to_owned()],
            parameters: vec![
                ("minptime".to_owned(), "10".to_owned()),
                ("useinbandfec".to_owned(), "1".to_owned()),
            ],
        }],
        rtp_extensions: vec![RtpExtension {
            id: 1,
            uri: "urn:ietf:params:rtp-hdrext:ssrc-audio-level".to_owned(),
        }],
    }
}

fn parse_stun_mapped_address(data: &[u8]) -> Option<SocketAddr> {
    let msg_len = usize::from(u16::from_be_bytes([data[2], data[3]]));
    let end = 20usize.checked_add(msg_len)?.min(data.len());
    let trans_id = &data[8..20];
    let mut pos = 20usize;
    let mut fallback = None;

    while pos + 4 <= end {
        let attr_type = u16::from_be_bytes([data[pos], data[pos + 1]]);
        let attr_len = usize::from(u16::from_be_bytes([data[pos + 2], data[pos + 3]]));
        pos += 4;
        if pos + attr_len > end {
            break;
        }
        let val = &data[pos..pos + attr_len];
        if attr_type == STUN_ATTR_XOR_MAPPED_ADDRESS
            && let Some(addr) = decode_xor_address(val, trans_id)
        {
            return Some(addr);
        }
        if attr_type == STUN_ATTR_MAPPED_ADDRESS && fallback.is_none() {
            fallback = decode_plain_address(val);
        }
        pos += (attr_len + 3) & !3;
    }
    fallback
}

fn decode_xor_address(val: &[u8], trans_id: &[u8]) -> Option<SocketAddr> {
    if val.len() < 8 {
        return None;
    }
    let port = u16::from_be_bytes([val[2] ^ STUN_MAGIC[0], val[3] ^ STUN_MAGIC[1]]);
    match val[1] {
        0x01 => {
            let ip = Ipv4Addr::new(
                val[4] ^ STUN_MAGIC[0],
                val[5] ^ STUN_MAGIC[1],
                val[6] ^ STUN_MAGIC[2],
                val[7] ^ STUN_MAGIC[3],
            );
            Some(SocketAddr::new(IpAddr::V4(ip), port))
        }
        0x02 if val.len() >= 20 => {
            let mut octets = [0u8; 16];
            for (idx, dst) in octets[..4].iter_mut().enumerate() {
                *dst = val[4 + idx] ^ STUN_MAGIC[idx];
            }
            for (idx, dst) in octets[4..16].iter_mut().enumerate() {
                *dst = val[8 + idx] ^ trans_id[idx];
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => None,
    }
}

fn decode_plain_address(val: &[u8]) -> Option<SocketAddr> {
    if val.len() < 8 {
        return None;
    }
    let port = u16::from_be_bytes([val[2], val[3]]);
    match val[1] {
        0x01 => Some(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(val[4], val[5], val[6], val[7])),
            port,
        )),
        0x02 if val.len() >= 20 => {
            let octets: [u8; 16] = val[4..20].try_into().ok()?;
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => None,
    }
}

fn derive_ice_token(entropy: &[u8; 32], domain: &[u8], len: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut input = Vec::with_capacity(domain.len() + entropy.len());
    input.extend_from_slice(domain);
    input.extend_from_slice(entropy);
    let digest = sha256(&input);
    let mut out = String::with_capacity(len);
    for idx in 0..len {
        out.push(ALPHABET[usize::from(digest[idx % digest.len()]) % ALPHABET.len()] as char);
    }
    out
}

fn derive_tie_breaker(entropy: &[u8; 32]) -> u64 {
    let mut input = [0u8; 16 + 32];
    input[..16].copy_from_slice(b"crangram-ice-tie");
    input[16..].copy_from_slice(entropy);
    let digest = sha256(&input);
    u64::from_le_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ])
}

fn derive_ssrc(entropy: &[u8; 32]) -> u32 {
    let mut input = [0u8; 17 + 32];
    input[..17].copy_from_slice(b"crangram-rtp-ssrc");
    input[17..].copy_from_slice(entropy);
    let digest = sha256(&input);
    u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]).max(1)
}
