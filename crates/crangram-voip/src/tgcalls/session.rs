use core::{fmt, mem, net::SocketAddr, time::Duration};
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
        DtlsFingerprint, FeedbackType, H264_CLOCK_RATE, H264_PAYLOAD_TYPE, IncomingVideoRtp,
        InitialSetup, MediaContent, MediaKind, MediaState, NegotiateChannels, OPUS_CLOCK_RATE,
        OPUS_FRAME_SAMPLES, OPUS_PAYLOAD_TYPE, OrderedVideoPacket, PayloadType, RtcpFeedbackEvent,
        RtpExtension, RtpMarker, SignalingCrypto, SignalingMessage, SrtpContext, SrtpRole,
        SsrcGroup, TgCallsError, UnprotectOutcome, VideoAccessUnit, VideoRtpReorderer,
        VideoRxCodec, build_rtcp_nack, build_rtcp_pli, build_rtcp_remb, build_rtcp_rr,
        cert::{generate_self_signed_cert, sha256_fingerprint_colon_hex, verify_cert_fingerprint},
        decode_signaling_message, encode_signaling_message,
        incoming_video::Pictures,
        is_rtcp_packet, packetize_h264_annex_b, parse_rtcp_feedback,
        signaling::CallDirection,
        turn::{TurnClient, TurnEvent, decode_plain_addr, decode_xor_addr},
    },
};

const STUN_MAGIC: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];
const STUN_ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const STUN_ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;
const DTLS_POLL_BUFFER_LEN: usize = 2048;
const DEFAULT_OPUS_BITRATE_BPS: i32 = 32_000;
const MAX_STUN_PROBES: usize = 16;
const MAX_TURN_CLIENTS: usize = 4;
pub(super) const PLI_MIN_INTERVAL_MS: u64 = 500;
pub(super) const RR_REMB_INTERVAL_MS: u64 = 500;
pub(super) const DEFAULT_TX_VIDEO_BITRATE_BPS: u32 = 1_000_000;
pub(super) const MIN_TX_VIDEO_BITRATE_BPS: u32 = 250_000;
pub(super) const MAX_TX_VIDEO_BITRATE_BPS: u32 = 2_000_000;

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
    /// Whether to negotiate video channels. The sender uses H.264.
    pub video_enabled: bool,
    /// Video codecs the local platform decoder can accept from the remote peer.
    pub rx_video_codecs: Vec<VideoRxCodec>,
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
            .field("video_enabled", &self.video_enabled)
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
    /// UDP datagram (STUN, TURN, DTLS, or SRTP) to send to `dest`.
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutgoingVideo {
    Camera,
    Screen,
}

/// Sans-I/O `tgcalls/v2` (`9.0.0`/`8.0.0`) WebRTC voice and video session over ICE/TURN/DTLS/SRTP.
pub struct TgCallsSession {
    is_outgoing: bool,
    video_enabled: bool,
    entropy: [u8; 32],
    base_instant: Instant,
    base_ms: u64,
    last_now_ms: u64,
    dtls_deadline: Option<Instant>,
    ice: IceAgent,
    ice_state: IceConnectionState,
    ice_servers: Vec<WebRtcIceServer>,
    bound_sockets: Vec<SocketAddr>,
    direct_host_addr: Option<SocketAddr>,
    turn_clients: Vec<TurnClient>,
    pending_remote_candidates: Vec<String>,
    nominated_pair: Option<(SocketAddr, SocketAddr)>,
    last_dtls_peer: Option<(SocketAddr, Option<SocketAddr>)>,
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
    srtcp_decrypt_buf: Vec<u8>,
    signaling: SignalingCrypto,
    initial_setup_sent: bool,
    handshake_completed: bool,
    channels_negotiated: bool,
    local_offer_sent: bool,
    exchange_id: u32,
    local_audio_ssrc: u32,
    local_video_ssrc: u32,
    local_video_rtx_ssrc: u32,
    remote_video_ssrc: Option<u32>,
    remote_video_rtx_ssrc: Option<u32>,
    rx_video_codecs: Vec<VideoRxCodec>,
    tx_opus_pt: u8,
    rx_opus_pt: u8,
    tx_h264_pt: Option<u8>,
    rx_video_pts: Vec<(u8, VideoRxCodec)>,
    rx_rtx_pts: Vec<(u8, u8)>,
    rx_cvo_ext_id: Option<u8>,
    rx_cvo_seen: bool,
    tx_cvo_ext_id: Option<u8>,
    tx_audio_ts: u32,
    tx_audio_first: bool,
    tx_audio_packets: u64,
    rx_audio_packets: u64,
    tx_video_frames: u64,
    rx_video_frames: u64,
    rx_video_packets: u64,
    srtp_err_logged: u8,
    seen_rx_streams: Vec<(u32, u8)>,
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
    mic_level: f32,
    muted: bool,
    peer_muted: bool,
    outgoing_video: Option<OutgoingVideo>,
    peer_video_active: bool,
    peer_video_rotation: i32,
    pending_media_state: bool,
    video_reorderer: VideoRtpReorderer,
    pictures: Pictures,
    rx_video_units: Vec<VideoAccessUnit>,
    last_pli_ms: u64,
    last_rr_remb_ms: u64,
    tx_keyframe_requested: bool,
    tx_target_bitrate_bps: u32,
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
            .field("video_enabled", &self.video_enabled)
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
    /// Initializes a new sans-I/O `tgcalls/v2` (`9.0.0`) WebRTC session from `config`.
    pub fn new(config: TgCallsConfig) -> Result<Self, TgCallsError> {
        let cert: DtlsCertificate =
            generate_self_signed_cert(config.entropy, config.now_unix_secs)?;
        let local_cert_fingerprint = sha256_fingerprint_colon_hex(&cert.certificate);

        let base_instant = Instant::now();
        let (ice, dtls) = transport(
            cert,
            local_credentials(&config.entropy),
            derive_tie_breaker(&config.entropy),
            if config.is_outgoing {
                SrtpRole::Client
            } else {
                SrtpRole::Server
            },
            base_instant,
        )?;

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

        let turn_clients = build_turn_clients(&config.ice_servers, config.entropy);

        Ok(Self {
            is_outgoing: config.is_outgoing,
            video_enabled: config.video_enabled,
            entropy: config.entropy,
            base_instant,
            base_ms: config.now_ms,
            last_now_ms: config.now_ms,
            dtls_deadline: None,
            ice,
            ice_state: IceConnectionState::New,
            ice_servers: config.ice_servers,
            bound_sockets: Vec::new(),
            direct_host_addr: None,
            turn_clients,
            pending_remote_candidates: Vec::new(),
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
            srtcp_decrypt_buf: Vec::with_capacity(256),
            signaling,
            initial_setup_sent: false,
            handshake_completed: false,
            channels_negotiated: false,
            local_offer_sent: false,
            exchange_id: derive_u32(&config.entropy, b"crangram-exch-id!"),
            local_audio_ssrc: derive_u32(&config.entropy, b"crangram-rtp-ssrc"),
            local_video_ssrc: derive_u32(&config.entropy, b"crangram-vid-ssrc"),
            local_video_rtx_ssrc: derive_u32(&config.entropy, b"crangram-vrtx-ss!"),
            remote_video_ssrc: None,
            remote_video_rtx_ssrc: None,
            rx_video_codecs: config.rx_video_codecs,
            tx_opus_pt: OPUS_PAYLOAD_TYPE,
            rx_opus_pt: OPUS_PAYLOAD_TYPE,
            tx_h264_pt: None,
            rx_video_pts: Vec::new(),
            rx_rtx_pts: Vec::new(),
            rx_cvo_ext_id: Some(4),
            rx_cvo_seen: false,
            tx_cvo_ext_id: Some(4),
            tx_audio_ts: 0,
            tx_audio_first: true,
            tx_audio_packets: 0,
            rx_audio_packets: 0,
            tx_video_frames: 0,
            rx_video_frames: 0,
            rx_video_packets: 0,
            srtp_err_logged: 0,
            seen_rx_streams: Vec::new(),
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
            mic_level: 0.0,
            muted: false,
            peer_muted: false,
            outgoing_video: config.video_enabled.then_some(OutgoingVideo::Camera),
            peer_video_active: false,
            peer_video_rotation: 0,
            pending_media_state: false,
            video_reorderer: VideoRtpReorderer::new(),
            pictures: Pictures::default(),
            rx_video_units: Vec::new(),
            last_pli_ms: 0,
            last_rr_remb_ms: 0,
            tx_keyframe_requested: false,
            tx_target_bitrate_bps: DEFAULT_TX_VIDEO_BITRATE_BPS,
            connected_emitted: false,
            closed: false,
            out_signaling: Vec::new(),
            out_udp: Vec::new(),
            out_events: Vec::new(),
        })
    }

    /// Registers a bound local UDP socket (including `0.0.0.0:port`) for STUN, TURN, and host gathering.
    pub fn add_local_candidate(&mut self, addr: SocketAddr) {
        if self.closed {
            return;
        }
        if !self.bound_sockets.contains(&addr) {
            self.bound_sockets.push(addr);
        }
        if !addr.ip().is_unspecified()
            && !addr.ip().is_loopback()
            && let Ok(candidate) = Candidate::host(addr, Protocol::Udp)
            && let Some(added) = self.ice.add_local_candidate(candidate)
        {
            if self.direct_host_addr.is_none() {
                self.direct_host_addr = Some(addr);
            }
            let sdp = added.to_sdp_string();
            if self.initial_setup_sent {
                self.queue_signaling(&SignalingMessage::Candidates(vec![sdp]));
            }
        }
        self.schedule_stun_probes_for_local(addr);
        let now_ms = self.last_now_ms;
        for turn in &mut self.turn_clients {
            if turn.server_addr().is_ipv4() == addr.is_ipv4() {
                turn.start_allocate(now_ms, &mut self.out_udp);
            }
        }
    }

    /// Replaces the STUN/TURN server list and begins STUN + TURN gathering.
    pub fn set_ice_servers(&mut self, servers: Vec<WebRtcIceServer>) {
        if self.closed {
            return;
        }
        self.turn_clients = build_turn_clients(&servers, self.entropy);
        self.ice_servers = servers;
        let locals = self.bound_sockets.clone();
        let now_ms = self.last_now_ms;
        for addr in locals {
            self.schedule_stun_probes_for_local(addr);
            for turn in &mut self.turn_clients {
                if turn.server_addr().is_ipv4() == addr.is_ipv4() {
                    turn.start_allocate(now_ms, &mut self.out_udp);
                }
            }
        }
    }

    /// Starts the `tgcalls/v2` handshake (`InitialSetup` + `NegotiateChannels` on caller, gathering on both).
    pub fn start_initial_setup(&mut self, now_ms: u64) {
        if self.closed {
            return;
        }
        self.advance_clock(now_ms);
        let addrs = self.bound_sockets.clone();
        for addr in addrs {
            self.schedule_stun_probes_for_local(addr);
            for turn in &mut self.turn_clients {
                if turn.server_addr().is_ipv4() == addr.is_ipv4() {
                    turn.start_allocate(now_ms, &mut self.out_udp);
                }
            }
        }
        if self.is_outgoing && !self.initial_setup_sent {
            self.send_initial_setup_and_candidates();
            self.send_local_offer_if_needed();
        }
        let now = self.instant_at(self.last_now_ms);
        self.ice.handle_timeout(now);
        self.drain_ice();
    }

    /// Decrypts, authenticates, ACKs, and applies an incoming `phone.sendSignalingData` payload.
    pub fn handle_signaling(&mut self, bytes: &[u8], now_ms: u64) -> Result<(), TgCallsError> {
        if self.closed {
            return Err(TgCallsError::Closed);
        }
        self.advance_clock(now_ms);
        let payloads = self.signaling.decrypt_v2(bytes)?;
        for json in payloads {
            let msg = decode_signaling_message(&json)?;
            match msg {
                SignalingMessage::InitialSetup(setup) => self.apply_initial_setup(setup),
                SignalingMessage::NegotiateChannels(neg) => self.apply_negotiate_channels(neg),
                SignalingMessage::Candidates(candidates) => {
                    if self.handshake_completed {
                        self.apply_remote_candidates(&candidates);
                    } else {
                        self.pending_remote_candidates.extend(candidates);
                    }
                }
                SignalingMessage::MediaState(state) => {
                    self.peer_muted = state.is_muted;
                    self.peer_video_active =
                        state.video_state == "active" || state.screencast_state == "active";
                    // Modern tgcalls signals per-frame rotation in the RTP CVO header extension
                    // and leaves MediaState.videoRotation at 0; never clobber live CVO with 0.
                    if !self.rx_cvo_seen || state.video_rotation != 0 {
                        self.peer_video_rotation = state.video_rotation;
                    }
                    if self.peer_video_active {
                        self.maybe_send_pli(now_ms);
                    }
                }
                SignalingMessage::Unknown => {}
            }
        }
        self.tick(now_ms);
        Ok(())
    }

    /// Demultiplexes and processes an incoming UDP datagram (TURN, STUN, DTLS, SRTP).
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
        if data.is_empty() {
            return Ok(());
        }

        // First check if this datagram is a TURN response or Data Indication from one of our servers.
        let mut turn_event = None;
        for turn in &mut self.turn_clients {
            if let Some(ev) = turn.handle_udp(from, data, now_ms, &mut self.out_udp) {
                turn_event = Some(ev);
                break;
            }
        }
        if let Some(ev) = turn_event {
            match ev {
                TurnEvent::Allocated {
                    server_addr,
                    relayed_addr,
                    mapped_addr,
                } => {
                    log::info!(
                        "tgcalls TURN allocated relay={relayed_addr} mapped={mapped_addr:?} via {server_addr}"
                    );
                    if let Some(mapped) = mapped_addr {
                        self.register_srflx_address(mapped, to);
                    }
                    self.register_relayed_address(relayed_addr, to);
                }
                TurnEvent::DataIndication {
                    relayed_addr,
                    peer_addr,
                    data: inner,
                } => {
                    self.dispatch_inner_udp(peer_addr, relayed_addr, Some(relayed_addr), &inner)?;
                }
            }
            return Ok(());
        }

        let effective_to = if to.ip().is_unspecified() {
            self.direct_host_addr.unwrap_or(to)
        } else {
            to
        };
        self.dispatch_inner_udp(from, effective_to, None, data)
    }

    /// Buffers capture PCM samples (`i16` mono at 48 kHz), encodes 20 ms frames, and queues SRTP packets.
    pub fn push_mic_pcm(&mut self, pcm: &[i16], now_ms: u64) -> Result<(), TgCallsError> {
        if self.closed {
            return Err(TgCallsError::Closed);
        }
        self.advance_clock(now_ms);
        if self.muted || !self.is_connected() {
            self.mic_accum.clear();
            self.mic_level = 0.0;
            return Ok(());
        }
        self.mic_accum
            .extend(pcm.iter().map(|&s| f32::from(s) / 32_768.0));

        let Some((src, dest)) = self.nominated_pair else {
            return Ok(());
        };
        let mut frame = [0.0_f32; FRAME_SAMPLES_20MS];
        while self.mic_accum.len() >= FRAME_SAMPLES_20MS {
            frame.copy_from_slice(&self.mic_accum[..FRAME_SAMPLES_20MS]);
            self.mic_accum.drain(..FRAME_SAMPLES_20MS);
            self.mic_level = self.dsp.process_capture(&mut frame);
            let encoded_len = self.encoder.encode_frame(&frame, &mut self.encode_buf)?;
            let Some(srtp) = &mut self.srtp else {
                break;
            };
            let marker = if self.tx_audio_first {
                RtpMarker::Set
            } else {
                RtpMarker::Clear
            };
            self.tx_audio_first = false;
            let srtp_packet = srtp.protect_rtp(
                self.local_audio_ssrc,
                self.tx_opus_pt,
                self.tx_audio_ts,
                marker,
                &self.encode_buf[..encoded_len],
            )?;
            self.tx_audio_ts = self.tx_audio_ts.wrapping_add(OPUS_FRAME_SAMPLES);
            self.tx_audio_packets += 1;
            if self.tx_audio_packets == 1 {
                log::info!(
                    "tgcalls first TX Opus SRTP packet sent (ssrc={} pt={})",
                    self.local_audio_ssrc,
                    self.tx_opus_pt
                );
            }
            self.send_via_pair(src, dest, srtp_packet);
        }
        Ok(())
    }

    /// Whether the peer accepted H.264 on our outgoing video track.
    #[must_use]
    pub const fn can_send_video(&self) -> bool {
        self.video_enabled && self.tx_h264_pt.is_some()
    }

    /// Packetizes and sends an Annex-B H.264 access unit over SRTP using the negotiated video payload type.
    /// Returns true when this frame produced outbound packets.
    pub fn push_video_annex_b(
        &mut self,
        annex_b: &[u8],
        rtp_timestamp_90khz: u32,
        now_ms: u64,
    ) -> Result<bool, TgCallsError> {
        if self.closed || !self.is_connected() || self.outgoing_video.is_none() {
            return Ok(false);
        }
        let Some(payload_type) = self.tx_h264_pt else {
            return Ok(false);
        };
        self.advance_clock(now_ms);
        let Some((src, dest)) = self.nominated_pair else {
            return Ok(false);
        };
        let packets = packetize_h264_annex_b(annex_b);
        let mut sent_any = false;
        for (payload, is_last) in packets {
            let Some(srtp) = &mut self.srtp else {
                break;
            };
            let marker = if is_last {
                RtpMarker::Set
            } else {
                RtpMarker::Clear
            };
            let srtp_packet = srtp.protect_rtp_with_cvo(
                self.local_video_ssrc,
                payload_type,
                rtp_timestamp_90khz,
                marker,
                self.tx_cvo_ext_id.map(|id| (id, 0u8)),
                &payload,
            )?;
            self.send_via_pair(src, dest, srtp_packet);
            sent_any = true;
        }
        if sent_any {
            self.tx_video_frames += 1;
            if self.tx_video_frames == 1 || self.tx_video_frames.is_multiple_of(30) {
                log::info!(
                    "tgcalls TX H.264 frame #{} ({} bytes, pt={})",
                    self.tx_video_frames,
                    annex_b.len(),
                    payload_type
                );
            }
        }
        Ok(sent_any)
    }

    /// Drains reassembled remote frames in the negotiated codec since the last call.
    pub fn drain_video_access_units(&mut self) -> Vec<VideoAccessUnit> {
        mem::take(&mut self.rx_video_units)
    }

    /// Requests a keyframe from the remote peer via RTCP PLI (rate-limited).
    pub fn request_keyframe(&mut self, now_ms: u64) {
        self.advance_clock(now_ms);
        self.maybe_send_pli(self.last_now_ms);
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
                self.mic_level = 0.0;
            }
        }
    }

    /// Updates local outgoing video active state and queues a `MediaState` signaling update.
    pub fn set_local_video_active(&mut self, active: bool) {
        self.set_source(active.then_some(OutgoingVideo::Camera));
    }

    /// Announce a screen on the outgoing video track instead of the camera.
    pub fn set_local_screen_active(&mut self, active: bool) {
        self.set_source(active.then_some(OutgoingVideo::Screen));
    }

    fn set_source(&mut self, next: Option<OutgoingVideo>) {
        if self.outgoing_video != next {
            self.outgoing_video = next;
            self.pending_media_state = true;
        }
    }

    /// Earliest protocol deadline on the clock supplied to [`Self::tick`].
    #[must_use]
    pub fn deadline_ms(&mut self) -> Option<u64> {
        if self.closed {
            return None;
        }
        let transport = self
            .ice
            .poll_timeout()
            .into_iter()
            .chain(self.dtls_deadline)
            .min()
            .map(|at| {
                let nanos = at.saturating_duration_since(self.base_instant).as_nanos();
                self.base_ms
                    .saturating_add(u64::try_from(nanos.div_ceil(1_000_000)).unwrap_or(u64::MAX))
            });
        let turn = self
            .turn_clients
            .iter()
            .filter(|turn| {
                self.bound_sockets
                    .iter()
                    .any(|addr| addr.is_ipv4() == turn.server_addr().is_ipv4())
            })
            .filter_map(|turn| turn.deadline_ms());
        let report =
            (self.is_connected() && self.rx_video_packets > 0 && self.remote_video_ssrc.is_some())
                .then(|| self.last_rr_remb_ms.saturating_add(RR_REMB_INTERVAL_MS));
        transport
            .into_iter()
            .chain(turn)
            .chain(self.signaling.deadline_ms(self.last_now_ms))
            .chain(self.video_reorderer.gap_deadline())
            .chain(report)
            .min()
    }

    /// Advances ICE, TURN, signaling resend/ACK, and DTLS timers.
    pub fn tick(&mut self, now_ms: u64) {
        if self.closed {
            return;
        }
        self.advance_clock(now_ms);
        let now = self.instant_at(self.last_now_ms);

        if self.pending_media_state && self.initial_setup_sent {
            self.pending_media_state = false;
            self.queue_media_state();
        }

        let service_pkts = self.signaling.poll_service_packets(now_ms);
        self.out_signaling.extend(service_pkts);

        let has_v4 = self.bound_sockets.iter().any(SocketAddr::is_ipv4);
        let has_v6 = self.bound_sockets.iter().any(SocketAddr::is_ipv6);
        for turn in &mut self.turn_clients {
            let matches_family = if turn.server_addr().is_ipv4() {
                has_v4
            } else {
                has_v6
            };
            if matches_family {
                turn.tick(now_ms, &mut self.out_udp);
            }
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

        let ordered = self.video_reorderer.poll(now_ms);
        if !ordered.is_empty() {
            self.dispatch_ordered_video_packets(ordered);
        }
        self.flush_video_nacks();
        self.maybe_send_rr_remb(now_ms);

        if self.pictures.take_request() {
            self.maybe_send_pli(now_ms);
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

    /// Returns `true` when the active nominated path flows through a TURN relay.
    #[must_use]
    pub fn is_relayed(&self) -> bool {
        let Some((src, _)) = self.nominated_pair else {
            return false;
        };
        self.turn_clients
            .iter()
            .any(|t| t.relayed_addr() == Some(src))
    }

    /// Returns the most recent normalized microphone capture RMS level (`0.0..=1.0`).
    #[must_use]
    pub const fn mic_level(&self) -> f32 {
        self.mic_level
    }

    /// Returns `true` when local microphone capture is muted.
    #[must_use]
    pub const fn is_muted(&self) -> bool {
        self.muted
    }

    /// Returns `true` when the remote peer signaled `muted: true`.
    #[must_use]
    pub const fn is_peer_muted(&self) -> bool {
        self.peer_muted
    }

    /// Returns `true` when the remote peer signaled active camera or screencast video.
    #[must_use]
    pub const fn is_peer_video_active(&self) -> bool {
        self.peer_video_active
    }

    /// Returns the peer's reported clockwise video rotation in degrees (`0`, `90`, `180`, `270`).
    #[must_use]
    pub const fn peer_video_rotation(&self) -> i32 {
        self.peer_video_rotation
    }

    /// Returns `true` and clears the pending flag when the peer requested an immediate IDR
    /// keyframe via incoming RTCP PLI or FIR.
    pub fn take_tx_keyframe_requested(&mut self) -> bool {
        mem::take(&mut self.tx_keyframe_requested)
    }

    /// Returns the target outgoing video bitrate in bits per second, updated from peer RTCP REMB.
    #[must_use]
    pub const fn tx_target_bitrate_bps(&self) -> u32 {
        self.tx_target_bitrate_bps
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
        let wire = self.signaling.encrypt_reliable(&json, self.last_now_ms);
        self.out_signaling.push(wire);
    }

    fn queue_media_state(&mut self) {
        self.queue_signaling(&SignalingMessage::MediaState(MediaState {
            is_muted: self.muted,
            video_state: if self.outgoing_video == Some(OutgoingVideo::Camera) {
                "active".to_owned()
            } else {
                "inactive".to_owned()
            },
            video_rotation: 0,
            screencast_state: if self.outgoing_video == Some(OutgoingVideo::Screen) {
                "active".to_owned()
            } else {
                "inactive".to_owned()
            },
            is_battery_low: false,
        }));
    }

    fn send_initial_setup_and_candidates(&mut self) {
        if self.initial_setup_sent {
            return;
        }
        let setup_role = if self.is_outgoing {
            "actpass"
        } else {
            "passive"
        };
        let msg = SignalingMessage::InitialSetup(InitialSetup {
            ufrag: self.ice.local_credentials().ufrag.clone(),
            pwd: self.ice.local_credentials().pass.clone(),
            renomination: false,
            fingerprints: vec![DtlsFingerprint {
                hash: "sha-256".to_owned(),
                setup: setup_role.to_owned(),
                fingerprint: self.local_cert_fingerprint.clone(),
            }],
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
    }

    fn send_local_offer_if_needed(&mut self) {
        if self.local_offer_sent {
            return;
        }
        self.local_offer_sent = true;
        let offer = SignalingMessage::NegotiateChannels(NegotiateChannels {
            exchange_id: self.exchange_id,
            contents: self.local_media_contents(),
        });
        self.queue_signaling(&offer);
    }

    fn local_media_contents(&self) -> Vec<MediaContent> {
        let mut contents = vec![default_audio_content(
            self.local_audio_ssrc,
            self.tx_opus_pt,
        )];
        if self.video_enabled {
            contents.push(default_video_content(
                self.local_video_ssrc,
                self.local_video_rtx_ssrc,
            ));
        }
        contents
    }

    fn apply_initial_setup(&mut self, setup: InitialSetup) {
        self.ice.set_remote_credentials(IceCreds {
            ufrag: setup.ufrag,
            pass: setup.pwd,
        });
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
        self.handshake_completed = true;

        if !self.is_outgoing && !self.initial_setup_sent {
            self.send_initial_setup_and_candidates();
            self.send_local_offer_if_needed();
        }
        let pending = mem::take(&mut self.pending_remote_candidates);
        if !pending.is_empty() {
            self.apply_remote_candidates(&pending);
        }
    }

    fn apply_negotiate_channels(&mut self, neg: NegotiateChannels) {
        if neg.exchange_id == self.exchange_id {
            // A replacement answer may withdraw a previously accepted video track.
            self.tx_h264_pt = None;
            self.tx_cvo_ext_id = None;
            for content in &neg.contents {
                match content.kind {
                    MediaKind::Audio => {
                        if let Some(opus) = content
                            .payload_types
                            .iter()
                            .find(|pt| pt.name.eq_ignore_ascii_case("opus"))
                        {
                            self.tx_opus_pt = opus.id;
                        }
                    }
                    MediaKind::Video => {
                        if let Some(h264) = content.payload_types.iter().find(|pt| {
                            pt.name.eq_ignore_ascii_case("h264")
                                && pt.clockrate == H264_CLOCK_RATE
                                && pt.id <= 127
                        }) {
                            self.tx_h264_pt = Some(h264.id);
                        }
                        self.tx_cvo_ext_id = content
                            .rtp_extensions
                            .iter()
                            .find(|e| e.uri.contains("video-orientation"))
                            .map(|e| e.id);
                    }
                }
            }
            log::info!(
                "tgcalls outgoing channels negotiated: tx_opus_pt={} tx_h264_pt={:?} tx_cvo_ext={:?}",
                self.tx_opus_pt,
                self.tx_h264_pt,
                self.tx_cvo_ext_id
            );
        } else {
            // Incoming offer describing the peer's outgoing channels:
            // tgcalls/v2 requires echoing the offerer's exact SSRCs, groups, extensions,
            // and the matched subset of the offerer's payloadTypes under the same exchangeId.
            // Strip transport-wide-cc / transport-cc so libwebrtc uses RTCP RR + REMB + NACK
            // instead of starving bitrate waiting for unimplemented TWCC feedback packets.
            let mut answer_contents = Vec::with_capacity(neg.contents.len());
            // Resolve the shared RTP namespace even when the offer lists video first.
            let reserved_audio = neg
                .contents
                .iter()
                .filter(|content| content.kind == MediaKind::Audio)
                .flat_map(|content| &content.payload_types)
                .find(|pt| pt.name.eq_ignore_ascii_case("opus"))
                .map_or(self.rx_opus_pt, |pt| pt.id);
            for content in &neg.contents {
                match content.kind {
                    MediaKind::Audio => {
                        let matched: Vec<PayloadType> = content
                            .payload_types
                            .iter()
                            .filter(|pt| pt.name.eq_ignore_ascii_case("opus"))
                            .map(strip_transport_cc_feedback)
                            .collect();
                        if let Some(first) = matched.first() {
                            self.rx_opus_pt = first.id;
                            answer_contents.push(MediaContent {
                                kind: MediaKind::Audio,
                                ssrc: content.ssrc,
                                ssrc_groups: content.ssrc_groups.clone(),
                                payload_types: matched,
                                rtp_extensions: strip_transport_cc_extensions(
                                    &content.rtp_extensions,
                                ),
                            });
                        }
                    }
                    MediaKind::Video => {
                        let mut matched = Vec::new();
                        let mut offered = Vec::new();
                        let valid = |pt: &PayloadType| {
                            pt.clockrate == H264_CLOCK_RATE
                                && pt.id != reserved_audio
                                && pt.id <= 127
                                && content
                                    .payload_types
                                    .iter()
                                    .filter(|p| p.id == pt.id)
                                    .count()
                                    == 1
                        };
                        for pt in &content.payload_types {
                            if !valid(pt) {
                                continue;
                            }
                            if let Some(&codec) = self.rx_video_codecs.iter().find(|&&codec| {
                                pt.name.eq_ignore_ascii_case(match codec {
                                    VideoRxCodec::H264 => "h264",
                                    VideoRxCodec::Vp8 => "vp8",
                                    VideoRxCodec::Vp9 => "vp9",
                                })
                            }) {
                                offered.push((pt.id, codec));
                                matched.push(strip_transport_cc_feedback(pt));
                            }
                        }
                        if self.remote_video_ssrc != Some(content.ssrc)
                            || self.rx_video_pts != offered
                        {
                            self.video_reorderer = VideoRtpReorderer::new();
                            self.pictures = Pictures::default();
                            self.rx_video_units.clear();
                            self.rx_video_packets = 0;
                            self.rx_rtx_pts.clear();
                            self.remote_video_rtx_ssrc = None;
                            self.remote_video_ssrc = None;
                            self.rx_cvo_ext_id = None;
                            self.rx_cvo_seen = false;
                        }
                        self.rx_video_pts = offered;
                        if !matched.is_empty() {
                            self.remote_video_ssrc = Some(content.ssrc);
                            self.remote_video_rtx_ssrc = content
                                .ssrc_groups
                                .iter()
                                .find(|g| {
                                    g.semantics.eq_ignore_ascii_case("FID")
                                        && g.ssrcs.len() >= 2
                                        && g.ssrcs[0] == content.ssrc
                                })
                                .map(|g| g.ssrcs[1]);
                            self.rx_cvo_ext_id = content
                                .rtp_extensions
                                .iter()
                                .find(|e| e.uri.contains("video-orientation"))
                                .map(|ext| ext.id);
                            let mut rtx_pts = Vec::new();
                            for pt in &content.payload_types {
                                if pt.name.eq_ignore_ascii_case("rtx")
                                    && valid(pt)
                                    && let Some(apt) = pt.parameters.iter().find_map(|(k, v)| {
                                        (k == "apt").then(|| v.parse::<u8>().ok()).flatten().filter(
                                            |apt| {
                                                rx_video_codec_for_pt(&self.rx_video_pts, *apt)
                                                    .is_some()
                                            },
                                        )
                                    })
                                {
                                    matched.push(pt.clone());
                                    rtx_pts.push((pt.id, apt));
                                }
                            }
                            self.rx_rtx_pts = rtx_pts;
                            let ssrc_groups = if !self.rx_rtx_pts.is_empty() {
                                content.ssrc_groups.clone()
                            } else {
                                Vec::new()
                            };
                            answer_contents.push(MediaContent {
                                kind: MediaKind::Video,
                                ssrc: content.ssrc,
                                ssrc_groups,
                                payload_types: matched,
                                rtp_extensions: strip_transport_cc_extensions(
                                    &content.rtp_extensions,
                                ),
                            });
                        }
                    }
                }
            }
            log::info!(
                "tgcalls incoming channels negotiated: peer_video_ssrc={:?} rtx_ssrc={:?} rx_opus_pt={} rx_video_pts={:?} rx_rtx_pts={:?}",
                self.remote_video_ssrc,
                self.remote_video_rtx_ssrc,
                self.rx_opus_pt,
                self.rx_video_pts,
                self.rx_rtx_pts
            );
            self.queue_signaling(&SignalingMessage::NegotiateChannels(NegotiateChannels {
                exchange_id: neg.exchange_id,
                contents: answer_contents,
            }));
            self.send_local_offer_if_needed();
        }

        if !self.channels_negotiated {
            self.channels_negotiated = true;
            self.queue_media_state();
        }
        if self.remote_video_ssrc.is_some() {
            self.maybe_send_pli(self.last_now_ms);
        }
    }

    fn apply_remote_candidates(&mut self, candidates: &[String]) {
        let now_ms = self.last_now_ms;
        for sdp in candidates {
            let trimmed = sdp.strip_prefix("a=").unwrap_or(sdp).trim();
            if let Ok(candidate) = Candidate::from_sdp_string(trimmed) {
                let remote_ip = candidate.addr().ip();
                for turn in &mut self.turn_clients {
                    if turn.server_addr().is_ipv4() == remote_ip.is_ipv4() {
                        turn.ensure_permission(remote_ip, now_ms, &mut self.out_udp);
                    }
                }
                self.ice.add_remote_candidate(candidate);
            }
        }
    }

    fn register_srflx_address(&mut self, mapped: SocketAddr, base_socket: SocketAddr) {
        if let Some(host_addr) = self.direct_host_addr {
            if let Ok(srflx) = Candidate::server_reflexive(mapped, host_addr, Protocol::Udp)
                && let Some(sdp) = self
                    .ice
                    .add_local_candidate(srflx)
                    .map(Candidate::to_sdp_string)
                && self.initial_setup_sent
            {
                self.queue_signaling(&SignalingMessage::Candidates(vec![sdp]));
            }
        } else if let Ok(host) = Candidate::host(mapped, Protocol::Udp)
            && let Some(sdp) = self
                .ice
                .add_local_candidate(host)
                .map(Candidate::to_sdp_string)
        {
            let _ = base_socket;
            self.direct_host_addr = Some(mapped);
            if self.initial_setup_sent {
                self.queue_signaling(&SignalingMessage::Candidates(vec![sdp]));
            }
        }
    }

    fn register_relayed_address(&mut self, relayed: SocketAddr, local_socket: SocketAddr) {
        let local_base = self.direct_host_addr.unwrap_or(local_socket);
        if let Ok(cand) = Candidate::relayed(relayed, local_base, Protocol::Udp)
            && let Some(sdp) = self
                .ice
                .add_local_candidate(cand)
                .map(Candidate::to_sdp_string)
            && self.initial_setup_sent
        {
            self.queue_signaling(&SignalingMessage::Candidates(vec![sdp]));
        }
    }

    fn dispatch_inner_udp(
        &mut self,
        from: SocketAddr,
        to: SocketAddr,
        via_relay: Option<SocketAddr>,
        data: &[u8],
    ) -> Result<(), TgCallsError> {
        let Some(&first) = data.first() else {
            return Ok(());
        };
        let now = self.instant_at(self.last_now_ms);
        match first {
            0..=3 => self.handle_stun_udp(from, to, data, now),
            20..=63 => self.handle_dtls_udp(from, via_relay, data, now)?,
            128..=191 => self.handle_srtp_udp(data),
            _ => {}
        }
        Ok(())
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
        via_relay: Option<SocketAddr>,
        data: &[u8],
        now: Instant,
    ) -> Result<(), TgCallsError> {
        if self.remote_fingerprints.is_empty() {
            return Ok(());
        }
        self.last_dtls_peer = Some((from, via_relay));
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
        if is_rtcp_packet(data) {
            let Some(srtp) = &mut self.srtp else {
                return;
            };
            if srtp
                .unprotect_rtcp(data, &mut self.srtcp_decrypt_buf)
                .is_ok()
            {
                for ev in parse_rtcp_feedback(&self.srtcp_decrypt_buf) {
                    match ev {
                        RtcpFeedbackEvent::KeyframeRequest => {
                            self.tx_keyframe_requested = true;
                        }
                        RtcpFeedbackEvent::RembBitrate(bps) => {
                            self.tx_target_bitrate_bps =
                                bps.clamp(MIN_TX_VIDEO_BITRATE_BPS, MAX_TX_VIDEO_BITRATE_BPS);
                        }
                    }
                }
            }
            return;
        }

        let ordered = {
            let Some(srtp) = &mut self.srtp else {
                return;
            };
            let rtp = match srtp.unprotect_rtp(data, &mut self.srtp_decrypt_buf) {
                Ok(UnprotectOutcome::Rtp(rtp)) => rtp,
                Ok(UnprotectOutcome::RtcpIgnored) => return,
                Err(err) => {
                    if self.srtp_err_logged < 5 {
                        self.srtp_err_logged += 1;
                        let pt = data.get(1).map_or(0, |b| b & 0x7F);
                        let ssrc = if data.len() >= 12 {
                            u32::from_be_bytes([data[8], data[9], data[10], data[11]])
                        } else {
                            0
                        };
                        log::debug!(
                            "tgcalls SRTP unprotect failed: {err} (len={} pt={pt} ssrc={ssrc})",
                            data.len()
                        );
                    }
                    return;
                }
            };
            let stream_key = (rtp.ssrc, rtp.payload_type);
            if !self.seen_rx_streams.contains(&stream_key) && self.seen_rx_streams.len() < 16 {
                self.seen_rx_streams.push(stream_key);
                log::debug!(
                    "tgcalls RX RTP stream discovered: ssrc={} pt={} marker={} len={} first_byte={:#04x}",
                    rtp.ssrc,
                    rtp.payload_type,
                    rtp.marker,
                    rtp.payload.len(),
                    rtp.payload.first().copied().unwrap_or(0)
                );
            }
            if rtp.payload_type == self.rx_opus_pt {
                self.rx_audio_packets += 1;
                if self.rx_audio_packets == 1 {
                    log::info!(
                        "tgcalls first RX Opus SRTP packet (ssrc={} pt={} len={})",
                        rtp.ssrc,
                        rtp.payload_type,
                        rtp.payload.len()
                    );
                }
                let _ = self
                    .jitter
                    .push(u32::from(rtp.seq), rtp.payload, self.last_now_ms as f64);
                Vec::new()
            } else if self.remote_video_ssrc == Some(rtp.ssrc)
                && let Some(codec) = rx_video_codec_for_pt(&self.rx_video_pts, rtp.payload_type)
            {
                if let Some(deg) = self
                    .rx_cvo_ext_id
                    .and_then(|ext_id| rtp.cvo_rotation_deg(ext_id))
                {
                    self.rx_cvo_seen = true;
                    self.peer_video_rotation = deg;
                }
                self.rx_video_packets += 1;
                let marker = if rtp.marker {
                    RtpMarker::Set
                } else {
                    RtpMarker::Clear
                };
                self.video_reorderer.push(IncomingVideoRtp {
                    codec,
                    seq: rtp.seq,
                    timestamp: rtp.timestamp,
                    marker,
                    rotation_deg: self.peer_video_rotation,
                    now_ms: self.last_now_ms,
                    payload: rtp.payload,
                })
            } else if let Some((_, apt)) = self
                .rx_rtx_pts
                .iter()
                .copied()
                .find(|&(rtx_pt, _)| rtx_pt == rtp.payload_type)
                && let Some(codec) = rx_video_codec_for_pt(&self.rx_video_pts, apt)
                && rtp.payload.len() > 2
                && self.remote_video_ssrc != Some(rtp.ssrc)
                && self.remote_video_rtx_ssrc.is_none_or(|id| id == rtp.ssrc)
            {
                self.remote_video_rtx_ssrc.get_or_insert(rtp.ssrc);
                if let Some(deg) = self
                    .rx_cvo_ext_id
                    .and_then(|ext_id| rtp.cvo_rotation_deg(ext_id))
                {
                    self.rx_cvo_seen = true;
                    self.peer_video_rotation = deg;
                }
                let orig_seq = u16::from_be_bytes([rtp.payload[0], rtp.payload[1]]);
                let marker = if rtp.marker {
                    RtpMarker::Set
                } else {
                    RtpMarker::Clear
                };
                self.video_reorderer.push(IncomingVideoRtp {
                    codec,
                    seq: orig_seq,
                    timestamp: rtp.timestamp,
                    marker,
                    rotation_deg: self.peer_video_rotation,
                    now_ms: self.last_now_ms,
                    payload: &rtp.payload[2..],
                })
            } else {
                Vec::new()
            }
        };

        if !ordered.is_empty() {
            self.dispatch_ordered_video_packets(ordered);
        }
        self.flush_video_nacks();
    }

    fn dispatch_ordered_video_packets(&mut self, packets: Vec<OrderedVideoPacket>) {
        for pkt in packets {
            let au = self.pictures.push(&pkt);
            if let Some(au) = au {
                self.on_rx_video_unit(au);
            }
        }
    }

    fn flush_video_nacks(&mut self) {
        let missing = self.video_reorderer.take_nacks();
        if missing.is_empty() || !self.is_connected() {
            return;
        }
        let Some(media_ssrc) = self.remote_video_ssrc else {
            return;
        };
        let Some((src, dest)) = self.nominated_pair else {
            return;
        };
        let Some(srtp) = &mut self.srtp else {
            return;
        };
        let nack = build_rtcp_nack(self.local_video_ssrc, media_ssrc, &missing);
        if !nack.is_empty()
            && let Ok(srtcp) = srtp.protect_rtcp(&nack)
        {
            self.send_via_pair(src, dest, srtcp);
        }
    }

    fn maybe_send_rr_remb(&mut self, now_ms: u64) {
        if !self.is_connected()
            || self.rx_video_packets == 0
            || now_ms.saturating_sub(self.last_rr_remb_ms) < RR_REMB_INTERVAL_MS
        {
            return;
        }
        let Some(media_ssrc) = self.remote_video_ssrc else {
            return;
        };
        self.last_rr_remb_ms = now_ms;
        let Some(report) = self.video_reorderer.take_report() else {
            return;
        };
        let Some((src, dest)) = self.nominated_pair else {
            return;
        };
        let Some(srtp) = &mut self.srtp else {
            return;
        };
        let rr = build_rtcp_rr(self.local_video_ssrc, media_ssrc, report);
        let remb = build_rtcp_remb(self.local_video_ssrc, media_ssrc, report.remb_bitrate_bps);
        let mut compound = Vec::with_capacity(rr.len() + remb.len());
        compound.extend_from_slice(&rr);
        compound.extend_from_slice(&remb);
        if let Ok(srtcp) = srtp.protect_rtcp(&compound) {
            self.send_via_pair(src, dest, srtcp);
        }
    }

    fn on_rx_video_unit(&mut self, au: VideoAccessUnit) {
        self.rx_video_frames += 1;
        if !self.peer_video_active {
            self.peer_video_active = true;
        }
        if self.rx_video_frames == 1 || self.rx_video_frames.is_multiple_of(30) {
            log::info!(
                "tgcalls RX {:?} frame #{} ({} bytes, keyframe={})",
                au.codec,
                self.rx_video_frames,
                au.data.len(),
                au.is_keyframe
            );
        }
        self.rx_video_units.push(au);
    }

    fn maybe_send_pli(&mut self, now_ms: u64) {
        if !self.is_connected() || now_ms.saturating_sub(self.last_pli_ms) < PLI_MIN_INTERVAL_MS {
            return;
        }
        let Some(media_ssrc) = self.remote_video_ssrc else {
            return;
        };
        let Some((src, dest)) = self.nominated_pair else {
            return;
        };
        let Some(srtp) = &mut self.srtp else {
            return;
        };
        let pli = build_rtcp_pli(self.local_video_ssrc, media_ssrc);
        if let Ok(srtcp) = srtp.protect_rtcp(&pli) {
            self.last_pli_ms = now_ms;
            self.send_via_pair(src, dest, srtcp);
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

    fn send_via_pair(&mut self, src: SocketAddr, dest: SocketAddr, data: Vec<u8>) {
        let now_ms = self.last_now_ms;
        for turn in &mut self.turn_clients {
            if turn.relayed_addr() == Some(src) {
                turn.wrap_send_indication(dest, &data, now_ms, &mut self.out_udp);
                return;
            }
        }
        self.out_udp.push((dest, data));
    }

    fn drain_ice(&mut self) {
        while let Some(tx) = self.ice.poll_transmit() {
            self.send_via_pair(tx.source, tx.destination, tx.contents.into());
        }
        while let Some(event) = self.ice.poll_event() {
            match event {
                IceAgentEvent::IceConnectionStateChange(state) => {
                    log::info!("tgcalls ICE state -> {state:?}");
                    self.ice_state = state;
                    self.maybe_emit_connected();
                }
                IceAgentEvent::NominatedSend {
                    source,
                    destination,
                    ..
                } => {
                    log::info!("tgcalls ICE nominated pair: {source} -> {destination}");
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
                    let pkt = bytes.to_vec();
                    if let Some((src, dest)) = self.nominated_pair {
                        self.send_via_pair(src, dest, pkt);
                    } else if let Some((peer, via_relay)) = self.last_dtls_peer {
                        if let Some(relay_src) = via_relay {
                            self.send_via_pair(relay_src, peer, pkt);
                        } else {
                            self.out_udp.push((peer, pkt));
                        }
                    }
                }
                Output::BufferTooSmall { needed } => {
                    self.dtls_poll_buf
                        .resize(needed.max(DTLS_POLL_BUFFER_LEN), 0);
                }
                Output::Timeout(at) => {
                    self.dtls_deadline = Some(at);
                    break;
                }
                Output::PeerCert(der) => pending_cert_verify = Some(der.to_vec()),
                Output::KeyingMaterial(km, profile) => {
                    self.pending_keying = Some((km, profile));
                }
                Output::Connected => {
                    log::info!("tgcalls DTLS handshake connected");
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
            log::info!("tgcalls MEDIA CONNECTED (relayed={})", self.is_relayed());
            self.connected_emitted = true;
            self.out_events.push(TgCallsOutput::Connected);
            self.maybe_send_pli(self.last_now_ms);
        }
    }

    fn fail_session(&mut self, reason: String) {
        if self.closed {
            return;
        }
        log::warn!("tgcalls session failed: {reason}");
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
        if let Some(mapped) = parse_stun_mapped_address(data) {
            log::info!("tgcalls STUN mapped={mapped} via {from}");
            self.register_srflx_address(mapped, probe.local_addr);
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

fn build_turn_clients(servers: &[WebRtcIceServer], entropy: [u8; 32]) -> Vec<TurnClient> {
    let mut clients = Vec::new();
    for server in servers {
        if !server.is_turn || clients.len() >= MAX_TURN_CLIENTS {
            continue;
        }
        if let (Some(user), Some(pass)) = (server.username.clone(), server.password.clone()) {
            clients.push(TurnClient::new(server.addr, user, pass, entropy));
        }
    }
    clients
}

fn rx_video_codec_for_pt(formats: &[(u8, VideoRxCodec)], pt: u8) -> Option<VideoRxCodec> {
    formats
        .iter()
        .find_map(|&(id, codec)| (id == pt).then_some(codec))
}

fn strip_transport_cc_feedback(pt: &PayloadType) -> PayloadType {
    let mut cloned = pt.clone();
    cloned
        .feedback_types
        .retain(|fb| !fb.kind.eq_ignore_ascii_case("transport-cc"));
    cloned
}

fn strip_transport_cc_extensions(exts: &[RtpExtension]) -> Vec<RtpExtension> {
    exts.iter()
        .filter(|ext| !ext.uri.contains("transport-wide-cc"))
        .cloned()
        .collect()
}

fn default_audio_content(ssrc: u32, opus_pt: u8) -> MediaContent {
    MediaContent {
        kind: MediaKind::Audio,
        ssrc,
        ssrc_groups: Vec::new(),
        payload_types: vec![PayloadType {
            id: opus_pt,
            name: "opus".to_owned(),
            clockrate: OPUS_CLOCK_RATE,
            channels: 2,
            feedback_types: Vec::new(),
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

fn default_video_content(ssrc: u32, rtx_ssrc: u32) -> MediaContent {
    let feedback = vec![
        FeedbackType {
            kind: "goog-remb".to_owned(),
            subtype: String::new(),
        },
        FeedbackType {
            kind: "ccm".to_owned(),
            subtype: "fir".to_owned(),
        },
        FeedbackType {
            kind: "nack".to_owned(),
            subtype: String::new(),
        },
        FeedbackType {
            kind: "nack".to_owned(),
            subtype: "pli".to_owned(),
        },
    ];
    MediaContent {
        kind: MediaKind::Video,
        ssrc,
        ssrc_groups: vec![SsrcGroup {
            semantics: "FID".to_owned(),
            ssrcs: vec![ssrc, rtx_ssrc],
        }],
        payload_types: vec![
            PayloadType {
                id: H264_PAYLOAD_TYPE,
                name: "H264".to_owned(),
                clockrate: H264_CLOCK_RATE,
                channels: 0,
                feedback_types: feedback.clone(),
                parameters: vec![
                    ("level-asymmetry-allowed".to_owned(), "1".to_owned()),
                    ("packetization-mode".to_owned(), "1".to_owned()),
                    ("profile-level-id".to_owned(), "42e01f".to_owned()),
                ],
            },
            PayloadType {
                id: 103,
                name: "rtx".to_owned(),
                clockrate: H264_CLOCK_RATE,
                channels: 0,
                feedback_types: Vec::new(),
                parameters: vec![("apt".to_owned(), H264_PAYLOAD_TYPE.to_string())],
            },
            PayloadType {
                id: 104,
                name: "H264".to_owned(),
                clockrate: H264_CLOCK_RATE,
                channels: 0,
                feedback_types: feedback,
                parameters: vec![
                    ("level-asymmetry-allowed".to_owned(), "1".to_owned()),
                    ("packetization-mode".to_owned(), "1".to_owned()),
                    ("profile-level-id".to_owned(), "42001f".to_owned()),
                ],
            },
            PayloadType {
                id: 105,
                name: "rtx".to_owned(),
                clockrate: H264_CLOCK_RATE,
                channels: 0,
                feedback_types: Vec::new(),
                parameters: vec![("apt".to_owned(), "104".to_owned())],
            },
        ],
        rtp_extensions: vec![RtpExtension {
            id: 4,
            uri: "urn:3gpp:video-orientation".to_owned(),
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
            && let Some(addr) = decode_xor_addr(val, trans_id)
        {
            return Some(addr);
        }
        if attr_type == STUN_ATTR_MAPPED_ADDRESS && fallback.is_none() {
            fallback = decode_plain_addr(val);
        }
        pos += (attr_len + 3) & !3;
    }
    fallback
}

pub(super) fn local_credentials(entropy: &[u8; 32]) -> IceCreds {
    IceCreds {
        ufrag: derive_ice_token(entropy, b"crangram-ice-ufrag", 16),
        pass: derive_ice_token(entropy, b"crangram-ice-pwd", 24),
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

pub(super) fn derive_tie_breaker(entropy: &[u8; 32]) -> u64 {
    let mut input = [0u8; 16 + 32];
    input[..16].copy_from_slice(b"crangram-ice-tie");
    input[16..].copy_from_slice(entropy);
    let digest = sha256(&input);
    u64::from_le_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ])
}

pub(super) fn derive_u32(entropy: &[u8; 32], domain: &[u8; 17]) -> u32 {
    let mut input = [0u8; 17 + 32];
    input[..17].copy_from_slice(domain);
    input[17..].copy_from_slice(entropy);
    let digest = sha256(&input);
    u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]).max(1)
}

pub(super) fn transport(
    cert: DtlsCertificate,
    local_creds: IceCreds,
    tie_breaker: u64,
    role: SrtpRole,
    base_instant: Instant,
) -> Result<(IceAgent, Dtls), TgCallsError> {
    let dtls_config = Arc::new(
        Config::builder()
            .with_crypto_provider(default_provider())
            .srtp_profiles(&[SrtpProfile::AES128_CM_SHA1_80])
            .use_server_cookie(false)
            .build()
            .map_err(|err| TgCallsError::Dtls(err.to_string()))?,
    );

    let mut dtls = Dtls::new_12(dtls_config, cert, base_instant);
    dtls.set_active(role == SrtpRole::Client);

    let mut ice = IceAgent::with_hmac(local_creds, &HMAC_SHA1_PROVIDER);
    ice.set_controlling(role == SrtpRole::Client);
    ice.set_control_tie_breaker(tie_breaker);

    Ok((ice, dtls))
}
