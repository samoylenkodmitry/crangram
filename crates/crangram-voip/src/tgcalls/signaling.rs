use core::fmt;

use crangram_crypto::{Aes256Ctr, constant_time_eq};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::tgcalls::TgCallsError;

const MSG_KEY_LEN: usize = 16;
const SEQ_LEN: usize = 4;
const SINGLE_MESSAGE_SEQ_BIT: u32 = 1 << 31;
const REQUIRES_ACK_SEQ_BIT: u32 = 1 << 30;
const SEQ_MASK: u32 = 0x3FFF_FFFF;
const CUSTOM_FRAME_ID: u8 = 127;
const EMPTY_FRAME_ID: u8 = 254;
const ACK_FRAME_ID: u8 = 255;
const REPLAY_RING_LEN: usize = 64;
const MAX_JSON_DEPTH: usize = 32;
const MAX_SIGNALING_PACKET_LEN: usize = 16 * 1024;
const RESEND_DELAY_MS: u64 = 3_000;

/// Call direction selecting Telegram `tgcalls/v2` signaling key schedule offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallDirection {
    /// Local endpoint initiated the call (`x_enc = 128`, `x_dec = 136`).
    Outgoing,
    /// Local endpoint received the call (`x_enc = 136`, `x_dec = 128`).
    Incoming,
}

/// DTLS certificate fingerprint entry inside [`InitialSetup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DtlsFingerprint {
    /// Hash algorithm identifier (typically `"sha-256"`).
    pub hash: String,
    /// DTLS setup role (`"actpass"`, `"active"`, or `"passive"`).
    pub setup: String,
    /// Colon-separated uppercase hexadecimal certificate digest.
    pub fingerprint: String,
}

/// RTCP feedback entry inside [`PayloadType`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedbackType {
    /// Feedback type identifier (for example `"transport-cc"`, `"nack"`, `"ccm"`).
    pub kind: String,
    /// Optional feedback subtype (for example `"pli"`, `"fir"`, or `""`).
    pub subtype: String,
}

/// SSRC grouping entry inside [`MediaContent`] (for example `FID` RTX groups).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrcGroup {
    /// Group semantics string (for example `"FID"`).
    pub semantics: String,
    /// Member synchronization source identifiers.
    pub ssrcs: Vec<u32>,
}

/// Media stream kind inside [`MediaContent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// Opus audio channel.
    Audio,
    /// Video channel (H.264 / VP8 / VP9 / AV1).
    Video,
}

/// RTP payload type negotiation entry inside [`MediaContent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadType {
    /// Numeric RTP payload type ID (for example `111` for Opus or `102` for H.264).
    pub id: u8,
    /// Encoding name (for example `"opus"` or `"H264"`).
    pub name: String,
    /// RTP clock rate in Hz (for example `48_000` or `90_000`).
    pub clockrate: u32,
    /// Channel count advertised in SDP (for example `2` for Opus, `0` for video).
    pub channels: u32,
    /// RTCP feedback mechanisms advertised for this payload type.
    pub feedback_types: Vec<FeedbackType>,
    /// Format parameters (`fmtp` key/value pairs).
    pub parameters: Vec<(String, String)>,
}

/// RTP header extension mapping entry inside [`MediaContent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtpExtension {
    /// Numeric extension ID (`1..=14` for one-byte header extensions).
    pub id: u8,
    /// Extension URI.
    pub uri: String,
}

/// Audio or video media description carried inside [`NegotiateChannels`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaContent {
    /// Media kind (`"audio"` or `"video"`).
    pub kind: MediaKind,
    /// Primary RTP synchronization source identifier.
    pub ssrc: u32,
    /// Optional SSRC groupings (`FID`, etc.).
    pub ssrc_groups: Vec<SsrcGroup>,
    /// Offered or accepted RTP payload types.
    pub payload_types: Vec<PayloadType>,
    /// Offered or accepted RTP header extensions.
    pub rtp_extensions: Vec<RtpExtension>,
}

/// `tgcalls/v2` `InitialSetup` signaling message payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialSetup {
    /// ICE username fragment (`a=ice-ufrag`).
    pub ufrag: String,
    /// ICE password (`a=ice-pwd`).
    pub pwd: String,
    /// Whether ICE renomination is supported.
    pub renomination: bool,
    /// Local DTLS certificate fingerprints and setup roles.
    pub fingerprints: Vec<DtlsFingerprint>,
}

/// `tgcalls/v2` `NegotiateChannels` signaling message payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NegotiateChannels {
    /// Correlation exchange ID echoed in the peer's answer.
    pub exchange_id: u32,
    /// Negotiated audio and video media descriptions.
    pub contents: Vec<MediaContent>,
}

/// `tgcalls/v2` `MediaState` signaling message payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaState {
    /// Whether the sender's microphone is muted.
    pub is_muted: bool,
    /// Camera video state (`"inactive"`, `"suspended"`, or `"active"`).
    pub video_state: String,
    /// Video rotation in degrees (`0`, `90`, `180`, `270`).
    pub video_rotation: i32,
    /// Screencast state (`"inactive"`, `"suspended"`, or `"active"`).
    pub screencast_state: String,
    /// Whether the sender reports low battery state.
    pub is_battery_low: bool,
}

/// Decoded `tgcalls/v2` signaling JSON message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignalingMessage {
    /// Initial ICE credentials and DTLS fingerprint setup.
    InitialSetup(InitialSetup),
    /// Channel codec, SSRC, and RTP header extension negotiation.
    NegotiateChannels(NegotiateChannels),
    /// Trickled ICE candidate `sdpString` entries.
    Candidates(Vec<String>),
    /// Sender mute, video, rotation, screencast, and battery state update.
    MediaState(MediaState),
    /// Forward-compatible variant for unrecognized `@type` signaling messages.
    Unknown,
}

struct UnackedFrame {
    seq: u32,
    frame_bytes: Vec<u8>,
    last_sent_ms: u64,
}

/// `tgcalls/v2` `EncryptedConnection(Type::Signaling)` reliable AES-256-CTR transport (version `8.0.0`/`9.0.0`).
pub struct SignalingCrypto {
    call_key: Zeroizing<[u8; 256]>,
    direction: CallDirection,
    tx_counter: u32,
    seen_packet_counters: [u32; REPLAY_RING_LEN],
    seen_packet_count: usize,
    seen_packet_write: usize,
    acked_incoming_counters: Vec<u32>,
    pending_acks_to_send: Vec<u32>,
    unacked_outgoing: Vec<UnackedFrame>,
    need_immediate_ack: bool,
}

impl fmt::Debug for SignalingCrypto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignalingCrypto")
            .field("direction", &self.direction)
            .field("tx_counter", &self.tx_counter)
            .field("unacked_outgoing", &self.unacked_outgoing.len())
            .finish_non_exhaustive()
    }
}

impl ZeroizeOnDrop for SignalingCrypto {}

impl SignalingCrypto {
    /// Creates a new signaling crypto context from the 256-byte DH call key and call direction.
    #[must_use]
    pub fn new(call_key: [u8; 256], direction: CallDirection) -> Self {
        Self {
            call_key: Zeroizing::new(call_key),
            direction,
            tx_counter: 0,
            seen_packet_counters: [0; REPLAY_RING_LEN],
            seen_packet_count: 0,
            seen_packet_write: 0,
            acked_incoming_counters: Vec::with_capacity(32),
            pending_acks_to_send: Vec::with_capacity(16),
            unacked_outgoing: Vec::with_capacity(16),
            need_immediate_ack: false,
        }
    }

    /// Encrypts a reliable `kCustomId` JSON signaling message per `tgcalls/v2` `EncryptedConnection` V2.
    pub fn encrypt_reliable(&mut self, json_utf8: &[u8], now_ms: u64) -> Vec<u8> {
        let seq = self.alloc_seq_reliable();
        let mut frame = Vec::with_capacity(SEQ_LEN + 1 + 4 + json_utf8.len());
        frame.extend_from_slice(&seq.to_be_bytes());
        frame.push(CUSTOM_FRAME_ID);
        frame.extend_from_slice(&(json_utf8.len() as u32).to_be_bytes());
        frame.extend_from_slice(json_utf8);

        let send_enqueued = !self.unacked_outgoing.is_empty();
        self.unacked_outgoing.push(UnackedFrame {
            seq,
            frame_bytes: frame.clone(),
            last_sent_ms: if send_enqueued { 0 } else { now_ms },
        });
        if send_enqueued {
            for item in &mut self.unacked_outgoing {
                item.last_sent_ms = 0;
            }
            return self.build_service_packet(now_ms);
        }
        let mut plaintext = Zeroizing::new(frame);
        self.append_acks_and_resends(&mut plaintext, now_ms);
        self.encrypt_prepared(&plaintext)
    }

    /// Encrypts a raw unframed packet (`seq || payload`) for compatibility tests.
    pub fn encrypt(&mut self, json_utf8: &[u8]) -> Vec<u8> {
        let seq = self.alloc_seq_plain();
        let mut plaintext = Zeroizing::new(Vec::with_capacity(SEQ_LEN + json_utf8.len()));
        plaintext.extend_from_slice(&seq.to_be_bytes());
        plaintext.extend_from_slice(json_utf8);
        self.encrypt_prepared(&plaintext)
    }

    /// Decrypts, authenticates, processes ACKs, and extracts all JSON payloads from a V2 packet.
    pub fn decrypt_v2(&mut self, wire: &[u8]) -> Result<Vec<Vec<u8>>, TgCallsError> {
        if wire.len() < MSG_KEY_LEN + SEQ_LEN + 1 {
            return Err(TgCallsError::SignalingTooShort);
        }
        let mut msg_key = [0u8; MSG_KEY_LEN];
        msg_key.copy_from_slice(&wire[..MSG_KEY_LEN]);
        let x = self.decrypt_offset();

        let (mut aes_key, mut aes_iv) = derive_signaling_aes(&self.call_key, &msg_key, x);
        let mut plaintext = Zeroizing::new(wire[MSG_KEY_LEN..].to_vec());
        let mut ctr = Aes256Ctr::new(&aes_key, &aes_iv);
        ctr.apply_keystream(&mut plaintext);
        aes_key.zeroize();
        aes_iv.zeroize();

        let expected = signaling_msg_key(&self.call_key, &plaintext, x);
        if !constant_time_eq(&expected, &msg_key) {
            return Err(TgCallsError::MsgKeyMismatch);
        }

        let first_seq =
            u32::from_be_bytes([plaintext[0], plaintext[1], plaintext[2], plaintext[3]]);
        let first_counter = first_seq & SEQ_MASK;
        if !self.register_packet_counter(first_counter) {
            return Err(TgCallsError::ReplayedSignalingPacket(first_counter));
        }

        let mut messages = Vec::new();
        let mut pos = SEQ_LEN;
        let mut current_seq = first_seq;
        let mut additional = false;
        let mut first_requiring_ack = true;

        while pos < plaintext.len() {
            let frame_type = plaintext[pos];
            pos += 1;
            let single_msg = (current_seq & SINGLE_MESSAGE_SEQ_BIT) != 0;
            let requires_ack = (current_seq & REQUIRES_ACK_SEQ_BIT) != 0;
            let counter = current_seq & SEQ_MASK;

            match frame_type {
                EMPTY_FRAME_ID => {}
                ACK_FRAME_ID => {
                    self.ack_outgoing(current_seq);
                }
                CUSTOM_FRAME_ID => {
                    if pos + 4 > plaintext.len() {
                        break;
                    }
                    let len = usize::try_from(u32::from_be_bytes([
                        plaintext[pos],
                        plaintext[pos + 1],
                        plaintext[pos + 2],
                        plaintext[pos + 3],
                    ]))
                    .unwrap_or(usize::MAX);
                    pos += 4;
                    if pos.checked_add(len).is_none_or(|end| end > plaintext.len()) {
                        break;
                    }
                    let payload = plaintext[pos..pos + len].to_vec();
                    pos += len;

                    let skip = if requires_ack {
                        let is_new = self.register_acked_incoming(counter, first_requiring_ack);
                        first_requiring_ack = false;
                        if is_new {
                            self.need_immediate_ack = true;
                        }
                        if !self.pending_acks_to_send.contains(&current_seq) {
                            self.pending_acks_to_send.push(current_seq);
                        }
                        !is_new
                    } else {
                        additional && !self.register_packet_counter(counter)
                    };
                    if !skip {
                        messages.push(payload);
                    }
                }
                _ => {
                    // Fallback if peer sent raw JSON without V2 framing.
                    if !additional && (frame_type == b'{' || frame_type == b'[') {
                        messages.push(plaintext[SEQ_LEN..].to_vec());
                    }
                    break;
                }
            }

            if pos >= plaintext.len() || single_msg {
                break;
            }
            if pos + SEQ_LEN + 1 > plaintext.len() {
                break;
            }
            current_seq = u32::from_be_bytes([
                plaintext[pos],
                plaintext[pos + 1],
                plaintext[pos + 2],
                plaintext[pos + 3],
            ]);
            pos += SEQ_LEN;
            additional = true;
        }
        Ok(messages)
    }

    pub(super) fn deadline_ms(&self, now_ms: u64) -> Option<u64> {
        if self.need_immediate_ack || !self.pending_acks_to_send.is_empty() {
            return Some(now_ms);
        }
        // The sender retransmits frames in order. A later pending frame
        // cannot bypass the first one until that frame is due.
        self.unacked_outgoing
            .first()
            .map(|frame| frame.last_sent_ms.saturating_add(RESEND_DELAY_MS))
    }

    /// Emits ACK or retransmission service packets when due at `now_ms`.
    pub fn poll_service_packets(&mut self, now_ms: u64) -> Vec<Vec<u8>> {
        let has_due_resend = self
            .unacked_outgoing
            .iter()
            .any(|item| now_ms.saturating_sub(item.last_sent_ms) >= RESEND_DELAY_MS);
        if self.need_immediate_ack || has_due_resend || !self.pending_acks_to_send.is_empty() {
            self.need_immediate_ack = false;
            vec![self.build_service_packet(now_ms)]
        } else {
            Vec::new()
        }
    }

    fn build_service_packet(&mut self, now_ms: u64) -> Vec<u8> {
        let seq = self.alloc_seq_plain();
        let mut plaintext = Zeroizing::new(Vec::with_capacity(256));
        plaintext.extend_from_slice(&seq.to_be_bytes());
        plaintext.push(EMPTY_FRAME_ID);
        self.append_acks_and_resends(&mut plaintext, now_ms);
        self.encrypt_prepared(&plaintext)
    }

    fn append_acks_and_resends(&mut self, buf: &mut Vec<u8>, now_ms: u64) {
        let mut consumed_acks = 0usize;
        for &ack_seq in &self.pending_acks_to_send {
            if MSG_KEY_LEN + buf.len() + 5 > MAX_SIGNALING_PACKET_LEN {
                break;
            }
            buf.extend_from_slice(&ack_seq.to_be_bytes());
            buf.push(ACK_FRAME_ID);
            consumed_acks += 1;
        }
        if consumed_acks > 0 {
            self.pending_acks_to_send.drain(..consumed_acks);
        }
        for item in &mut self.unacked_outgoing {
            let due = item.last_sent_ms == 0
                || now_ms.saturating_sub(item.last_sent_ms) >= RESEND_DELAY_MS;
            if !due {
                break;
            }
            if MSG_KEY_LEN + buf.len() + item.frame_bytes.len() > MAX_SIGNALING_PACKET_LEN {
                break;
            }
            buf.extend_from_slice(&item.frame_bytes);
            item.last_sent_ms = now_ms;
        }
    }

    fn encrypt_prepared(&self, plaintext: &[u8]) -> Vec<u8> {
        let x = self.encrypt_offset();
        let msg_key = signaling_msg_key(&self.call_key, plaintext, x);
        let (mut aes_key, mut aes_iv) = derive_signaling_aes(&self.call_key, &msg_key, x);
        let mut body = Zeroizing::new(plaintext.to_vec());
        let mut ctr = Aes256Ctr::new(&aes_key, &aes_iv);
        ctr.apply_keystream(&mut body);
        aes_key.zeroize();
        aes_iv.zeroize();

        let mut wire = Vec::with_capacity(MSG_KEY_LEN + body.len());
        wire.extend_from_slice(&msg_key);
        wire.extend_from_slice(&body);
        wire
    }

    fn alloc_seq_plain(&mut self) -> u32 {
        self.tx_counter = self.tx_counter.wrapping_add(1) & SEQ_MASK;
        if self.tx_counter == 0 {
            self.tx_counter = 1;
        }
        self.tx_counter
    }

    fn alloc_seq_reliable(&mut self) -> u32 {
        self.alloc_seq_plain() | REQUIRES_ACK_SEQ_BIT
    }

    fn register_packet_counter(&mut self, counter: u32) -> bool {
        if self.seen_packet_counters[..self.seen_packet_count].contains(&counter) {
            return false;
        }
        self.seen_packet_counters[self.seen_packet_write] = counter;
        self.seen_packet_write = (self.seen_packet_write + 1) % REPLAY_RING_LEN;
        if self.seen_packet_count < REPLAY_RING_LEN {
            self.seen_packet_count += 1;
        }
        true
    }

    fn register_acked_incoming(&mut self, counter: u32, first_in_packet: bool) -> bool {
        let pos = self
            .acked_incoming_counters
            .partition_point(|&c| c < counter);
        let already = self.acked_incoming_counters.get(pos) == Some(&counter);
        if first_in_packet {
            self.acked_incoming_counters.drain(..pos);
            if !already {
                self.acked_incoming_counters.insert(0, counter);
            }
        } else if !already {
            self.acked_incoming_counters.insert(pos, counter);
        }
        !already
    }

    fn ack_outgoing(&mut self, seq: u32) {
        if let Some(pos) = self.unacked_outgoing.iter().position(|f| f.seq == seq) {
            self.unacked_outgoing.remove(pos);
        }
    }

    const fn encrypt_offset(&self) -> usize {
        match self.direction {
            CallDirection::Outgoing => 128,
            CallDirection::Incoming => 136,
        }
    }

    const fn decrypt_offset(&self) -> usize {
        match self.direction {
            CallDirection::Outgoing => 136,
            CallDirection::Incoming => 128,
        }
    }
}

fn signaling_msg_key(key: &[u8; 256], plaintext: &[u8], x: usize) -> [u8; MSG_KEY_LEN] {
    let mut hasher = Sha256::new();
    hasher.update(&key[88 + x..120 + x]);
    hasher.update(plaintext);
    let digest = hasher.finalize();
    let mut msg_key = [0u8; MSG_KEY_LEN];
    msg_key.copy_from_slice(&digest[8..24]);
    msg_key
}

fn derive_signaling_aes(
    key: &[u8; 256],
    msg_key: &[u8; MSG_KEY_LEN],
    x: usize,
) -> ([u8; 32], [u8; 16]) {
    let mut ha = Sha256::new();
    ha.update(msg_key);
    ha.update(&key[x..x + 36]);
    let mut sha256_a: [u8; 32] = ha.finalize().into();

    let mut hb = Sha256::new();
    hb.update(&key[x + 40..x + 76]);
    hb.update(msg_key);
    let mut sha256_b: [u8; 32] = hb.finalize().into();

    let mut aes_key = [0u8; 32];
    aes_key[..8].copy_from_slice(&sha256_a[..8]);
    aes_key[8..24].copy_from_slice(&sha256_b[8..24]);
    aes_key[24..32].copy_from_slice(&sha256_a[24..32]);

    let mut aes_iv = [0u8; 16];
    aes_iv[..4].copy_from_slice(&sha256_b[..4]);
    aes_iv[4..12].copy_from_slice(&sha256_a[8..16]);
    aes_iv[12..16].copy_from_slice(&sha256_b[24..28]);

    sha256_a.zeroize();
    sha256_b.zeroize();
    (aes_key, aes_iv)
}

/// Encodes a [`SignalingMessage`] as compact UTF-8 JSON bytes matching official `tgcalls/v2`.
#[must_use]
pub fn encode_signaling_message(msg: &SignalingMessage) -> Vec<u8> {
    let mut out = String::with_capacity(384);
    match msg {
        SignalingMessage::InitialSetup(setup) => write_initial_setup(&mut out, setup),
        SignalingMessage::NegotiateChannels(neg) => write_negotiate_channels(&mut out, neg),
        SignalingMessage::Candidates(candidates) => write_candidates(&mut out, candidates),
        SignalingMessage::MediaState(state) => write_media_state(&mut out, state),
        SignalingMessage::Unknown => out.push_str(r#"{"@type":"Unknown"}"#),
    }
    out.into_bytes()
}

/// Parses a UTF-8 JSON `tgcalls/v2` signaling message.
///
/// Unknown `@type` values return `Ok(SignalingMessage::Unknown)`.
pub fn decode_signaling_message(bytes: &[u8]) -> Result<SignalingMessage, TgCallsError> {
    let text = core::str::from_utf8(bytes)
        .map_err(|_| TgCallsError::InvalidJson("payload is not valid UTF-8".to_owned()))?;
    let mut parser = JsonParser::new(text);
    let root = parser.parse_value(0)?;
    parser.skip_ws();
    if !parser.is_eof() {
        return Err(TgCallsError::InvalidJson("trailing content".to_owned()));
    }
    let JsonValue::Object(fields) = root else {
        return Err(TgCallsError::InvalidJson(
            "root must be an object".to_owned(),
        ));
    };
    let msg_type = find_str(&fields, "@type").unwrap_or("");
    match msg_type {
        "InitialSetup" => parse_initial_setup(&fields).map(SignalingMessage::InitialSetup),
        "NegotiateChannels" => {
            parse_negotiate_channels(&fields).map(SignalingMessage::NegotiateChannels)
        }
        "Candidates" => parse_candidates(&fields).map(SignalingMessage::Candidates),
        "MediaState" => parse_media_state(&fields).map(SignalingMessage::MediaState),
        _ => Ok(SignalingMessage::Unknown),
    }
}

fn write_initial_setup(out: &mut String, setup: &InitialSetup) {
    out.push_str(r#"{"@type":"InitialSetup","ufrag":"#);
    push_json_string(out, &setup.ufrag);
    out.push_str(r#","pwd":"#);
    push_json_string(out, &setup.pwd);
    out.push_str(r#","renomination":"#);
    out.push_str(if setup.renomination { "true" } else { "false" });
    out.push_str(r#","fingerprints":["#);
    for (idx, fp) in setup.fingerprints.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(r#"{"hash":"#);
        push_json_string(out, &fp.hash);
        out.push_str(r#","setup":"#);
        push_json_string(out, &fp.setup);
        out.push_str(r#","fingerprint":"#);
        push_json_string(out, &fp.fingerprint);
        out.push('}');
    }
    out.push_str("]}");
}

fn write_negotiate_channels(out: &mut String, neg: &NegotiateChannels) {
    out.push_str(r#"{"@type":"NegotiateChannels","exchangeId":"#);
    push_json_string(out, &neg.exchange_id.to_string());
    out.push_str(r#","contents":["#);
    for (idx, content) in neg.contents.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_media_content(out, content);
    }
    out.push_str("]}");
}

fn write_media_content(out: &mut String, content: &MediaContent) {
    let kind_str = match content.kind {
        MediaKind::Audio => "audio",
        MediaKind::Video => "video",
    };
    out.push_str(r#"{"type":"#);
    push_json_string(out, kind_str);
    out.push_str(r#","ssrc":"#);
    push_json_string(out, &content.ssrc.to_string());
    if !content.ssrc_groups.is_empty() {
        out.push_str(r#","ssrcGroups":["#);
        for (idx, grp) in content.ssrc_groups.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            out.push_str(r#"{"semantics":"#);
            push_json_string(out, &grp.semantics);
            out.push_str(r#","ssrcs":["#);
            for (s_idx, ssrc) in grp.ssrcs.iter().enumerate() {
                if s_idx > 0 {
                    out.push(',');
                }
                push_json_string(out, &ssrc.to_string());
            }
            out.push_str("]}");
        }
        out.push(']');
    }
    if !content.payload_types.is_empty() {
        out.push_str(r#","payloadTypes":["#);
        for (idx, pt) in content.payload_types.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            write_payload_type(out, pt);
        }
        out.push(']');
    }
    out.push_str(r#","rtpExtensions":["#);
    for (idx, ext) in content.rtp_extensions.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(r#"{"id":"#);
        out.push_str(&ext.id.to_string());
        out.push_str(r#","uri":"#);
        push_json_string(out, &ext.uri);
        out.push('}');
    }
    out.push_str("]}");
}

fn write_payload_type(out: &mut String, pt: &PayloadType) {
    out.push_str(r#"{"id":"#);
    out.push_str(&pt.id.to_string());
    out.push_str(r#","name":"#);
    push_json_string(out, &pt.name);
    out.push_str(r#","clockrate":"#);
    out.push_str(&pt.clockrate.to_string());
    out.push_str(r#","channels":"#);
    out.push_str(&pt.channels.to_string());
    out.push_str(r#","feedbackTypes":["#);
    for (idx, fb) in pt.feedback_types.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(r#"{"type":"#);
        push_json_string(out, &fb.kind);
        out.push_str(r#","subtype":"#);
        push_json_string(out, &fb.subtype);
        out.push('}');
    }
    out.push_str(r#"],"parameters":{"#);
    for (idx, (k, v)) in pt.parameters.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_json_string(out, k);
        out.push(':');
        push_json_string(out, v);
    }
    out.push_str("}}");
}

fn write_candidates(out: &mut String, candidates: &[String]) {
    out.push_str(r#"{"@type":"Candidates","candidates":["#);
    for (idx, sdp) in candidates.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(r#"{"sdpString":"#);
        push_json_string(out, sdp);
        out.push('}');
    }
    out.push_str("]}");
}

fn write_media_state(out: &mut String, state: &MediaState) {
    out.push_str(r#"{"@type":"MediaState","muted":"#);
    out.push_str(if state.is_muted { "true" } else { "false" });
    out.push_str(r#","lowBattery":"#);
    out.push_str(if state.is_battery_low {
        "true"
    } else {
        "false"
    });
    out.push_str(r#","videoState":"#);
    push_json_string(out, &state.video_state);
    out.push_str(r#","videoRotation":"#);
    out.push_str(&state.video_rotation.to_string());
    out.push_str(r#","screencastState":"#);
    push_json_string(out, &state.screencast_state);
    out.push('}');
}

fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str(r#"\""#),
            '\\' => out.push_str(r"\\"),
            '\x08' => out.push_str(r"\b"),
            '\x0C' => out.push_str(r"\f"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!(r"\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn parse_initial_setup(fields: &[(String, JsonValue)]) -> Result<InitialSetup, TgCallsError> {
    let ufrag = find_str(fields, "ufrag")
        .ok_or_else(|| TgCallsError::InvalidJson("InitialSetup missing ufrag".to_owned()))?
        .to_owned();
    let pwd = find_str(fields, "pwd")
        .ok_or_else(|| TgCallsError::InvalidJson("InitialSetup missing pwd".to_owned()))?
        .to_owned();
    let renomination = find_bool(fields, "renomination").unwrap_or(false);
    let fp_arr = find_array(fields, "fingerprints").unwrap_or(&[]);
    let mut fingerprints = Vec::with_capacity(fp_arr.len());
    for entry in fp_arr {
        let JsonValue::Object(obj) = entry else {
            continue;
        };
        let (Some(hash), Some(setup), Some(fingerprint)) = (
            find_str(obj, "hash"),
            find_str(obj, "setup"),
            find_str(obj, "fingerprint"),
        ) else {
            continue;
        };
        fingerprints.push(DtlsFingerprint {
            hash: hash.to_owned(),
            setup: setup.to_owned(),
            fingerprint: fingerprint.to_owned(),
        });
    }
    Ok(InitialSetup {
        ufrag,
        pwd,
        renomination,
        fingerprints,
    })
}

fn parse_negotiate_channels(
    fields: &[(String, JsonValue)],
) -> Result<NegotiateChannels, TgCallsError> {
    let exchange_id = find_u32_or_str(fields, "exchangeId").ok_or_else(|| {
        TgCallsError::InvalidJson("NegotiateChannels missing exchangeId".to_owned())
    })?;
    let mut contents = Vec::new();
    if let Some(arr) = find_array(fields, "contents") {
        for item in arr {
            if let JsonValue::Object(obj) = item {
                contents.push(parse_media_content(obj)?);
            }
        }
    }
    Ok(NegotiateChannels {
        exchange_id,
        contents,
    })
}

fn parse_media_content(fields: &[(String, JsonValue)]) -> Result<MediaContent, TgCallsError> {
    let kind = match find_str(fields, "type") {
        Some("video") => MediaKind::Video,
        _ => MediaKind::Audio,
    };
    let ssrc = find_u32_or_str(fields, "ssrc")
        .ok_or_else(|| TgCallsError::InvalidJson("media content missing valid ssrc".to_owned()))?;
    let mut ssrc_groups = Vec::new();
    if let Some(arr) = find_array(fields, "ssrcGroups") {
        for item in arr {
            if let JsonValue::Object(obj) = item
                && let Some(semantics) = find_str(obj, "semantics")
            {
                let ssrcs = find_array(obj, "ssrcs").map_or_default(|list| {
                    list.iter()
                        .filter_map(|v| match v {
                            JsonValue::String(s) | JsonValue::Number(s) => s.parse::<u32>().ok(),
                            _ => None,
                        })
                        .collect()
                });
                ssrc_groups.push(SsrcGroup {
                    semantics: semantics.to_owned(),
                    ssrcs,
                });
            }
        }
    }
    let mut payload_types = Vec::new();
    if let Some(arr) = find_array(fields, "payloadTypes") {
        for item in arr {
            if let JsonValue::Object(obj) = item {
                payload_types.push(parse_payload_type(obj)?);
            }
        }
    }
    let mut rtp_extensions = Vec::new();
    if let Some(arr) = find_array(fields, "rtpExtensions") {
        for item in arr {
            let JsonValue::Object(obj) = item else {
                continue;
            };
            if let (Some(id), Some(uri)) = (find_u32_or_str(obj, "id"), find_str(obj, "uri"))
                && let Ok(id_u8) = u8::try_from(id)
            {
                rtp_extensions.push(RtpExtension {
                    id: id_u8,
                    uri: uri.to_owned(),
                });
            }
        }
    }
    Ok(MediaContent {
        kind,
        ssrc,
        ssrc_groups,
        payload_types,
        rtp_extensions,
    })
}

fn parse_payload_type(fields: &[(String, JsonValue)]) -> Result<PayloadType, TgCallsError> {
    let id = find_u32_or_str(fields, "id")
        .and_then(|v| u8::try_from(v).ok())
        .ok_or_else(|| TgCallsError::InvalidJson("payloadType missing valid id".to_owned()))?;
    let name = find_str(fields, "name")
        .ok_or_else(|| TgCallsError::InvalidJson("payloadType missing name".to_owned()))?
        .to_owned();
    let clockrate = find_u32_or_str(fields, "clockrate").unwrap_or(0);
    let channels = find_u32_or_str(fields, "channels").unwrap_or(0);
    let feedback_types = find_array(fields, "feedbackTypes").map_or_default(|arr| {
        arr.iter()
            .filter_map(|v| match v {
                JsonValue::Object(obj) => Some(FeedbackType {
                    kind: find_str(obj, "type")?.to_owned(),
                    subtype: find_str(obj, "subtype").unwrap_or("").to_owned(),
                }),
                JsonValue::String(s) => Some(FeedbackType {
                    kind: s.clone(),
                    subtype: String::new(),
                }),
                _ => None,
            })
            .collect()
    });
    let parameters = match find_field(fields, "parameters") {
        Some(JsonValue::Object(obj)) => obj
            .iter()
            .filter_map(|(k, v)| match v {
                JsonValue::String(s) => Some((k.clone(), s.clone())),
                JsonValue::Number(n) => Some((k.clone(), n.clone())),
                JsonValue::Bool(b) => Some((k.clone(), b.to_string())),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    Ok(PayloadType {
        id,
        name,
        clockrate,
        channels,
        feedback_types,
        parameters,
    })
}

fn parse_candidates(fields: &[(String, JsonValue)]) -> Result<Vec<String>, TgCallsError> {
    let arr = find_array(fields, "candidates")
        .or_else(|| find_array(fields, "iceCandidates"))
        .ok_or_else(|| TgCallsError::InvalidJson("Candidates missing candidates".to_owned()))?;
    let mut out = Vec::with_capacity(arr.len());
    for entry in arr {
        if let JsonValue::Object(obj) = entry
            && let Some(sdp) = find_str(obj, "sdpString")
        {
            out.push(sdp.to_owned());
        }
    }
    Ok(out)
}

fn parse_media_state(fields: &[(String, JsonValue)]) -> Result<MediaState, TgCallsError> {
    let is_muted = find_bool(fields, "muted")
        .or_else(|| find_bool(fields, "isMuted"))
        .unwrap_or(false);
    let video_state = find_str(fields, "videoState")
        .unwrap_or("inactive")
        .to_owned();
    let video_rotation = find_i32(fields, "videoRotation").unwrap_or(0);
    let screencast_state = find_str(fields, "screencastState")
        .unwrap_or("inactive")
        .to_owned();
    let is_battery_low = find_bool(fields, "lowBattery")
        .or_else(|| find_bool(fields, "isBatteryLow"))
        .unwrap_or(false);
    Ok(MediaState {
        is_muted,
        video_state,
        video_rotation,
        screencast_state,
        is_battery_low,
    })
}

enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Self>),
    Object(Vec<(String, Self)>),
}

fn find_field<'a>(fields: &'a [(String, JsonValue)], key: &str) -> Option<&'a JsonValue> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn find_str<'a>(fields: &'a [(String, JsonValue)], key: &str) -> Option<&'a str> {
    match find_field(fields, key)? {
        JsonValue::String(s) => Some(s.as_str()),
        _ => None,
    }
}

fn find_bool(fields: &[(String, JsonValue)], key: &str) -> Option<bool> {
    match find_field(fields, key)? {
        JsonValue::Bool(b) => Some(*b),
        _ => None,
    }
}

fn find_array<'a>(fields: &'a [(String, JsonValue)], key: &str) -> Option<&'a [JsonValue]> {
    match find_field(fields, key)? {
        JsonValue::Array(arr) => Some(arr.as_slice()),
        _ => None,
    }
}

fn find_u32_or_str(fields: &[(String, JsonValue)], key: &str) -> Option<u32> {
    match find_field(fields, key)? {
        JsonValue::Number(s) | JsonValue::String(s) => s.parse::<u32>().ok(),
        _ => None,
    }
}

fn find_i32(fields: &[(String, JsonValue)], key: &str) -> Option<i32> {
    match find_field(fields, key)? {
        JsonValue::Number(s) | JsonValue::String(s) => s.parse::<i32>().ok(),
        _ => None,
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    const fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    const fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, TgCallsError> {
        if depth > MAX_JSON_DEPTH {
            return Err(TgCallsError::InvalidJson("nesting too deep".to_owned()));
        }
        self.skip_ws();
        match self.peek() {
            Some(b'"') => self.parse_string().map(JsonValue::String),
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b't') => self.expect_literal(b"true", JsonValue::Bool(true)),
            Some(b'f') => self.expect_literal(b"false", JsonValue::Bool(false)),
            Some(b'n') => self.expect_literal(b"null", JsonValue::Null),
            Some(b'-' | b'0'..=b'9') => self.parse_number().map(JsonValue::Number),
            Some(_) => Err(TgCallsError::InvalidJson("unexpected token".to_owned())),
            None => Err(TgCallsError::InvalidJson("unexpected EOF".to_owned())),
        }
    }

    fn expect_literal(&mut self, lit: &[u8], val: JsonValue) -> Result<JsonValue, TgCallsError> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(TgCallsError::InvalidJson("invalid literal".to_owned()))
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, TgCallsError> {
        self.pos += 1;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(fields));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(TgCallsError::InvalidJson("expected object key".to_owned()));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(TgCallsError::InvalidJson("expected ':'".to_owned()));
            }
            self.pos += 1;
            let value = self.parse_value(depth)?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(fields));
                }
                _ => return Err(TgCallsError::InvalidJson("expected ',' or '}'".to_owned())),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, TgCallsError> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            let value = self.parse_value(depth)?;
            items.push(value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(TgCallsError::InvalidJson("expected ',' or ']'".to_owned())),
            }
        }
    }

    fn parse_number(&mut self) -> Result<String, TgCallsError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(TgCallsError::InvalidJson("invalid number".to_owned())),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == frac_start {
                return Err(TgCallsError::InvalidJson("invalid fraction".to_owned()));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(TgCallsError::InvalidJson("invalid exponent".to_owned()));
            }
        }
        let s = core::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| TgCallsError::InvalidJson("invalid number bytes".to_owned()))?;
        Ok(s.to_owned())
    }

    fn parse_string(&mut self) -> Result<String, TgCallsError> {
        self.pos += 1;
        let mut out = String::new();
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    self.parse_escape(&mut out)?;
                }
                0x00..=0x1F => {
                    return Err(TgCallsError::InvalidJson(
                        "unescaped control character".to_owned(),
                    ));
                }
                _ => {
                    let start = self.pos;
                    while let Some(next) = self.peek() {
                        if next == b'"' || next == b'\\' || next < 0x20 {
                            break;
                        }
                        self.pos += 1;
                    }
                    let chunk = core::str::from_utf8(&self.bytes[start..self.pos])
                        .map_err(|_| TgCallsError::InvalidJson("invalid UTF-8".to_owned()))?;
                    out.push_str(chunk);
                }
            }
        }
        Err(TgCallsError::InvalidJson("unterminated string".to_owned()))
    }

    fn parse_escape(&mut self, out: &mut String) -> Result<(), TgCallsError> {
        let Some(esc) = self.peek() else {
            return Err(TgCallsError::InvalidJson("unterminated escape".to_owned()));
        };
        self.pos += 1;
        match esc {
            b'"' => out.push('"'),
            b'\\' => out.push('\\'),
            b'/' => out.push('/'),
            b'b' => out.push('\x08'),
            b'f' => out.push('\x0C'),
            b'n' => out.push('\n'),
            b'r' => out.push('\r'),
            b't' => out.push('\t'),
            b'u' => {
                let first = self.parse_hex_u16()?;
                if (0xD800..=0xDBFF).contains(&first) {
                    if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                        return Err(TgCallsError::InvalidJson(
                            "missing low surrogate".to_owned(),
                        ));
                    }
                    self.pos += 2;
                    let second = self.parse_hex_u16()?;
                    if !(0xDC00..=0xDFFF).contains(&second) {
                        return Err(TgCallsError::InvalidJson(
                            "invalid low surrogate".to_owned(),
                        ));
                    }
                    let code =
                        0x1_0000 + ((u32::from(first - 0xD800)) << 10) + u32::from(second - 0xDC00);
                    let ch = char::from_u32(code)
                        .ok_or_else(|| TgCallsError::InvalidJson("invalid codepoint".to_owned()))?;
                    out.push(ch);
                } else {
                    let ch = char::from_u32(u32::from(first))
                        .ok_or_else(|| TgCallsError::InvalidJson("invalid codepoint".to_owned()))?;
                    out.push(ch);
                }
            }
            _ => {
                return Err(TgCallsError::InvalidJson(
                    "invalid escape sequence".to_owned(),
                ));
            }
        }
        Ok(())
    }

    fn parse_hex_u16(&mut self) -> Result<u16, TgCallsError> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| TgCallsError::InvalidJson("truncated unicode escape".to_owned()))?;
        self.pos += 4;
        let mut value = 0u16;
        for &b in slice {
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => {
                    return Err(TgCallsError::InvalidJson(
                        "invalid hex in unicode escape".to_owned(),
                    ));
                }
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }
}
