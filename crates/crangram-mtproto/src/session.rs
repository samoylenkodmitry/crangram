//! Monotonic MTProto message IDs, encrypted session state, and RPC framing.

use std::collections::{HashMap, VecDeque};

use crangram_crypto::{AuthKey, Direction, mtproto2_decrypt, mtproto2_encrypt, sha256};
use crangram_tl::{
    API_LAYER, GzipPacked, MAX_NESTING_DEPTH, MsgContainer, RawMessage, RawQuery, RpcResult,
    TlDeserialize, TlFunction, TlSerialize,
    api::functions::{InitConnection, InvokeWithLayer},
    mtproto::{
        functions::{GetFutureSalts, Ping, PingDelayDisconnect},
        types::{
            BadMsgNotification, BadServerSalt, FutureSalts, MsgDetailedInfo, MsgNewDetailedInfo,
            MsgResendReq, MsgsAck, NewSessionCreated, Pong, RpcError,
        },
    },
};
use zeroize::Zeroize;

use crate::{error::MtprotoError, rpc_error::RpcErrorInfo};

const MAX_PENDING_ACKS: usize = 256;
const MAX_PENDING_RESEND: usize = 64;
const MAX_PENDING_RESEND_BYTES: usize = 2 * 1024 * 1024;
const MAX_AUTO_RETRIES: u8 = 3;
const MIN_ENCRYPTED_PACKET_LEN: usize = 24;
const MIN_INNER_HEADER_LEN: usize = 32;
const MIN_MTPROTO2_PADDING: usize = 12;
const MAX_MTPROTO2_PADDING: usize = 1024;
const BAD_MSG_ID_TOO_LOW: i32 = 16;
const BAD_MSG_ID_TOO_HIGH: i32 = 17;
const BAD_MSG_SEQNO_TOO_LOW: i32 = 32;
const BAD_MSG_SEQNO_TOO_HIGH: i32 = 33;
const TWO_POW_32: f64 = 4_294_967_296.0;

/// 64-bit MTProto message identifier encoding server-adjusted Unix time and parity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MsgId(pub i64);

impl MsgId {
    /// Returns the raw signed 64-bit message identifier.
    #[must_use]
    pub const fn as_i64(self) -> i64 {
        self.0
    }
}

/// Strictly monotonic generator of client MTProto message IDs (divisible by 4).
#[derive(Debug, Default, Clone, Copy)]
pub struct MsgIdGenerator {
    last: u64,
}

impl MsgIdGenerator {
    /// Creates a new generator starting from zero.
    #[must_use]
    pub const fn new() -> Self {
        Self { last: 0 }
    }

    /// Generates the next strictly monotonic client [`MsgId`] for `adjusted_unix_secs`.
    pub fn next(&mut self, adjusted_unix_secs: f64) -> MsgId {
        let clamped = if adjusted_unix_secs.is_finite() && adjusted_unix_secs > 0.0 {
            adjusted_unix_secs
        } else {
            0.0
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped is finite and non-negative"
        )]
        let secs = clamped.trunc() as u64;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "fract() is in [0.0, 1.0), scaled by 2^32 fits in u64"
        )]
        let frac = ((clamped.fract() * TWO_POW_32) as u64) & !3u64;
        let candidate = (secs.wrapping_shl(32) | frac) & !3u64;
        let next = if candidate > self.last {
            candidate
        } else {
            self.last.wrapping_add(4) & !3u64
        };
        self.last = next;
        MsgId(next.cast_signed())
    }

    /// Resets monotonicity tracking after a server `msg_id too high` clock adjustment.
    pub const fn reset(&mut self) {
        self.last = 0;
    }
}

/// Device and client metadata passed inside Telegram's `initConnection` wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionConfig {
    /// Telegram API application ID.
    pub api_id: i32,
    /// Human-readable device model string.
    pub device_model: String,
    /// Operating system version string.
    pub system_version: String,
    /// Application version string.
    pub app_version: String,
    /// System BCP-47 language code.
    pub system_lang_code: String,
    /// Telegram localization pack name (may be empty).
    pub lang_pack: String,
    /// Active UI language code.
    pub lang_code: String,
}

/// High-level events produced when decrypting an incoming MTProto packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// Unpacked TL response payload for a prior RPC request.
    RpcResult {
        /// Original caller `msg_id` of the request.
        req_msg_id: i64,
        /// Raw boxed TL return value bytes.
        body: Vec<u8>,
    },
    /// Decoded `rpc_error` returned for a prior RPC request.
    RpcError {
        /// Original caller `msg_id` of the request.
        req_msg_id: i64,
        /// Parsed error code and message.
        error: RpcErrorInfo,
    },
    /// Unsolicited server update constructor bytes (`Updates` / `Update`).
    Update(Vec<u8>),
    /// Active server salt changed via `bad_server_salt` or `future_salts`.
    SaltUpdated(i64),
    /// Server confirmed creation of a new MTProto session.
    NewSession {
        /// First message ID observed by the server in the new session.
        first_msg_id: i64,
        /// Initial server salt assigned to the new session.
        server_salt: i64,
    },
    /// Server `pong` response matching a prior `ping` or `ping_delay_disconnect`.
    Pong {
        /// Message ID of the ping being answered.
        msg_id: i64,
        /// Client-supplied ping identifier.
        ping_id: i64,
    },
    /// Server requested retransmission of the given message IDs.
    NeedResend(Vec<i64>),
    /// Server rejected a sent message; `resend_msg` contains a ready-to-send retry packet if prepared.
    BadMsg {
        /// Original caller `msg_id` of the rejected message.
        bad_msg_id: i64,
        /// MTProto `bad_msg_notification` or `bad_server_salt` error code.
        error_code: i32,
        /// Newly encrypted MTProto packet prepared for automatic resend, when applicable.
        resend_msg: Option<Vec<u8>>,
    },
    /// Authorization key or session was invalidated and must be replaced or re-authorized.
    AuthKeyInvalid,
}

struct PendingRequest {
    origin_msg_id: i64,
    raw_query: Vec<u8>,
    body: Vec<u8>,
    padding_seed: [u8; 32],
    retry_count: u8,
}

impl Drop for PendingRequest {
    fn drop(&mut self) {
        self.raw_query.zeroize();
        self.body.zeroize();
        self.padding_seed.zeroize();
    }
}

/// Sans-I/O encrypted MTProto 2.0 session with bounded ack and automatic retry queues.
pub struct MtprotoSession {
    auth_key: AuthKey,
    session_id: i64,
    server_salt: i64,
    time_offset_secs: f64,
    msg_ids: MsgIdGenerator,
    content_related_sent: i32,
    initialized: bool,
    init_config: Option<ConnectionConfig>,
    pending_acks: VecDeque<i64>,
    pending_sent: HashMap<i64, PendingRequest>,
    pending_order: VecDeque<i64>,
    pending_bytes: usize,
}

impl MtprotoSession {
    /// Creates a new encrypted MTProto 2.0 session for an established [`AuthKey`].
    #[must_use]
    pub fn new(
        auth_key: AuthKey,
        session_id: i64,
        server_salt: i64,
        time_offset_secs: f64,
    ) -> Self {
        Self {
            auth_key,
            session_id,
            server_salt,
            time_offset_secs,
            msg_ids: MsgIdGenerator::new(),
            content_related_sent: 0,
            initialized: false,
            init_config: None,
            pending_acks: VecDeque::new(),
            pending_sent: HashMap::new(),
            pending_order: VecDeque::new(),
            pending_bytes: 0,
        }
    }

    /// Encrypts a pre-serialized TL RPC query and tracks it for automatic salt/time retries.
    pub fn queue_rpc_raw(
        &mut self,
        query: &[u8],
        now_unix_secs: f64,
        padding_entropy: &[u8],
    ) -> Result<(i64, Vec<u8>), MtprotoError> {
        self.queue_rpc_inner(query, query, now_unix_secs, padding_entropy)
    }

    /// Wraps `query` in `invokeWithLayer(API_LAYER, initConnection(..., query))` and encrypts it.
    pub fn queue_rpc_init(
        &mut self,
        config: &ConnectionConfig,
        query: &[u8],
        now_unix_secs: f64,
        padding_entropy: &[u8],
    ) -> Result<(i64, Vec<u8>), MtprotoError> {
        self.init_config = Some(config.clone());
        let encoded = wrap_with_init(config, query);
        self.queue_rpc_inner(query, &encoded, now_unix_secs, padding_entropy)
    }

    fn queue_rpc_inner(
        &mut self,
        raw_query: &[u8],
        wire_body: &[u8],
        now_unix_secs: f64,
        padding_entropy: &[u8],
    ) -> Result<(i64, Vec<u8>), MtprotoError> {
        let msg_id = self
            .msg_ids
            .next(now_unix_secs + self.time_offset_secs)
            .as_i64();
        let seqno = self.next_content_seqno();
        let packet = self.encrypt_message(msg_id, seqno, wire_body, padding_entropy)?;
        self.track_pending(
            PendingRequest {
                origin_msg_id: msg_id,
                raw_query: raw_query.to_vec(),
                body: wire_body.to_vec(),
                padding_seed: sha256(padding_entropy),
                retry_count: 0,
            },
            msg_id,
        );
        Ok((msg_id, packet))
    }

    /// Serializes a typed [`TlFunction`] and queues it as an encrypted RPC request.
    pub fn queue_rpc<F: TlFunction>(
        &mut self,
        func: &F,
        now_unix_secs: f64,
        padding_entropy: &[u8],
    ) -> Result<(i64, Vec<u8>), MtprotoError> {
        let encoded = func.to_bytes();
        self.queue_rpc_raw(&encoded, now_unix_secs, padding_entropy)
    }

    /// Builds an encrypted `ping` or `ping_delay_disconnect` (when `disconnect_delay_secs > 0`).
    pub fn build_ping(
        &mut self,
        ping_id: i64,
        disconnect_delay_secs: i32,
        now_unix_secs: f64,
        padding_entropy: &[u8],
    ) -> Result<(i64, Vec<u8>), MtprotoError> {
        let body = if disconnect_delay_secs > 0 {
            PingDelayDisconnect {
                ping_id,
                disconnect_delay: disconnect_delay_secs,
            }
            .to_bytes()
        } else {
            Ping { ping_id }.to_bytes()
        };
        let msg_id = self
            .msg_ids
            .next(now_unix_secs + self.time_offset_secs)
            .as_i64();
        let seqno = self.service_seqno();
        let packet = self.encrypt_message(msg_id, seqno, &body, padding_entropy)?;
        Ok((msg_id, packet))
    }

    /// Returns whether the next acknowledgement deadline needs a wake-up.
    #[must_use]
    pub fn has_pending_acks(&self) -> bool {
        !self.pending_acks.is_empty()
    }

    /// Flushes all pending content-related server message IDs into an encrypted `msgs_ack` packet.
    pub fn build_acks(
        &mut self,
        now_unix_secs: f64,
        padding_entropy: &[u8],
    ) -> Result<Option<Vec<u8>>, MtprotoError> {
        if self.pending_acks.is_empty() {
            return Ok(None);
        }
        let mut msg_ids = Vec::with_capacity(self.pending_acks.len());
        while let Some(id) = self.pending_acks.pop_front() {
            msg_ids.push(id);
        }
        let body = MsgsAck {
            msg_ids: msg_ids.clone(),
        }
        .to_bytes();
        let msg_id = self
            .msg_ids
            .next(now_unix_secs + self.time_offset_secs)
            .as_i64();
        let seqno = self.service_seqno();
        match self.encrypt_message(msg_id, seqno, &body, padding_entropy) {
            Ok(packet) => Ok(Some(packet)),
            Err(err) => {
                // Restore acks so a transient padding error never drops server acknowledgments.
                for id in msg_ids.into_iter().rev() {
                    self.pending_acks.push_front(id);
                }
                Err(err)
            }
        }
    }

    /// Builds an encrypted `get_future_salts` request for `num` future salts.
    pub fn build_get_future_salts(
        &mut self,
        num: i32,
        now_unix_secs: f64,
        padding_entropy: &[u8],
    ) -> Result<(i64, Vec<u8>), MtprotoError> {
        let body = GetFutureSalts { num }.to_bytes();
        let msg_id = self
            .msg_ids
            .next(now_unix_secs + self.time_offset_secs)
            .as_i64();
        let seqno = self.service_seqno();
        let packet = self.encrypt_message(msg_id, seqno, &body, padding_entropy)?;
        Ok((msg_id, packet))
    }

    /// Packs pre-framed `(msg_id, seqno, body)` tuples into an encrypted `msg_container`.
    pub fn build_container(
        &mut self,
        messages: Vec<(i64, i32, Vec<u8>)>,
        now_unix_secs: f64,
        padding_entropy: &[u8],
    ) -> Result<Vec<u8>, MtprotoError> {
        let container = MsgContainer {
            messages: messages
                .into_iter()
                .map(|(msg_id, seqno, body)| RawMessage::new(msg_id, seqno, body))
                .collect(),
        };
        let body = container.to_bytes();
        let msg_id = self
            .msg_ids
            .next(now_unix_secs + self.time_offset_secs)
            .as_i64();
        let seqno = self.service_seqno();
        self.encrypt_message(msg_id, seqno, &body, padding_entropy)
    }

    /// Verifies, decrypts, unpacks, and dispatches an incoming MTProto 2.0 packet.
    pub fn receive_packet(
        &mut self,
        packet: &[u8],
        now_unix_secs: f64,
    ) -> Result<Vec<SessionEvent>, MtprotoError> {
        if packet.len() == 4 {
            let code = i32::from_le_bytes([packet[0], packet[1], packet[2], packet[3]]);
            if code < 0 {
                return Err(MtprotoError::Transport(format!(
                    "transport error code {code}"
                )));
            }
        }
        if packet.len() < MIN_ENCRYPTED_PACKET_LEN {
            return Err(MtprotoError::Protocol(
                "encrypted packet too short".to_owned(),
            ));
        }

        let auth_key_id = i64::from_le_bytes(
            packet[..8]
                .try_into()
                .map_err(|_| MtprotoError::Protocol("truncated auth_key_id".to_owned()))?,
        );
        if auth_key_id != self.auth_key.id() {
            return Err(MtprotoError::Protocol("auth_key_id mismatch".to_owned()));
        }

        let msg_key: [u8; 16] = packet[8..24]
            .try_into()
            .map_err(|_| MtprotoError::Protocol("truncated msg_key".to_owned()))?;
        let raw_ct = &packet[24..];
        // Strip 0..=15 trailing bytes appended by PaddedIntermediate / Obfuscated2 transport.
        let ct_len = raw_ct.len() & !15;
        if ct_len == 0 {
            return Err(MtprotoError::Protocol(
                "empty encrypted ciphertext".to_owned(),
            ));
        }

        let mut plaintext = mtproto2_decrypt(
            self.auth_key.as_bytes(),
            Direction::ServerToClient,
            &msg_key,
            &raw_ct[..ct_len],
        )?;
        let result = self.decode_plaintext(&plaintext, now_unix_secs);
        plaintext.zeroize();
        result
    }

    /// Returns the active `(server_salt, time_offset_secs)` pair.
    #[must_use]
    pub const fn salt_and_offset(&self) -> (i64, f64) {
        (self.server_salt, self.time_offset_secs)
    }

    /// Borrows the session's authorization key.
    #[must_use]
    pub const fn auth_key(&self) -> &AuthKey {
        &self.auth_key
    }

    /// Returns the 64-bit MTProto session identifier.
    #[must_use]
    pub const fn session_id(&self) -> i64 {
        self.session_id
    }

    /// Marks the session as having completed `invokeWithLayer(initConnection(...))`.
    pub const fn mark_initialized(&mut self) {
        self.initialized = true;
    }

    /// Returns `true` after [`Self::mark_initialized`] has been called.
    #[must_use]
    pub const fn is_initialized(&self) -> bool {
        self.initialized
    }

    fn decode_plaintext(
        &mut self,
        plaintext: &[u8],
        now_unix_secs: f64,
    ) -> Result<Vec<SessionEvent>, MtprotoError> {
        if plaintext.len() < MIN_INNER_HEADER_LEN {
            return Err(MtprotoError::Protocol(
                "decrypted header too short".to_owned(),
            ));
        }
        let session_id = i64::from_le_bytes(
            plaintext[8..16]
                .try_into()
                .map_err(|_| MtprotoError::Protocol("invalid session_id slice".to_owned()))?,
        );
        if session_id != self.session_id {
            return Err(MtprotoError::Protocol("session_id mismatch".to_owned()));
        }
        let msg_id = i64::from_le_bytes(
            plaintext[16..24]
                .try_into()
                .map_err(|_| MtprotoError::Protocol("invalid msg_id slice".to_owned()))?,
        );
        if msg_id & 1 == 0 {
            return Err(MtprotoError::Protocol(
                "server msg_id must be odd".to_owned(),
            ));
        }
        let seqno = i32::from_le_bytes(
            plaintext[24..28]
                .try_into()
                .map_err(|_| MtprotoError::Protocol("invalid seqno slice".to_owned()))?,
        );
        let msg_len =
            usize::try_from(i32::from_le_bytes(plaintext[28..32].try_into().map_err(
                |_| MtprotoError::Protocol("invalid msg_len slice".to_owned()),
            )?))
            .map_err(|_| MtprotoError::Protocol("negative inner message length".to_owned()))?;
        if msg_len % 4 != 0 {
            return Err(MtprotoError::Protocol(
                "inner message length is not 4-byte aligned".to_owned(),
            ));
        }
        let end = MIN_INNER_HEADER_LEN
            .checked_add(msg_len)
            .filter(|&e| e <= plaintext.len())
            .ok_or_else(|| {
                MtprotoError::Protocol("inner message length exceeds plaintext".to_owned())
            })?;
        let pad_len = plaintext.len() - end;
        if !(MIN_MTPROTO2_PADDING..=MAX_MTPROTO2_PADDING).contains(&pad_len) {
            return Err(MtprotoError::Protocol(format!(
                "invalid MTProto 2.0 padding length {pad_len}"
            )));
        }

        let mut events = Vec::new();
        self.record_ack_if_content_related(msg_id, seqno);
        self.dispatch_message(
            msg_id,
            &plaintext[MIN_INNER_HEADER_LEN..end],
            now_unix_secs,
            0,
            &mut events,
        )?;
        Ok(events)
    }

    fn dispatch_message(
        &mut self,
        server_msg_id: i64,
        body: &[u8],
        now_unix_secs: f64,
        depth: usize,
        events: &mut Vec<SessionEvent>,
    ) -> Result<(), MtprotoError> {
        if depth >= MAX_NESTING_DEPTH {
            return Err(MtprotoError::Protocol(
                "message nesting limit exceeded".to_owned(),
            ));
        }
        if body.len() < 4 {
            return Err(MtprotoError::Protocol(
                "message body shorter than constructor ID".to_owned(),
            ));
        }
        let ctor = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
        match ctor {
            GzipPacked::CONSTRUCTOR_ID => {
                let unpacked = GzipPacked::from_bytes(body)?.decompress()?;
                self.dispatch_message(server_msg_id, &unpacked, now_unix_secs, depth + 1, events)
            }
            MsgContainer::CONSTRUCTOR_ID => {
                let container = MsgContainer::from_bytes(body)?;
                for msg in container.messages {
                    self.record_ack_if_content_related(msg.msg_id, msg.seqno);
                    self.dispatch_message(msg.msg_id, &msg.body, now_unix_secs, depth + 1, events)?;
                }
                Ok(())
            }
            RpcResult::CONSTRUCTOR_ID => {
                self.handle_rpc_result(body, now_unix_secs, events)?;
                Ok(())
            }
            BadServerSalt::CONSTRUCTOR_ID => {
                let bad = BadServerSalt::from_bytes(body)?;
                self.server_salt = bad.new_server_salt;
                events.push(SessionEvent::SaltUpdated(bad.new_server_salt));
                let (origin_id, resend_msg) = self.prepare_resend(bad.bad_msg_id, now_unix_secs);
                events.push(SessionEvent::BadMsg {
                    bad_msg_id: origin_id,
                    error_code: bad.error_code,
                    resend_msg,
                });
                Ok(())
            }
            BadMsgNotification::CONSTRUCTOR_ID => {
                let bad = BadMsgNotification::from_bytes(body)?;
                let (origin_id, resend_msg) =
                    self.handle_bad_msg(server_msg_id, &bad, now_unix_secs);
                events.push(SessionEvent::BadMsg {
                    bad_msg_id: origin_id,
                    error_code: bad.error_code,
                    resend_msg,
                });
                Ok(())
            }
            NewSessionCreated::CONSTRUCTOR_ID => {
                let created = NewSessionCreated::from_bytes(body)?;
                self.server_salt = created.server_salt;
                events.push(SessionEvent::NewSession {
                    first_msg_id: created.first_msg_id,
                    server_salt: created.server_salt,
                });
                Ok(())
            }
            FutureSalts::CONSTRUCTOR_ID => {
                let future = FutureSalts::from_bytes(body)?;
                self.take_pending(future.req_msg_id);
                if let Some(salt) = future
                    .salts
                    .iter()
                    .find(|s| s.valid_since <= future.now && future.now < s.valid_until)
                    .or_else(|| future.salts.first())
                {
                    self.server_salt = salt.salt;
                    events.push(SessionEvent::SaltUpdated(salt.salt));
                }
                Ok(())
            }
            Pong::CONSTRUCTOR_ID => {
                let pong = Pong::from_bytes(body)?;
                events.push(SessionEvent::Pong {
                    msg_id: pong.msg_id,
                    ping_id: pong.ping_id,
                });
                Ok(())
            }
            MsgsAck::CONSTRUCTOR_ID => {
                let _ack = MsgsAck::from_bytes(body)?;
                Ok(())
            }
            MsgDetailedInfo::CONSTRUCTOR_ID => {
                let _info = MsgDetailedInfo::from_bytes(body)?;
                Ok(())
            }
            MsgNewDetailedInfo::CONSTRUCTOR_ID => {
                let _info = MsgNewDetailedInfo::from_bytes(body)?;
                Ok(())
            }
            MsgResendReq::CONSTRUCTOR_ID => {
                let req = MsgResendReq::from_bytes(body)?;
                let mut unresolved = Vec::new();
                for msg_id in req.msg_ids {
                    let (origin_id, resend_msg) = self.prepare_resend(msg_id, now_unix_secs);
                    if let Some(pkt) = resend_msg {
                        events.push(SessionEvent::BadMsg {
                            bad_msg_id: origin_id,
                            error_code: 0,
                            resend_msg: Some(pkt),
                        });
                    } else {
                        unresolved.push(msg_id);
                    }
                }
                if !unresolved.is_empty() {
                    events.push(SessionEvent::NeedResend(unresolved));
                }
                Ok(())
            }
            _ => {
                events.push(SessionEvent::Update(body.to_vec()));
                Ok(())
            }
        }
    }

    fn handle_rpc_result(
        &mut self,
        body: &[u8],
        now_unix_secs: f64,
        events: &mut Vec<SessionEvent>,
    ) -> Result<(), MtprotoError> {
        let rpc = RpcResult::from_bytes(body)?;
        let pending_entry = self.take_pending(rpc.req_msg_id);
        let origin_id = pending_entry
            .as_ref()
            .map_or(rpc.req_msg_id, |entry| entry.origin_msg_id);
        let unpacked = unwrap_gzip_layers(rpc.result)?;
        if unpacked.len() >= 4
            && u32::from_le_bytes([unpacked[0], unpacked[1], unpacked[2], unpacked[3]])
                == RpcError::CONSTRUCTOR_ID
        {
            let err = RpcError::from_bytes(&unpacked)?;
            let info = RpcErrorInfo {
                code: err.error_code,
                message: err.error_message,
            };
            if info.code == 400 && info.message == "CONNECTION_NOT_INITED" {
                self.initialized = false;
                if let Some(mut entry) = pending_entry
                    && entry.retry_count < MAX_AUTO_RETRIES
                    && let Some(config) = self.init_config.as_ref()
                {
                    entry.body = wrap_with_init(config, &entry.raw_query);
                    if let Some(packet) = self.resend_entry(entry, now_unix_secs) {
                        events.push(SessionEvent::BadMsg {
                            bad_msg_id: origin_id,
                            error_code: 400,
                            resend_msg: Some(packet),
                        });
                        return Ok(());
                    }
                }
            } else {
                self.initialized = true;
            }
            let invalid = info.is_auth_key_invalid();
            events.push(SessionEvent::RpcError {
                req_msg_id: origin_id,
                error: info,
            });
            if invalid {
                events.push(SessionEvent::AuthKeyInvalid);
            }
        } else {
            self.initialized = true;
            events.push(SessionEvent::RpcResult {
                req_msg_id: origin_id,
                body: unpacked,
            });
        }
        Ok(())
    }

    fn handle_bad_msg(
        &mut self,
        server_msg_id: i64,
        bad: &BadMsgNotification,
        now_unix_secs: f64,
    ) -> (i64, Option<Vec<u8>>) {
        match bad.error_code {
            BAD_MSG_ID_TOO_LOW | BAD_MSG_ID_TOO_HIGH => {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "Unix seconds fit accurately inside f64 mantissa"
                )]
                let server_secs = (server_msg_id.cast_unsigned() >> 32) as f64;
                self.time_offset_secs = server_secs - now_unix_secs;
                if bad.error_code == BAD_MSG_ID_TOO_HIGH {
                    self.msg_ids.reset();
                }
                self.prepare_resend(bad.bad_msg_id, now_unix_secs)
            }
            BAD_MSG_SEQNO_TOO_LOW => {
                let half = bad.bad_msg_seqno.saturating_div(2).max(0);
                self.content_related_sent = self.content_related_sent.max(half).saturating_add(16);
                self.prepare_resend(bad.bad_msg_id, now_unix_secs)
            }
            BAD_MSG_SEQNO_TOO_HIGH => {
                let half = bad.bad_msg_seqno.saturating_div(2).max(0);
                self.content_related_sent = half.saturating_sub(1);
                self.prepare_resend(bad.bad_msg_id, now_unix_secs)
            }
            _ => {
                let origin_id = self
                    .take_pending(bad.bad_msg_id)
                    .map_or(bad.bad_msg_id, |entry| entry.origin_msg_id);
                (origin_id, None)
            }
        }
    }

    fn prepare_resend(&mut self, bad_msg_id: i64, now_unix_secs: f64) -> (i64, Option<Vec<u8>>) {
        let Some(entry) = self.take_pending(bad_msg_id) else {
            return (bad_msg_id, None);
        };
        let origin_id = entry.origin_msg_id;
        if entry.retry_count >= MAX_AUTO_RETRIES {
            return (origin_id, None);
        }
        let packet = self.resend_entry(entry, now_unix_secs);
        (origin_id, packet)
    }

    fn resend_entry(&mut self, mut entry: PendingRequest, now_unix_secs: f64) -> Option<Vec<u8>> {
        entry.retry_count += 1;
        let new_msg_id = self
            .msg_ids
            .next(now_unix_secs + self.time_offset_secs)
            .as_i64();
        let seqno = self.next_content_seqno();
        let mut seed_input = [0u8; 41];
        seed_input[..32].copy_from_slice(&entry.padding_seed);
        seed_input[32..40].copy_from_slice(&new_msg_id.to_le_bytes());
        seed_input[40] = entry.retry_count;
        let mut padding = sha256(&seed_input);
        seed_input.zeroize();

        let packet = self
            .encrypt_message(new_msg_id, seqno, &entry.body, &padding)
            .ok();
        padding.zeroize();
        if packet.is_some() {
            self.track_pending(entry, new_msg_id);
        }
        packet
    }

    fn encrypt_message(
        &self,
        msg_id: i64,
        seqno: i32,
        body: &[u8],
        padding_entropy: &[u8],
    ) -> Result<Vec<u8>, MtprotoError> {
        let body_len = i32::try_from(body.len()).map_err(|_| {
            MtprotoError::Protocol("outgoing message exceeds i32 length".to_owned())
        })?;
        let mut inner = Vec::with_capacity(MIN_INNER_HEADER_LEN + body.len());
        inner.extend_from_slice(&self.server_salt.to_le_bytes());
        inner.extend_from_slice(&self.session_id.to_le_bytes());
        inner.extend_from_slice(&msg_id.to_le_bytes());
        inner.extend_from_slice(&seqno.to_le_bytes());
        inner.extend_from_slice(&body_len.to_le_bytes());
        inner.extend_from_slice(body);

        let encrypted = mtproto2_encrypt(
            self.auth_key.as_bytes(),
            Direction::ClientToServer,
            &inner,
            padding_entropy,
        );
        inner.zeroize();
        let (msg_key, ciphertext) = encrypted?;

        let mut packet = Vec::with_capacity(MIN_ENCRYPTED_PACKET_LEN + ciphertext.len());
        packet.extend_from_slice(&self.auth_key.id().to_le_bytes());
        packet.extend_from_slice(&msg_key);
        packet.extend_from_slice(&ciphertext);
        Ok(packet)
    }

    fn next_content_seqno(&mut self) -> i32 {
        let seqno = self
            .content_related_sent
            .saturating_mul(2)
            .saturating_add(1);
        self.content_related_sent = self.content_related_sent.saturating_add(1);
        seqno
    }

    const fn service_seqno(&self) -> i32 {
        self.content_related_sent.saturating_mul(2)
    }

    fn record_ack_if_content_related(&mut self, msg_id: i64, seqno: i32) {
        if seqno & 1 == 0 {
            return;
        }
        if self.pending_acks.len() >= MAX_PENDING_ACKS {
            let _ = self.pending_acks.pop_front();
        }
        self.pending_acks.push_back(msg_id);
    }

    fn track_pending(&mut self, entry: PendingRequest, msg_id: i64) {
        if entry.body.len() > MAX_PENDING_RESEND_BYTES {
            return;
        }
        while self.pending_sent.len() >= MAX_PENDING_RESEND
            || self.pending_bytes.saturating_add(entry.body.len()) > MAX_PENDING_RESEND_BYTES
        {
            let Some(oldest) = self.pending_order.pop_front() else {
                break;
            };
            if let Some(removed) = self.pending_sent.remove(&oldest) {
                self.pending_bytes = self.pending_bytes.saturating_sub(removed.body.len());
            }
        }
        self.pending_bytes = self.pending_bytes.saturating_add(entry.body.len());
        self.pending_order.push_back(msg_id);
        self.pending_sent.insert(msg_id, entry);
    }

    fn take_pending(&mut self, msg_id: i64) -> Option<PendingRequest> {
        let entry = self.pending_sent.remove(&msg_id)?;
        self.pending_bytes = self.pending_bytes.saturating_sub(entry.body.len());
        if let Some(pos) = self.pending_order.iter().position(|&id| id == msg_id) {
            self.pending_order.remove(pos);
        }
        Some(entry)
    }
}

fn wrap_with_init(config: &ConnectionConfig, query: &[u8]) -> Vec<u8> {
    InvokeWithLayer {
        layer: API_LAYER,
        query: InitConnection {
            api_id: config.api_id,
            device_model: config.device_model.clone(),
            system_version: config.system_version.clone(),
            app_version: config.app_version.clone(),
            system_lang_code: config.system_lang_code.clone(),
            lang_pack: config.lang_pack.clone(),
            lang_code: config.lang_code.clone(),
            proxy: None,
            params: None,
            query: RawQuery(query.to_vec()),
        },
    }
    .to_bytes()
}

fn unwrap_gzip_layers(mut payload: Vec<u8>) -> Result<Vec<u8>, MtprotoError> {
    for _ in 0..MAX_NESTING_DEPTH {
        if payload.len() >= 4
            && u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]])
                == GzipPacked::CONSTRUCTOR_ID
        {
            payload = GzipPacked::from_bytes(&payload)?.decompress()?;
        } else {
            return Ok(payload);
        }
    }
    Err(MtprotoError::Protocol(
        "gzip nesting limit exceeded".to_owned(),
    ))
}
