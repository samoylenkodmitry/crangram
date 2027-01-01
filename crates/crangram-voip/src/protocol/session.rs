use core::net::SocketAddr;

use crangram_crypto::{CryptoError, sha256};
use zeroize::Zeroizing;

use crate::{
    audio::{
        AudioPipeError, FRAME_SAMPLES_20MS, JitterBuffer, MAX_OPUS_PACKET, OPUS_SAMPLE_RATE,
        PopResult, VoiceDecoder, VoiceDsp, VoiceEncoder,
    },
    protocol::{
        CallAction, CallCrypto, CallEndReason, CallEndpoint, CallError, CallId, CallMedia,
        CallPacket, CallPacketKind, CallRole, CallState, DhParams, EndpointKind, EndpointTable,
        VOIP_MAX_LAYER, VOIP_MIN_LAYER,
        packet::{AudioFrameHeader, encode_audio_into},
    },
};

const DH_KEY_LEN: usize = 256;
const FRAME_DURATION_MS: u32 = 20;
const CONNECTING_PING_INTERVAL_MS: u64 = 500;
const ACTIVE_PING_INTERVAL_MS: u64 = 1_000;
const BITRATE_UPDATE_INTERVAL_MS: u64 = 1_000;
const DEFAULT_BITRATE_BPS: i32 = 32_000;
const MAX_VALID_RTT_MS: f32 = 60_000.0;
const PADDING_LEN: usize = 27;
const PENDING_ACK_SLOTS: usize = 32;
const PENDING_ACK_MASK: usize = PENDING_ACK_SLOTS - 1;

/// Live call status and media telemetry snapshot for UI presentation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CallMetrics {
    /// Current call lifecycle state.
    pub state: CallState,
    /// Elapsed active call duration in whole seconds.
    pub duration_secs: u32,
    /// Active round-trip time estimate in milliseconds.
    pub rtt_ms: f32,
    /// Smoothed frame loss rate in `0.0..=1.0`.
    pub loss_rate: f32,
    /// Interarrival jitter estimate in milliseconds.
    pub jitter_ms: f32,
    /// Current Opus encoder target bitrate in bits per second.
    pub bitrate_bps: i32,
    /// Normalized capture RMS level in `0.0..=1.0` (`0.0` while muted).
    pub mic_level: f32,
    /// Local microphone mute state.
    pub muted: bool,
    /// Loudspeaker routing preference.
    pub speaker: bool,
    /// Four-emoji verification fingerprint once DH completes.
    pub emojis: Option<[&'static str; 4]>,
    /// Currently preferred transport path, if any endpoint is registered.
    pub active_endpoint: Option<EndpointKind>,
}

/// Encrypted UDP datagram emitted by [`VoipCallSession`] for transport dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundDatagram {
    /// Destination socket address.
    pub to: SocketAddr,
    /// Wire bytes (`routing_tag[16] || msg_key[16] || ciphertext`).
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, Default)]
struct PendingTx {
    occupied: bool,
    seq: u32,
    endpoint_id: i64,
}

#[derive(Debug)]
struct AckTracker {
    next_tx_seq: u32,
    rx_highest_seq: Option<u32>,
    rx_mask: u32,
    pending: [PendingTx; PENDING_ACK_SLOTS],
}

impl AckTracker {
    const fn new() -> Self {
        Self {
            next_tx_seq: 1,
            rx_highest_seq: None,
            rx_mask: 0,
            pending: [PendingTx {
                occupied: false,
                seq: 0,
                endpoint_id: 0,
            }; PENDING_ACK_SLOTS],
        }
    }

    fn alloc_tx_seq(&mut self) -> u32 {
        let seq = self.next_tx_seq;
        self.next_tx_seq = self.next_tx_seq.wrapping_add(1).max(1);
        seq
    }

    fn alloc_tx(&mut self, endpoint_id: i64, endpoints: &mut EndpointTable) -> u32 {
        let seq = self.alloc_tx_seq();
        let slot = &mut self.pending[(seq as usize) & PENDING_ACK_MASK];
        if slot.occupied {
            endpoints.record_lost(slot.endpoint_id);
        }
        *slot = PendingTx {
            occupied: true,
            seq,
            endpoint_id,
        };
        seq
    }

    fn ack_header(&self) -> (u32, u32) {
        (self.rx_highest_seq.unwrap_or(0), self.rx_mask)
    }

    fn record_rx(&mut self, seq: u32) {
        match self.rx_highest_seq {
            None => {
                self.rx_highest_seq = Some(seq);
                self.rx_mask = 0;
            }
            Some(highest) => {
                let delta = seq.wrapping_sub(highest).cast_signed();
                if delta > 0 {
                    let shift = delta as u32;
                    self.rx_mask = if shift >= 32 {
                        0
                    } else {
                        (self.rx_mask << shift) | (1 << (shift - 1))
                    };
                    self.rx_highest_seq = Some(seq);
                } else if (-32..0).contains(&delta) {
                    let bit = (-delta - 1) as u32;
                    self.rx_mask |= 1 << bit;
                }
            }
        }
    }

    fn apply_remote_ack(&mut self, ack_seq: u32, ack_mask: u32) {
        if ack_seq == 0 && ack_mask == 0 {
            return;
        }
        self.clear_pending(ack_seq);
        for bit in 0..32u32 {
            if (ack_mask >> bit) & 1 != 0 {
                self.clear_pending(ack_seq.wrapping_sub(bit + 1));
            }
        }
    }

    fn clear_pending(&mut self, seq: u32) {
        let slot = &mut self.pending[(seq as usize) & PENDING_ACK_MASK];
        if slot.occupied && slot.seq == seq {
            slot.occupied = false;
        }
    }

    fn reset(&mut self) {
        *self = Self::new();
    }
}

/// Sans-I/O VoIP session uniting signaling state, DH crypto, endpoints, Opus, jitter, and DSP.
#[derive(Debug)]
pub struct VoipCallSession {
    state: CallState,
    media: CallMedia,
    call_id: Option<CallId>,
    access_hash: Option<i64>,
    peer_id: i64,
    crypto: CallCrypto,
    pending_g_b: Option<Vec<u8>>,
    endpoints: EndpointTable,
    encoder: VoiceEncoder,
    decoder: VoiceDecoder,
    jitter: JitterBuffer,
    dsp: VoiceDsp,
    acks: AckTracker,
    audio_seq: u32,
    audio_timestamp_ms: u32,
    ping_seq: u32,
    last_ping_ms: Option<u64>,
    last_bitrate_update_ms: Option<u64>,
    connected_at_ms: Option<u64>,
    ended_at_ms: Option<u64>,
    last_now_ms: u64,
    bitrate_bps: i32,
    mic_level: f32,
    muted: bool,
    sent_muted: bool,
    peer_muted: bool,
    speaker: bool,
    padding_seed: Zeroizing<[u8; 32]>,
    padding_counter: u64,
    encode_buf: [u8; MAX_OPUS_PACKET],
    packet_buf: Vec<u8>,
}

impl VoipCallSession {
    /// Creates an outgoing call session and emits [`CallAction::RequestCall`].
    pub fn new_outgoing(
        user_id: i64,
        random_id: i32,
        dh: DhParams<'_>,
        private_a: &[u8; DH_KEY_LEN],
        media: CallMedia,
    ) -> Result<(Self, CallAction), CallError> {
        let (crypto, g_a_hash) = CallCrypto::begin_caller(dh.p, dh.g, private_a)?;
        let session = Self::build(
            user_id,
            None,
            None,
            crypto,
            None,
            media,
            CallState::WaitingAccept,
        )?;
        let action = CallAction::RequestCall {
            user_id,
            random_id,
            g_a_hash,
            protocol_min_layer: VOIP_MIN_LAYER,
            protocol_max_layer: VOIP_MAX_LAYER,
            video: media.is_video(),
        };
        Ok((session, action))
    }

    /// Creates an incoming call session and emits [`CallAction::ReceivedCall`].
    pub fn new_incoming(
        call_id: i64,
        access_hash: i64,
        peer_id: i64,
        dh: DhParams<'_>,
        g_a_hash: [u8; 32],
        private_b: &[u8; DH_KEY_LEN],
        media: CallMedia,
    ) -> Result<(Self, Vec<CallAction>), CallError> {
        let (crypto, g_b) = CallCrypto::begin_callee(dh.p, dh.g, g_a_hash, private_b)?;
        let session = Self::build(
            peer_id,
            Some(CallId(call_id)),
            Some(access_hash),
            crypto,
            Some(g_b),
            media,
            CallState::IncomingRinging,
        )?;
        let actions = vec![CallAction::ReceivedCall {
            call_id,
            access_hash,
        }];
        Ok((session, actions))
    }

    /// Records the server-assigned call handle after `phoneCallWaiting` arrives.
    pub fn set_call_handle(&mut self, call_id: i64, access_hash: i64) {
        self.call_id = Some(CallId(call_id));
        self.access_hash = Some(access_hash);
    }

    /// Replaces the UDP reflector and P2P endpoint list (for example from `phone.confirmCall`).
    pub fn set_endpoints(&mut self, endpoints: Vec<CallEndpoint>) {
        if matches!(self.state, CallState::Ended(_)) {
            return;
        }
        self.endpoints.replace(endpoints);
    }

    /// Accepts an incoming ringing call and emits [`CallAction::AcceptCall`].
    pub fn accept(&mut self) -> Result<CallAction, CallError> {
        if self.state != CallState::IncomingRinging {
            return Err(CallError::InvalidState(
                "accept requires IncomingRinging state",
            ));
        }
        let call_id = self
            .call_id
            .ok_or(CallError::InvalidState("missing call_id"))?
            .0;
        let access_hash = self
            .access_hash
            .ok_or(CallError::InvalidState("missing access_hash"))?;
        let g_b = self
            .pending_g_b
            .take()
            .ok_or(CallError::InvalidState("callee g_b already sent"))?;
        self.state = CallState::Confirming;
        Ok(CallAction::AcceptCall {
            call_id,
            access_hash,
            g_b,
        })
    }

    /// Handles `phoneCallAccepted` on the caller and emits [`CallAction::ConfirmCall`].
    pub fn on_call_accepted(
        &mut self,
        peer_g_b: &[u8],
        call_id: i64,
        access_hash: i64,
        endpoints: Vec<CallEndpoint>,
    ) -> Result<CallAction, CallError> {
        if self.state != CallState::WaitingAccept {
            return Err(CallError::InvalidState(
                "on_call_accepted requires WaitingAccept state",
            ));
        }
        let (g_a, key_fingerprint, _emojis) = self.crypto.finish_caller(peer_g_b)?;
        self.call_id = Some(CallId(call_id));
        self.access_hash = Some(access_hash);
        self.endpoints.replace(endpoints);
        self.state = CallState::Connecting;
        Ok(CallAction::ConfirmCall {
            call_id,
            access_hash,
            g_a,
            key_fingerprint,
        })
    }

    /// Handles `phoneCall` confirmation on the callee, verifying `g_a` and key fingerprint.
    pub fn on_call_confirmed(
        &mut self,
        peer_g_a: &[u8],
        expected_fingerprint: i64,
        endpoints: Vec<CallEndpoint>,
    ) -> Result<(), CallError> {
        if !matches!(self.state, CallState::Accepting | CallState::Confirming) {
            return Err(CallError::InvalidState(
                "on_call_confirmed requires Accepting or Confirming state",
            ));
        }
        let _emojis = self.crypto.finish_callee(peer_g_a, expected_fingerprint)?;
        self.endpoints.replace(endpoints);
        self.state = CallState::Connecting;
        Ok(())
    }

    /// Handles `phoneCallDiscarded` received from Telegram signaling.
    pub fn on_call_discarded(&mut self, reason: CallEndReason) {
        if matches!(self.state, CallState::Ended(_)) {
            return;
        }
        self.finish_session(reason, None);
    }

    /// Ends the call locally and emits [`CallAction::DiscardCall`] if a server handle exists.
    pub fn hangup(&mut self, now_ms: u64) -> Option<CallAction> {
        if matches!(self.state, CallState::Ended(_)) {
            return None;
        }
        let duration = self.duration_secs(now_ms) as i32;
        let connection_id = self.endpoints.select_best(now_ms).map_or(0, |ep| ep.id);
        let handle = self.call_id.zip(self.access_hash);
        self.finish_session(CallEndReason::Hangup, Some(now_ms));
        handle.map(|(call_id, access_hash)| CallAction::DiscardCall {
            call_id: call_id.0,
            access_hash,
            duration,
            reason: CallEndReason::Hangup,
            connection_id,
            video: self.media.is_video(),
        })
    }

    /// Decrypts and processes an incoming `phone.sendSignalingData` payload.
    pub fn on_signaling_data(
        &mut self,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<Vec<OutboundDatagram>, CallError> {
        self.last_now_ms = now_ms;
        if matches!(self.state, CallState::Ended(_)) {
            return Ok(Vec::new());
        }
        let body = self.crypto.decrypt_signaling(bytes)?;
        let packet = CallPacket::decode(&body)?;
        self.mix_padding_bytes(&body, now_ms);
        self.handle_packet(packet, None, None, now_ms)
    }

    /// Decrypts, validates, and processes an incoming UDP datagram.
    pub fn on_udp_datagram(
        &mut self,
        from: SocketAddr,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<Vec<OutboundDatagram>, CallError> {
        self.last_now_ms = now_ms;
        if matches!(self.state, CallState::Ended(_)) {
            return Ok(Vec::new());
        }
        if !matches!(self.state, CallState::Connecting | CallState::Active) {
            return Err(CallError::InvalidState(
                "UDP datagram received before call connected",
            ));
        }
        let (routing_tag, body) = self.crypto.decrypt_packet(bytes)?;
        let packet = CallPacket::decode(&body)?;
        let endpoint_id = self.endpoints.match_incoming(from, routing_tag);
        if let Some(id) = endpoint_id {
            self.endpoints.record_rx(id, now_ms);
        }
        self.mix_padding_bytes(&body, now_ms);
        self.handle_packet(packet, Some((from, routing_tag)), endpoint_id, now_ms)
    }

    /// Runs capture DSP on one 20 ms mono frame, encodes Opus if unmuted, and seals a datagram.
    pub fn push_capture_pcm_20ms(
        &mut self,
        pcm_960: &[f32],
        now_ms: u64,
        entropy: &[u8],
    ) -> Result<Option<OutboundDatagram>, CallError> {
        self.last_now_ms = now_ms;
        if pcm_960.len() != FRAME_SAMPLES_20MS {
            return Err(CallError::Audio(AudioPipeError::Codec(format!(
                "expected {FRAME_SAMPLES_20MS} PCM samples, got {}",
                pcm_960.len()
            ))));
        }
        if !matches!(self.state, CallState::Connecting | CallState::Active)
            || !self.crypto.has_shared_key()
        {
            self.mic_level = 0.0;
            return Ok(None);
        }
        if self.muted {
            self.mic_level = 0.0;
            return Ok(None);
        }
        if entropy.len() < PADDING_LEN {
            return Err(CallError::Crypto(CryptoError::InvalidPadding));
        }
        self.mix_padding_bytes(entropy, now_ms);

        let mut frame = [0.0_f32; FRAME_SAMPLES_20MS];
        frame.copy_from_slice(pcm_960);
        self.mic_level = self.dsp.process_capture(&mut frame);

        let Some(ep) = self.endpoints.select_best(now_ms).copied() else {
            return Err(CallError::NoEndpoint);
        };
        let encoded_len = self.encoder.encode_frame(&frame, &mut self.encode_buf)?;
        let seq = self.acks.alloc_tx(ep.id, &mut self.endpoints);
        let (ack, ack_mask) = self.acks.ack_header();
        let header = AudioFrameHeader {
            seq,
            ack,
            ack_mask,
            audio_seq: self.audio_seq,
            timestamp_ms: self.audio_timestamp_ms,
        };
        encode_audio_into(
            &mut self.packet_buf,
            header,
            &self.encode_buf[..encoded_len],
        );
        self.audio_seq = self.audio_seq.wrapping_add(1);
        self.audio_timestamp_ms = self.audio_timestamp_ms.wrapping_add(FRAME_DURATION_MS);

        let bytes = self
            .crypto
            .encrypt_packet(ep.peer_tag, &self.packet_buf, entropy)?;
        self.endpoints.record_sent(ep.id);
        Ok(Some(OutboundDatagram { to: ep.addr, bytes }))
    }

    /// Produces one 20 ms mono playback frame and feeds it as the echo-cancellation reference.
    pub fn pull_playback_pcm_20ms(&mut self, out_960: &mut [f32], now_ms: u64) {
        self.last_now_ms = now_ms;
        if out_960.len() < FRAME_SAMPLES_20MS
            || !matches!(self.state, CallState::Connecting | CallState::Active)
        {
            out_960.fill(0.0);
            return;
        }
        let (frame, tail) = out_960.split_at_mut(FRAME_SAMPLES_20MS);
        match self.jitter.pop() {
            PopResult::Packet(packet) => {
                if self.decoder.decode_frame(packet, frame).is_err() {
                    self.decoder.conceal_loss(frame);
                }
            }
            PopResult::Fec(next_packet) => {
                if self.decoder.decode_fec(next_packet, frame).is_err() {
                    self.decoder.conceal_loss(frame);
                }
            }
            PopResult::Lost => self.decoder.conceal_loss(frame),
            PopResult::Empty => frame.fill(0.0),
        }
        tail.fill(0.0);
        self.dsp.feed_playback_reference(frame);
    }

    /// Returns the next media control deadline after a call step.
    #[must_use]
    pub fn deadline_ms(&self) -> Option<u64> {
        if !matches!(self.state, CallState::Connecting | CallState::Active)
            || !self.crypto.has_shared_key()
        {
            return None;
        }
        let bitrate = self
            .last_bitrate_update_ms
            .map(|at| at.saturating_add(BITRATE_UPDATE_INTERVAL_MS));
        let ping = self
            .last_ping_ms
            .filter(|_| !self.endpoints.is_empty())
            .map(|at| at.saturating_add(self.ping_interval()));
        bitrate.into_iter().chain(ping).min()
    }

    /// Returns the start of the current duration counter, if running.
    #[must_use]
    pub fn connected_at_ms(&self) -> Option<u64> {
        self.connected_at_ms.filter(|_| self.ended_at_ms.is_none())
    }

    fn ping_interval(&self) -> u64 {
        if self.state == CallState::Connecting {
            CONNECTING_PING_INTERVAL_MS
        } else {
            ACTIVE_PING_INTERVAL_MS
        }
    }

    /// Emits periodic keepalive pings, P2P probes, mute updates, and adapts Opus bitrate.
    pub fn tick(&mut self, now_ms: u64, entropy: &[u8]) -> Vec<OutboundDatagram> {
        self.last_now_ms = now_ms;
        if !matches!(self.state, CallState::Connecting | CallState::Active)
            || !self.crypto.has_shared_key()
        {
            return Vec::new();
        }
        self.mix_padding_bytes(entropy, now_ms);

        let mut out = Vec::new();
        if self.sent_muted != self.muted
            && let Some(ep) = self.endpoints.select_best(now_ms).copied()
            && let Ok(dg) = self.seal_control(
                &ep,
                CallPacketKind::MuteState { muted: self.muted },
                entropy,
            )
        {
            self.sent_muted = self.muted;
            out.push(dg);
        }

        let ping_interval = self.ping_interval();
        let should_ping = match self.last_ping_ms {
            None => true,
            Some(prev) => now_ms.saturating_sub(prev) >= ping_interval,
        };
        if should_ping && !self.endpoints.is_empty() {
            self.last_ping_ms = Some(now_ms);
            let targets: Vec<CallEndpoint> = self.endpoints.iter().copied().collect();
            for ep in targets {
                let seq = self.ping_seq;
                self.ping_seq = self.ping_seq.wrapping_add(1);
                let kind = CallPacketKind::Ping {
                    seq,
                    sent_ms: now_ms,
                };
                if let Ok(dg) = self.seal_control(&ep, kind, entropy) {
                    out.push(dg);
                }
            }
        }

        let should_adapt = match self.last_bitrate_update_ms {
            None => true,
            Some(prev) => now_ms.saturating_sub(prev) >= BITRATE_UPDATE_INTERVAL_MS,
        };
        if should_adapt {
            self.last_bitrate_update_ms = Some(now_ms);
            let stats = self.jitter.stats();
            let rtt = self
                .endpoints
                .select_best(now_ms)
                .filter(|ep| ep.rtt_ms > 0.0)
                .map_or(stats.rtt_ms, |ep| ep.rtt_ms);
            let target = self.endpoints.recommended_bitrate_bps(stats.loss_rate, rtt);
            if target != self.bitrate_bps {
                self.bitrate_bps = target;
                self.encoder.set_bitrate_bps(target);
            }
        }
        out
    }

    /// Sets local microphone mute state; propagated to the peer on the next [`Self::tick`].
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if muted {
            self.mic_level = 0.0;
        }
    }

    /// Sets the preferred loudspeaker routing flag reported in [`CallMetrics`].
    pub fn set_speaker(&mut self, speaker: bool) {
        self.speaker = speaker;
    }

    /// Returns a snapshot of live call state and media telemetry.
    #[must_use]
    pub fn metrics(&self, now_ms: u64) -> CallMetrics {
        let stats = self.jitter.stats();
        let active_ep = self.endpoints.select_best(now_ms);
        let rtt_ms = active_ep
            .filter(|ep| ep.rtt_ms > 0.0)
            .map_or(stats.rtt_ms, |ep| ep.rtt_ms);
        CallMetrics {
            state: self.state,
            duration_secs: self.duration_secs(now_ms),
            rtt_ms,
            loss_rate: stats.loss_rate,
            jitter_ms: stats.jitter_ms,
            bitrate_bps: self.bitrate_bps,
            mic_level: if self.muted { 0.0 } else { self.mic_level },
            muted: self.muted,
            speaker: self.speaker,
            emojis: self.crypto.emoji_fingerprint(),
            active_endpoint: active_ep.map(|ep| ep.kind),
        }
    }

    /// Returns the current lifecycle state.
    #[must_use]
    pub const fn state(&self) -> CallState {
        self.state
    }

    /// Returns the local participant role.
    #[must_use]
    pub const fn role(&self) -> CallRole {
        self.crypto.local_role()
    }

    /// Returns the server-assigned call ID once known.
    #[must_use]
    pub const fn call_id(&self) -> Option<CallId> {
        self.call_id
    }

    /// Returns the remote user ID associated with this call.
    #[must_use]
    pub const fn peer_id(&self) -> i64 {
        self.peer_id
    }

    /// Returns `true` when the remote peer reported its microphone muted.
    #[must_use]
    pub const fn is_peer_muted(&self) -> bool {
        self.peer_muted
    }

    /// Returns the negotiated 256-byte Diffie-Hellman call key once established.
    #[must_use]
    pub fn shared_key(&self) -> Option<&[u8; DH_KEY_LEN]> {
        self.crypto.shared_key()
    }

    fn build(
        peer_id: i64,
        call_id: Option<CallId>,
        access_hash: Option<i64>,
        crypto: CallCrypto,
        pending_g_b: Option<Vec<u8>>,
        media: CallMedia,
        state: CallState,
    ) -> Result<Self, CallError> {
        let mut encoder = VoiceEncoder::new()?;
        encoder.set_bitrate_bps(DEFAULT_BITRATE_BPS);
        let decoder = VoiceDecoder::new()?;
        let dsp = VoiceDsp::new(OPUS_SAMPLE_RATE as f32)?;
        Ok(Self {
            state,
            media,
            call_id,
            access_hash,
            peer_id,
            crypto,
            pending_g_b,
            endpoints: EndpointTable::new(),
            encoder,
            decoder,
            jitter: JitterBuffer::with_default_capacity(),
            dsp,
            acks: AckTracker::new(),
            audio_seq: 0,
            audio_timestamp_ms: 0,
            ping_seq: 0,
            last_ping_ms: None,
            last_bitrate_update_ms: None,
            connected_at_ms: None,
            ended_at_ms: None,
            last_now_ms: 0,
            bitrate_bps: DEFAULT_BITRATE_BPS,
            mic_level: 0.0,
            muted: false,
            sent_muted: false,
            peer_muted: false,
            speaker: false,
            padding_seed: Zeroizing::new([0; 32]),
            padding_counter: 0,
            encode_buf: [0; MAX_OPUS_PACKET],
            packet_buf: Vec::with_capacity(256),
        })
    }

    fn handle_packet(
        &mut self,
        packet: CallPacket,
        reply_to: Option<(SocketAddr, [u8; 16])>,
        endpoint_id: Option<i64>,
        now_ms: u64,
    ) -> Result<Vec<OutboundDatagram>, CallError> {
        self.acks.record_rx(packet.seq);
        self.acks.apply_remote_ack(packet.ack, packet.ack_mask);

        if self.state == CallState::Connecting {
            self.state = CallState::Active;
            self.connected_at_ms = Some(now_ms);
        }

        match packet.kind {
            CallPacketKind::AudioOpus {
                seq, opus_frame, ..
            } => {
                let _ = self.jitter.push(seq, &opus_frame, now_ms as f64)?;
            }
            CallPacketKind::Ping { seq, sent_ms } => {
                let pong = CallPacketKind::Pong {
                    ping_seq: seq,
                    echo_ms: sent_ms,
                };
                if let Some((addr, tag)) = reply_to {
                    let dg = self.seal_to(addr, tag, endpoint_id, pong, &[])?;
                    return Ok(vec![dg]);
                }
                if let Some(ep) = self.endpoints.select_best(now_ms).copied() {
                    let dg = self.seal_control(&ep, pong, &[])?;
                    return Ok(vec![dg]);
                }
            }
            CallPacketKind::Pong { echo_ms, .. } => {
                if now_ms >= echo_ms {
                    let rtt = (now_ms - echo_ms) as f32;
                    if rtt <= MAX_VALID_RTT_MS {
                        self.jitter.update_rtt_ms(rtt);
                        if let Some(id) = endpoint_id {
                            self.endpoints.record_rtt(id, rtt);
                        }
                    }
                }
            }
            CallPacketKind::Ack { ack_seq, ack_mask } => {
                self.acks.apply_remote_ack(ack_seq, ack_mask);
            }
            CallPacketKind::MuteState { muted } => self.peer_muted = muted,
            CallPacketKind::BitrateHint { bps } => {
                let stats = self.jitter.stats();
                let adaptive = self
                    .endpoints
                    .recommended_bitrate_bps(stats.loss_rate, stats.rtt_ms);
                let target = bps.min(adaptive).clamp(16_000, 48_000);
                self.bitrate_bps = target;
                self.encoder.set_bitrate_bps(target);
            }
            CallPacketKind::Hangup => self.finish_session(CallEndReason::Hangup, Some(now_ms)),
            CallPacketKind::SignalingJson(_) | CallPacketKind::VideoFrame { .. } => {}
        }
        Ok(Vec::new())
    }

    fn seal_control(
        &mut self,
        ep: &CallEndpoint,
        kind: CallPacketKind,
        entropy: &[u8],
    ) -> Result<OutboundDatagram, CallError> {
        self.seal_to(ep.addr, ep.peer_tag, Some(ep.id), kind, entropy)
    }

    fn seal_to(
        &mut self,
        to: SocketAddr,
        routing_tag: [u8; 16],
        endpoint_id: Option<i64>,
        kind: CallPacketKind,
        entropy: &[u8],
    ) -> Result<OutboundDatagram, CallError> {
        let seq = match endpoint_id {
            Some(id) => self.acks.alloc_tx(id, &mut self.endpoints),
            None => self.acks.alloc_tx_seq(),
        };
        let (ack, ack_mask) = self.acks.ack_header();
        let body = CallPacket {
            seq,
            ack,
            ack_mask,
            kind,
        }
        .encode();

        let bytes = if entropy.len() >= PADDING_LEN {
            self.crypto.encrypt_packet(routing_tag, &body, entropy)?
        } else {
            let pad = self.derive_padding();
            self.crypto.encrypt_packet(routing_tag, &body, &pad)?
        };
        if let Some(id) = endpoint_id {
            self.endpoints.record_sent(id);
        }
        Ok(OutboundDatagram { to, bytes })
    }

    fn mix_padding_bytes(&mut self, bytes: &[u8], now_ms: u64) {
        if bytes.is_empty() {
            return;
        }
        const CHUNK: usize = 64;
        let mut block = Zeroizing::new([0u8; 48 + CHUNK]);
        for chunk in bytes.chunks(CHUNK) {
            block[..32].copy_from_slice(&*self.padding_seed);
            block[32..40].copy_from_slice(&now_ms.to_le_bytes());
            block[40..48].copy_from_slice(&self.padding_counter.to_le_bytes());
            block[48..48 + chunk.len()].copy_from_slice(chunk);
            *self.padding_seed = sha256(&block[..48 + chunk.len()]);
            self.padding_counter = self.padding_counter.wrapping_add(1);
        }
    }

    fn derive_padding(&mut self) -> [u8; PADDING_LEN] {
        let mut input = Zeroizing::new([0u8; 40]);
        input[..32].copy_from_slice(&*self.padding_seed);
        input[32..40].copy_from_slice(&self.padding_counter.to_le_bytes());
        let digest = sha256(&*input);
        *self.padding_seed = digest;
        self.padding_counter = self.padding_counter.wrapping_add(1);
        let mut out = [0u8; PADDING_LEN];
        out.copy_from_slice(&digest[..PADDING_LEN]);
        out
    }

    fn finish_session(&mut self, reason: CallEndReason, now_ms: Option<u64>) {
        self.state = CallState::Ended(reason);
        self.ended_at_ms = now_ms.or(self.ended_at_ms).or(Some(self.last_now_ms));
        self.pending_g_b = None;
        self.crypto.clear_secrets();
        self.encoder.reset();
        self.decoder.reset();
        self.jitter.reset();
        self.dsp.reset();
        self.acks.reset();
        self.mic_level = 0.0;
    }

    fn duration_secs(&self, now_ms: u64) -> u32 {
        let Some(start) = self.connected_at_ms else {
            return 0;
        };
        let end = self.ended_at_ms.unwrap_or(now_ms);
        let secs = end.saturating_sub(start) / 1_000;
        u32::try_from(secs).unwrap_or(u32::MAX)
    }
}
