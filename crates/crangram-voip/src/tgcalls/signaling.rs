use core::fmt;

use crangram_crypto::{Aes256Ctr, constant_time_eq};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::tgcalls::TgCallsError;

const MSG_KEY_LEN: usize = 16;
const SEQ_LEN: usize = 4;
const SEQ_MASK: u32 = 0x3FFF_FFFF;
const REPLAY_RING_LEN: usize = 64;
const MAX_JSON_DEPTH: usize = 32;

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

/// RTP payload type negotiation entry inside [`MediaContent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadType {
    /// Numeric RTP payload type ID (for example `111` for Opus).
    pub id: u8,
    /// Encoding name (for example `"opus"`).
    pub name: String,
    /// RTP clock rate in Hz (for example `48_000`).
    pub clockrate: u32,
    /// Channel count advertised in SDP (for example `2` for Opus).
    pub channels: u32,
    /// RTCP feedback mechanisms advertised for this payload type.
    pub feedback_types: Vec<String>,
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

/// Audio media description carried inside [`InitialSetup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaContent {
    /// Primary RTP synchronization source identifier.
    pub ssrc: u32,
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
    /// Local DTLS certificate fingerprints and setup roles.
    pub fingerprints: Vec<DtlsFingerprint>,
    /// Optional audio media parameters.
    pub audio: Option<MediaContent>,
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
    /// Screencast state (`"inactive"` or `"active"`).
    pub screencast_state: String,
    /// Whether the sender reports low battery state.
    pub is_battery_low: bool,
}

/// Decoded `tgcalls/v2` signaling JSON message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignalingMessage {
    /// Initial ICE credentials, DTLS fingerprint, and optional audio parameters.
    InitialSetup(InitialSetup),
    /// Trickled ICE candidate `sdpString` entries.
    Candidates(Vec<String>),
    /// Sender mute, video, rotation, screencast, and battery state update.
    MediaState(MediaState),
    /// Forward-compatible variant for unrecognized `@type` signaling messages.
    Unknown,
}

/// `tgcalls/v2` `EncryptedConnection(Type::Signaling)` AES-256-CTR cipher with replay protection.
pub struct SignalingCrypto {
    call_key: Zeroizing<[u8; 256]>,
    direction: CallDirection,
    next_seq: u32,
    seen_seqs: [u32; REPLAY_RING_LEN],
    seen_count: usize,
    seen_write_idx: usize,
}

impl fmt::Debug for SignalingCrypto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignalingCrypto")
            .field("direction", &self.direction)
            .field("next_seq", &self.next_seq)
            .field("seen_count", &self.seen_count)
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
            next_seq: 1,
            seen_seqs: [0; REPLAY_RING_LEN],
            seen_count: 0,
            seen_write_idx: 0,
        }
    }

    /// Encrypts a UTF-8 JSON signaling payload without length prefix or padding.
    pub fn encrypt(&mut self, json_utf8: &[u8]) -> Vec<u8> {
        let seq = self.alloc_seq();
        let x = self.encrypt_offset();
        let mut plaintext = Zeroizing::new(Vec::with_capacity(SEQ_LEN + json_utf8.len()));
        plaintext.extend_from_slice(&seq.to_be_bytes());
        plaintext.extend_from_slice(json_utf8);

        let msg_key = signaling_msg_key(&self.call_key, &plaintext, x);
        let (mut aes_key, mut aes_iv) = derive_signaling_aes(&self.call_key, &msg_key, x);
        let mut ctr = Aes256Ctr::new(&aes_key, &aes_iv);
        ctr.apply_keystream(&mut plaintext);
        aes_key.zeroize();
        aes_iv.zeroize();

        let mut wire = Vec::with_capacity(MSG_KEY_LEN + plaintext.len());
        wire.extend_from_slice(&msg_key);
        wire.extend_from_slice(&plaintext);
        wire
    }

    /// Decrypts, authenticates, and replay-checks a `tgcalls/v2` signaling datagram.
    ///
    /// Returns `(seq_masked_30bit, json_utf8_bytes)` on success.
    pub fn decrypt(&mut self, wire: &[u8]) -> Result<(u32, Vec<u8>), TgCallsError> {
        if wire.len() < MSG_KEY_LEN + SEQ_LEN {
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

        let seq_bytes: [u8; SEQ_LEN] = plaintext[..SEQ_LEN]
            .try_into()
            .map_err(|_| TgCallsError::SignalingTooShort)?;
        let seq = u32::from_be_bytes(seq_bytes) & SEQ_MASK;
        if self.seen_seqs[..self.seen_count].contains(&seq) {
            return Err(TgCallsError::ReplayedSignalingPacket(seq));
        }
        self.seen_seqs[self.seen_write_idx] = seq;
        self.seen_write_idx = (self.seen_write_idx + 1) % REPLAY_RING_LEN;
        if self.seen_count < REPLAY_RING_LEN {
            self.seen_count += 1;
        }
        Ok((seq, plaintext[SEQ_LEN..].to_vec()))
    }

    fn alloc_seq(&mut self) -> u32 {
        let seq = self.next_seq;
        let next = self.next_seq.wrapping_add(1) & SEQ_MASK;
        self.next_seq = if next == 0 { 1 } else { next };
        seq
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

/// Encodes a [`SignalingMessage`] as compact UTF-8 JSON bytes for `tgcalls/v2`.
#[must_use]
pub fn encode_signaling_message(msg: &SignalingMessage) -> Vec<u8> {
    let mut out = String::with_capacity(256);
    match msg {
        SignalingMessage::InitialSetup(setup) => write_initial_setup(&mut out, setup),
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
    out.push(']');
    if let Some(audio) = &setup.audio {
        out.push_str(r#","audio":"#);
        write_media_content(out, audio);
    }
    out.push('}');
}

fn write_media_content(out: &mut String, audio: &MediaContent) {
    out.push_str(r#"{"ssrc":"#);
    out.push_str(&audio.ssrc.to_string());
    out.push_str(r#","payloadTypes":["#);
    for (idx, pt) in audio.payload_types.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_payload_type(out, pt);
    }
    out.push_str(r#"],"rtpExtensions":["#);
    for (idx, ext) in audio.rtp_extensions.iter().enumerate() {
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
        push_json_string(out, fb);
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
    out.push_str(r#"{"@type":"Candidates","iceCandidates":["#);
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
    out.push_str(r#"{"@type":"MediaState","isMuted":"#);
    out.push_str(if state.is_muted { "true" } else { "false" });
    out.push_str(r#","videoState":"#);
    push_json_string(out, &state.video_state);
    out.push_str(r#","videoRotation":"#);
    out.push_str(&state.video_rotation.to_string());
    out.push_str(r#","screencastState":"#);
    push_json_string(out, &state.screencast_state);
    out.push_str(r#","isBatteryLow":"#);
    out.push_str(if state.is_battery_low {
        "true"
    } else {
        "false"
    });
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
    let audio = match find_field(fields, "audio") {
        Some(JsonValue::Object(audio_obj)) => Some(parse_media_content(audio_obj)?),
        Some(JsonValue::Null) | None => None,
        Some(_) => {
            return Err(TgCallsError::InvalidJson(
                "InitialSetup audio must be an object".to_owned(),
            ));
        }
    };
    Ok(InitialSetup {
        ufrag,
        pwd,
        fingerprints,
        audio,
    })
}

fn parse_media_content(fields: &[(String, JsonValue)]) -> Result<MediaContent, TgCallsError> {
    let ssrc = find_u32_or_str(fields, "ssrc")
        .ok_or_else(|| TgCallsError::InvalidJson("audio missing valid ssrc".to_owned()))?;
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
        ssrc,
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
    let channels = find_u32_or_str(fields, "channels").unwrap_or(1);
    let feedback_types = find_array(fields, "feedbackTypes").map_or_default(|arr| {
        arr.iter()
            .filter_map(|v| match v {
                JsonValue::String(s) => Some(s.clone()),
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
    let arr = find_array(fields, "iceCandidates")
        .ok_or_else(|| TgCallsError::InvalidJson("Candidates missing iceCandidates".to_owned()))?;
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
    let is_muted = find_bool(fields, "isMuted").unwrap_or(false);
    let video_state = find_str(fields, "videoState")
        .unwrap_or("inactive")
        .to_owned();
    let video_rotation = find_i32(fields, "videoRotation").unwrap_or(0);
    let screencast_state = find_str(fields, "screencastState")
        .unwrap_or("inactive")
        .to_owned();
    let is_battery_low = find_bool(fields, "isBatteryLow").unwrap_or(false);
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
