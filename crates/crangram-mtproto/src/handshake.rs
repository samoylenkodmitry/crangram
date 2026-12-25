//! Sans-I/O MTProto 2.0 authorization key exchange state machine.

use crangram_crypto::{
    AuthKey, aes256_ige_decrypt, aes256_ige_encrypt, constant_time_eq, dh_compute_public,
    dh_compute_shared, factorize_pq, find_rsa_key, new_nonce_hash, rsa_pad_encrypt,
    server_dh_temp_key_iv, sha1, sha256, validate_dh_prime, validate_dh_public,
};
use crangram_tl::{
    TlDeserialize, TlReader, TlSerialize,
    mtproto::{
        enums::{ServerDhParams, SetClientDhParamsAnswer},
        functions::{ReqDhParams, ReqPqMulti, SetClientDhParams},
        types::{ClientDhInnerData, PQInnerDataDc, ResPq, ServerDhInnerData},
    },
};
use zeroize::Zeroize;

use crate::{error::MtprotoError, session::MsgIdGenerator};

const UNENCRYPTED_HEADER_LEN: usize = 20;
const MAX_TRANSPORT_PADDING: usize = 512;
const MIN_ENTROPY_BYTES: usize = 32;
const PQ_INNER_PADDED_LEN: usize = 192;
const RSA_PAD_RETRY_BYTES: usize = 256;
const DH_PRIVATE_LEN: usize = 256;
const MAX_DH_KEYGEN_ATTEMPTS: u64 = 16;

/// Output produced upon completing the MTProto authorization key exchange.
pub struct HandshakeResult {
    /// Negotiated 2048-bit authorization key (zeroized on drop).
    pub auth_key: AuthKey,
    /// Initial server salt derived from `new_nonce[0..8] ^ server_nonce[0..8]`.
    pub server_salt: i64,
    /// Offset in seconds to add to local Unix time to match server time.
    pub time_offset_secs: f64,
}

/// Action returned after advancing [`AuthHandshake`].
#[expect(
    clippy::large_enum_variant,
    reason = "public API avoids Box; AuthHandshake emits Complete once per authorization key"
)]
pub enum HandshakeStep {
    /// Transmit this unencrypted MTProto packet to the server.
    Send(Vec<u8>),
    /// Authorization key exchange completed successfully.
    Complete(HandshakeResult),
}

enum HandshakeState {
    Idle,
    AwaitingResPq {
        nonce: [u8; 16],
    },
    AwaitingServerDh {
        nonce: [u8; 16],
        server_nonce: [u8; 16],
        new_nonce: [u8; 32],
    },
    AwaitingDhGen(Box<DhGenContext>),
    Complete,
}

impl HandshakeState {
    fn clear_secrets(&mut self) {
        if let Self::AwaitingServerDh { new_nonce, .. } = self {
            new_nonce.zeroize();
        }
        *self = Self::Idle;
    }
}

/// Sans-I/O state machine driving MTProto 2.0 `req_pq_multi` -> `req_DH_params` -> `set_client_DH_params`.
pub struct AuthHandshake {
    state: HandshakeState,
    msg_ids: MsgIdGenerator,
}

impl AuthHandshake {
    /// Creates an idle authorization key exchange state machine.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: HandshakeState::Idle,
            msg_ids: MsgIdGenerator::new(),
        }
    }

    /// Starts the handshake and returns the unencrypted MTProto envelope for `req_pq_multi`.
    pub fn start(&mut self, entropy_16: &[u8; 16], now_unix_secs: f64) -> Vec<u8> {
        self.state.clear_secrets();
        let nonce = *entropy_16;
        self.state = HandshakeState::AwaitingResPq { nonce };
        let body = ReqPqMulti { nonce }.to_bytes();
        let msg_id = self.msg_ids.next(now_unix_secs).as_i64();
        wrap_unencrypted(&body, msg_id)
    }

    /// Processes an incoming unencrypted MTProto handshake packet and returns the next step.
    ///
    /// `dc_id` is passed into `p_q_inner_data_dc` (positive `1..=5` for production main,
    /// `+10_000` for test, negative for media DCs).
    pub fn handle_packet(
        &mut self,
        packet: &[u8],
        dc_id: i16,
        entropy: &[u8],
        now_unix_secs: f64,
    ) -> Result<HandshakeStep, MtprotoError> {
        let (_server_msg_id, body) = unwrap_unencrypted(packet)?;
        match core::mem::replace(&mut self.state, HandshakeState::Idle) {
            HandshakeState::AwaitingResPq { nonce } => {
                self.handle_res_pq(nonce, body, dc_id, entropy, now_unix_secs)
            }
            HandshakeState::AwaitingServerDh {
                nonce,
                server_nonce,
                new_nonce,
            } => {
                self.handle_server_dh(nonce, server_nonce, new_nonce, body, entropy, now_unix_secs)
            }
            HandshakeState::AwaitingDhGen(ctx) => {
                self.handle_dh_gen(*ctx, body, entropy, now_unix_secs)
            }
            HandshakeState::Idle => Err(MtprotoError::InvalidState("handshake not started")),
            HandshakeState::Complete => {
                self.state = HandshakeState::Complete;
                Err(MtprotoError::InvalidState("handshake already completed"))
            }
        }
    }

    fn handle_res_pq(
        &mut self,
        expected_nonce: [u8; 16],
        body: &[u8],
        dc_id: i16,
        entropy: &[u8],
        now_unix_secs: f64,
    ) -> Result<HandshakeStep, MtprotoError> {
        if dc_id == 0 {
            return Err(MtprotoError::HandshakeFailed("invalid dc_id 0".to_owned()));
        }
        if entropy.len() < MIN_ENTROPY_BYTES {
            return Err(MtprotoError::HandshakeFailed(
                "insufficient entropy for req_DH_params (need at least 32 bytes)".to_owned(),
            ));
        }
        let res_pq = ResPq::from_bytes(body)?;
        if res_pq.nonce != expected_nonce {
            return Err(MtprotoError::HandshakeFailed(
                "resPQ nonce mismatch".to_owned(),
            ));
        }
        let rsa_key = find_rsa_key(&res_pq.server_public_key_fingerprints).ok_or_else(|| {
            MtprotoError::HandshakeFailed("no matching Telegram RSA key".to_owned())
        })?;

        let pq_val = decode_pq_u64(&res_pq.pq)?;
        let (p_val, q_val) = factorize_pq(pq_val)?;
        let p_bytes = encode_minimal_be(p_val);
        let q_bytes = encode_minimal_be(q_val);

        let new_nonce = zeroize::Zeroizing::new({
            let mut buf = [0u8; 32];
            buf.copy_from_slice(&entropy[..32]);
            buf
        });

        let inner = PQInnerDataDc {
            pq: res_pq.pq,
            p: p_bytes.clone(),
            q: q_bytes.clone(),
            nonce: expected_nonce,
            server_nonce: res_pq.server_nonce,
            new_nonce: *new_nonce,
            dc: i32::from(dc_id),
        };
        let mut inner_bytes = inner.to_bytes();
        let pad_len = PQ_INNER_PADDED_LEN
            .checked_sub(inner_bytes.len())
            .ok_or_else(|| {
                MtprotoError::HandshakeFailed("p_q_inner_data_dc too large".to_owned())
            })?;

        let mut rsa_entropy = vec![0u8; pad_len + RSA_PAD_RETRY_BYTES];
        fill_entropy(
            &entropy[32..],
            entropy,
            b"crangram-rsa-pad",
            &mut rsa_entropy,
        );
        let encrypted_res = rsa_pad_encrypt(rsa_key, &inner_bytes, &rsa_entropy);
        inner_bytes.zeroize();
        rsa_entropy.zeroize();
        let encrypted_data = encrypted_res?.to_vec();

        let req = ReqDhParams {
            nonce: expected_nonce,
            server_nonce: res_pq.server_nonce,
            p: p_bytes,
            q: q_bytes,
            public_key_fingerprint: rsa_key.fingerprint,
            encrypted_data,
        };
        self.state = HandshakeState::AwaitingServerDh {
            nonce: expected_nonce,
            server_nonce: res_pq.server_nonce,
            new_nonce: *new_nonce,
        };
        let msg_id = self.msg_ids.next(now_unix_secs).as_i64();
        Ok(HandshakeStep::Send(wrap_unencrypted(
            &req.to_bytes(),
            msg_id,
        )))
    }

    fn handle_server_dh(
        &mut self,
        expected_nonce: [u8; 16],
        expected_server_nonce: [u8; 16],
        mut new_nonce: [u8; 32],
        body: &[u8],
        entropy: &[u8],
        now_unix_secs: f64,
    ) -> Result<HandshakeStep, MtprotoError> {
        if entropy.len() < MIN_ENTROPY_BYTES {
            new_nonce.zeroize();
            return Err(MtprotoError::HandshakeFailed(
                "insufficient entropy for DH exchange (need at least 32 bytes)".to_owned(),
            ));
        }
        let params = ServerDhParams::from_bytes(body)?;
        let ok = match params {
            ServerDhParams::Ok(ok) => ok,
            ServerDhParams::Fail(fail) => {
                new_nonce.zeroize();
                if fail.nonce != expected_nonce || fail.server_nonce != expected_server_nonce {
                    return Err(MtprotoError::HandshakeFailed(
                        "server_DH_params_fail nonce mismatch".to_owned(),
                    ));
                }
                return Err(MtprotoError::HandshakeFailed(
                    "server rejected DH params".to_owned(),
                ));
            }
        };
        if ok.nonce != expected_nonce || ok.server_nonce != expected_server_nonce {
            new_nonce.zeroize();
            return Err(MtprotoError::HandshakeFailed(
                "server_DH_params_ok nonce mismatch".to_owned(),
            ));
        }

        let (tmp_aes_key, tmp_aes_iv) = server_dh_temp_key_iv(&new_nonce, &expected_server_nonce);
        let secrets = ServerDhSecrets {
            new_nonce,
            tmp_aes_key,
            tmp_aes_iv,
        };
        let mut decrypted = aes256_ige_decrypt(
            &secrets.tmp_aes_key,
            &secrets.tmp_aes_iv,
            &ok.encrypted_answer,
        )?;
        let parsed = parse_verified_server_dh(&decrypted);
        decrypted.zeroize();
        let inner = parsed?;
        if inner.nonce != expected_nonce || inner.server_nonce != expected_server_nonce {
            return Err(MtprotoError::HandshakeFailed(
                "server_DH_inner_data nonce mismatch".to_owned(),
            ));
        }
        let g = u32::try_from(inner.g).map_err(|_| {
            MtprotoError::HandshakeFailed("invalid negative DH generator".to_owned())
        })?;
        validate_dh_prime(&inner.dh_prime, g)?;
        validate_dh_public(&inner.g_a, &inner.dh_prime)?;

        let time_offset_secs = f64::from(inner.server_time) - now_unix_secs;
        let dh_input = ClientDhInput {
            nonce: expected_nonce,
            server_nonce: expected_server_nonce,
            tmp_aes_key: &secrets.tmp_aes_key,
            tmp_aes_iv: &secrets.tmp_aes_iv,
            g,
            dh_prime: &inner.dh_prime,
            g_a: &inner.g_a,
            retry_id: 0,
            adjusted_unix_secs: now_unix_secs + time_offset_secs,
        };
        let (auth_key, packet) = self.build_client_dh_packet(&dh_input, entropy)?;
        self.state = HandshakeState::AwaitingDhGen(Box::new(DhGenContext {
            nonce: expected_nonce,
            server_nonce: expected_server_nonce,
            secrets,
            dh_prime: inner.dh_prime,
            g,
            g_a: inner.g_a,
            auth_key,
            time_offset_secs,
        }));
        Ok(HandshakeStep::Send(packet))
    }

    fn handle_dh_gen(
        &mut self,
        ctx: DhGenContext,
        body: &[u8],
        entropy: &[u8],
        now_unix_secs: f64,
    ) -> Result<HandshakeStep, MtprotoError> {
        let answer = SetClientDhParamsAnswer::from_bytes(body)?;
        match answer {
            SetClientDhParamsAnswer::DhGenOk(ok) => {
                if ok.nonce != ctx.nonce || ok.server_nonce != ctx.server_nonce {
                    return Err(MtprotoError::HandshakeFailed(
                        "dh_gen_ok nonce mismatch".to_owned(),
                    ));
                }
                let expected = new_nonce_hash(&ctx.secrets.new_nonce, 1, &ctx.auth_key);
                if !constant_time_eq(&expected, &ok.new_nonce_hash1) {
                    return Err(MtprotoError::HandshakeFailed(
                        "dh_gen_ok new_nonce_hash1 mismatch".to_owned(),
                    ));
                }
                let mut salt_bytes = [0u8; 8];
                for ((out, &n), &s) in salt_bytes
                    .iter_mut()
                    .zip(ctx.secrets.new_nonce[..8].iter())
                    .zip(ctx.server_nonce[..8].iter())
                {
                    *out = n ^ s;
                }
                let server_salt = i64::from_le_bytes(salt_bytes);
                drop(ctx.secrets);
                self.state = HandshakeState::Complete;
                Ok(HandshakeStep::Complete(HandshakeResult {
                    auth_key: ctx.auth_key,
                    server_salt,
                    time_offset_secs: ctx.time_offset_secs,
                }))
            }
            SetClientDhParamsAnswer::DhGenRetry(retry) => {
                if retry.nonce != ctx.nonce || retry.server_nonce != ctx.server_nonce {
                    return Err(MtprotoError::HandshakeFailed(
                        "dh_gen_retry nonce mismatch".to_owned(),
                    ));
                }
                let expected = new_nonce_hash(&ctx.secrets.new_nonce, 2, &ctx.auth_key);
                if !constant_time_eq(&expected, &retry.new_nonce_hash2) {
                    return Err(MtprotoError::HandshakeFailed(
                        "dh_gen_retry new_nonce_hash2 mismatch".to_owned(),
                    ));
                }
                if entropy.len() < MIN_ENTROPY_BYTES {
                    return Err(MtprotoError::HandshakeFailed(
                        "insufficient entropy for dh_gen_retry".to_owned(),
                    ));
                }
                let retry_id = i64::from_le_bytes(ctx.auth_key.aux_hash());
                let dh_input = ClientDhInput {
                    nonce: ctx.nonce,
                    server_nonce: ctx.server_nonce,
                    tmp_aes_key: &ctx.secrets.tmp_aes_key,
                    tmp_aes_iv: &ctx.secrets.tmp_aes_iv,
                    g: ctx.g,
                    dh_prime: &ctx.dh_prime,
                    g_a: &ctx.g_a,
                    retry_id,
                    adjusted_unix_secs: now_unix_secs + ctx.time_offset_secs,
                };
                let (new_key, packet) = self.build_client_dh_packet(&dh_input, entropy)?;
                self.state = HandshakeState::AwaitingDhGen(Box::new(DhGenContext {
                    nonce: ctx.nonce,
                    server_nonce: ctx.server_nonce,
                    secrets: ctx.secrets,
                    dh_prime: ctx.dh_prime,
                    g: ctx.g,
                    g_a: ctx.g_a,
                    auth_key: new_key,
                    time_offset_secs: ctx.time_offset_secs,
                }));
                Ok(HandshakeStep::Send(packet))
            }
            SetClientDhParamsAnswer::DhGenFail(fail) => {
                if fail.nonce != ctx.nonce || fail.server_nonce != ctx.server_nonce {
                    return Err(MtprotoError::HandshakeFailed(
                        "dh_gen_fail nonce mismatch".to_owned(),
                    ));
                }
                let expected = new_nonce_hash(&ctx.secrets.new_nonce, 3, &ctx.auth_key);
                let hash_note = if constant_time_eq(&expected, &fail.new_nonce_hash3) {
                    "server rejected DH key exchange"
                } else {
                    "dh_gen_fail with invalid new_nonce_hash3"
                };
                drop(ctx.secrets);
                Err(MtprotoError::HandshakeFailed(hash_note.to_owned()))
            }
        }
    }

    fn build_client_dh_packet(
        &mut self,
        input: &ClientDhInput<'_>,
        entropy: &[u8],
    ) -> Result<(AuthKey, Vec<u8>), MtprotoError> {
        let mut b = [0u8; DH_PRIVATE_LEN];
        let mut g_b = None;
        for attempt in 0..MAX_DH_KEYGEN_ATTEMPTS {
            if attempt == 0 {
                fill_entropy(entropy, entropy, b"crangram-dh-priv", &mut b);
            } else {
                let mut domain = [0u8; 24];
                domain[..16].copy_from_slice(b"crangram-dh-priv");
                domain[16..].copy_from_slice(&attempt.to_le_bytes());
                fill_entropy(&[], entropy, &domain, &mut b);
            }
            if let Ok(public) = dh_compute_public(input.g, &b, input.dh_prime) {
                g_b = Some(public);
                break;
            }
        }
        let Some(g_b) = g_b else {
            b.zeroize();
            return Err(MtprotoError::HandshakeFailed(
                "failed to derive valid DH public value g_b".to_owned(),
            ));
        };
        let auth_key_res = dh_compute_shared(input.g_a, &b, input.dh_prime);
        b.zeroize();
        let auth_key = auth_key_res?;

        let inner = ClientDhInnerData {
            nonce: input.nonce,
            server_nonce: input.server_nonce,
            retry_id: input.retry_id,
            g_b: g_b.to_vec(),
        };
        let mut inner_bytes = inner.to_bytes();
        let digest = sha1(&inner_bytes);
        let base_len = digest.len() + inner_bytes.len();
        let pad_len = (16 - (base_len % 16)) % 16;
        let mut plain = vec![0u8; base_len + pad_len];
        plain[..20].copy_from_slice(&digest);
        plain[20..base_len].copy_from_slice(&inner_bytes);
        if pad_len > 0 {
            let tail = entropy.get(DH_PRIVATE_LEN..).unwrap_or(&[]);
            fill_entropy(tail, entropy, b"crangram-dh-pad", &mut plain[base_len..]);
        }
        inner_bytes.zeroize();

        let encrypted = aes256_ige_encrypt(input.tmp_aes_key, input.tmp_aes_iv, &plain);
        plain.zeroize();
        let encrypted_data = encrypted?;

        let req = SetClientDhParams {
            nonce: input.nonce,
            server_nonce: input.server_nonce,
            encrypted_data,
        };
        let msg_id = self.msg_ids.next(input.adjusted_unix_secs).as_i64();
        Ok((auth_key, wrap_unencrypted(&req.to_bytes(), msg_id)))
    }
}

struct ServerDhSecrets {
    new_nonce: [u8; 32],
    tmp_aes_key: [u8; 32],
    tmp_aes_iv: [u8; 32],
}

impl Drop for ServerDhSecrets {
    fn drop(&mut self) {
        self.new_nonce.zeroize();
        self.tmp_aes_key.zeroize();
        self.tmp_aes_iv.zeroize();
    }
}

struct ClientDhInput<'a> {
    nonce: [u8; 16],
    server_nonce: [u8; 16],
    tmp_aes_key: &'a [u8; 32],
    tmp_aes_iv: &'a [u8; 32],
    g: u32,
    dh_prime: &'a [u8],
    g_a: &'a [u8],
    retry_id: i64,
    adjusted_unix_secs: f64,
}

impl Default for AuthHandshake {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AuthHandshake {
    fn drop(&mut self) {
        self.state.clear_secrets();
    }
}

struct DhGenContext {
    nonce: [u8; 16],
    server_nonce: [u8; 16],
    secrets: ServerDhSecrets,
    dh_prime: Vec<u8>,
    g: u32,
    g_a: Vec<u8>,
    auth_key: AuthKey,
    time_offset_secs: f64,
}

/// Wraps a serialized TL body inside an unencrypted MTProto envelope (`auth_key_id = 0`).
#[must_use]
pub fn wrap_unencrypted(body: &[u8], msg_id: i64) -> Vec<u8> {
    let mut packet = Vec::with_capacity(UNENCRYPTED_HEADER_LEN + body.len());
    packet.extend_from_slice(&0i64.to_le_bytes());
    packet.extend_from_slice(&msg_id.to_le_bytes());
    let len = i32::try_from(body.len()).unwrap_or(i32::MAX);
    packet.extend_from_slice(&len.to_le_bytes());
    packet.extend_from_slice(body);
    packet
}

/// Parses an unencrypted MTProto envelope (`auth_key_id = 0`), returning `(msg_id, body)`.
pub fn unwrap_unencrypted(packet: &[u8]) -> Result<(i64, &[u8]), MtprotoError> {
    if packet.len() < UNENCRYPTED_HEADER_LEN {
        return Err(MtprotoError::Protocol(
            "unencrypted packet too short".to_owned(),
        ));
    }
    let auth_key_id = i64::from_le_bytes(
        packet[..8]
            .try_into()
            .map_err(|_| MtprotoError::Protocol("truncated auth_key_id".to_owned()))?,
    );
    if auth_key_id != 0 {
        return Err(MtprotoError::Protocol(
            "expected auth_key_id 0 in unencrypted packet".to_owned(),
        ));
    }
    let msg_id = i64::from_le_bytes(
        packet[8..16]
            .try_into()
            .map_err(|_| MtprotoError::Protocol("truncated msg_id".to_owned()))?,
    );
    let len =
        usize::try_from(i32::from_le_bytes(packet[16..20].try_into().map_err(
            |_| MtprotoError::Protocol("truncated message length".to_owned()),
        )?))
        .map_err(|_| MtprotoError::Protocol("negative unencrypted message length".to_owned()))?;
    let end = UNENCRYPTED_HEADER_LEN
        .checked_add(len)
        .filter(|&e| e <= packet.len())
        .ok_or_else(|| MtprotoError::Protocol("unencrypted message exceeds packet".to_owned()))?;
    if packet.len() - end > MAX_TRANSPORT_PADDING {
        return Err(MtprotoError::Protocol(
            "unexpected trailing bytes in unencrypted packet".to_owned(),
        ));
    }
    Ok((msg_id, &packet[UNENCRYPTED_HEADER_LEN..end]))
}

fn parse_verified_server_dh(decrypted: &[u8]) -> Result<ServerDhInnerData, MtprotoError> {
    if decrypted.len() < 24 {
        return Err(MtprotoError::HandshakeFailed(
            "decrypted server DH answer too short".to_owned(),
        ));
    }
    let answer_hash = &decrypted[..20];
    let payload = &decrypted[20..];
    let mut reader = TlReader::new(payload);
    let inner = ServerDhInnerData::deserialize_boxed(&mut reader)?;
    let used = reader.position();
    if payload.len() - used >= 16 {
        return Err(MtprotoError::HandshakeFailed(
            "unexpected trailing padding after server_DH_inner_data".to_owned(),
        ));
    }
    let actual_hash = sha1(&payload[..used]);
    if !constant_time_eq(&actual_hash, answer_hash) {
        return Err(MtprotoError::HandshakeFailed(
            "server_DH_inner_data SHA-1 hash mismatch".to_owned(),
        ));
    }
    Ok(inner)
}

fn decode_pq_u64(pq: &[u8]) -> Result<u64, MtprotoError> {
    if pq.is_empty() || pq.len() > 8 {
        return Err(MtprotoError::HandshakeFailed(
            "pq length out of range".to_owned(),
        ));
    }
    let mut buf = [0u8; 8];
    buf[8 - pq.len()..].copy_from_slice(pq);
    Ok(u64::from_be_bytes(buf))
}

fn encode_minimal_be(value: u64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let start = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    bytes[start..].to_vec()
}

fn fill_entropy(direct: &[u8], seed: &[u8], domain: &[u8], out: &mut [u8]) {
    let direct_len = direct.len().min(out.len());
    out[..direct_len].copy_from_slice(&direct[..direct_len]);
    let mut written = direct_len;
    let mut counter: u64 = 0;
    while written < out.len() {
        let mut input = Vec::with_capacity(seed.len() + domain.len() + 8);
        input.extend_from_slice(seed);
        input.extend_from_slice(domain);
        input.extend_from_slice(&counter.to_le_bytes());
        let mut digest = sha256(&input);
        input.zeroize();
        let copy_len = (out.len() - written).min(digest.len());
        out[written..written + copy_len].copy_from_slice(&digest[..copy_len]);
        digest.zeroize();
        written += copy_len;
        counter = counter.wrapping_add(1);
    }
}
