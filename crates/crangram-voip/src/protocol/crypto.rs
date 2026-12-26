use crangram_crypto::{
    AuthKey, CryptoError, Direction, aes256_ige_decrypt, aes256_ige_encrypt_in_place,
    constant_time_eq, dh_compute_public, dh_compute_shared, secret_key_fingerprint, sha256,
    validate_dh_prime, voip_derive_aes, voip_emoji_fingerprint, voip_msg_key,
};
use zeroize::{Zeroize, Zeroizing};

use crate::protocol::{CallError, CallRole};

const DH_KEY_LEN: usize = 256;
const TAG_LEN: usize = 16;
const MSG_KEY_LEN: usize = 16;
const LENGTH_PREFIX_LEN: usize = 4;
const BLOCK_SIZE: usize = 16;
const MIN_PADDING_LEN: usize = 12;
const MAX_ACCEPTED_PADDING_LEN: usize = 1024;
const MAX_PAYLOAD_LEN: usize = 65_535;
const MIN_SIGNALING_LEN: usize = MSG_KEY_LEN + BLOCK_SIZE;
const MIN_DATAGRAM_LEN: usize = TAG_LEN + MSG_KEY_LEN + BLOCK_SIZE;

/// Borrowed Telegram Diffie-Hellman group parameters from `messages.getDhConfig`.
#[derive(Debug, Clone, Copy)]
pub struct DhParams<'a> {
    /// Safe 2048-bit prime modulus `p` in big-endian bytes.
    pub p: &'a [u8],
    /// Prime-order subgroup generator `g`.
    pub g: u32,
}

/// Telegram VoIP Diffie-Hellman commit-reveal handshake and AES-256-IGE packet cipher.
#[derive(Debug)]
pub struct CallCrypto {
    role: CallRole,
    dh_p: Vec<u8>,
    private_exp: Option<Zeroizing<[u8; DH_KEY_LEN]>>,
    local_public: [u8; DH_KEY_LEN],
    g_a_hash: Option<[u8; 32]>,
    shared_key: Option<AuthKey>,
    key_fingerprint: Option<i64>,
    emojis: Option<[&'static str; 4]>,
}

impl CallCrypto {
    /// Starts the caller side of the DH commit-reveal exchange.
    ///
    /// Validates `(dh_p, dh_g)`, computes `g_a`, and returns `(crypto, SHA-256(g_a))`.
    pub fn begin_caller(
        dh_p: &[u8],
        dh_g: u32,
        private_a: &[u8; DH_KEY_LEN],
    ) -> Result<(Self, [u8; 32]), CallError> {
        validate_dh_prime(dh_p, dh_g)?;
        let g_a = dh_compute_public(dh_g, private_a, dh_p)?;
        let g_a_hash = sha256(&g_a);
        let crypto = Self {
            role: CallRole::Caller,
            dh_p: dh_p.to_vec(),
            private_exp: Some(Zeroizing::new(*private_a)),
            local_public: g_a,
            g_a_hash: None,
            shared_key: None,
            key_fingerprint: None,
            emojis: None,
        };
        Ok((crypto, g_a_hash))
    }

    /// Starts the callee side of the DH commit-reveal exchange.
    ///
    /// Validates `(dh_p, dh_g)`, stores the caller's `g_a_hash` commitment, and returns `g_b`.
    pub fn begin_callee(
        dh_p: &[u8],
        dh_g: u32,
        g_a_hash: [u8; 32],
        private_b: &[u8; DH_KEY_LEN],
    ) -> Result<(Self, Vec<u8>), CallError> {
        validate_dh_prime(dh_p, dh_g)?;
        let g_b = dh_compute_public(dh_g, private_b, dh_p)?;
        let crypto = Self {
            role: CallRole::Callee,
            dh_p: dh_p.to_vec(),
            private_exp: Some(Zeroizing::new(*private_b)),
            local_public: g_b,
            g_a_hash: Some(g_a_hash),
            shared_key: None,
            key_fingerprint: None,
            emojis: None,
        };
        Ok((crypto, g_b.to_vec()))
    }

    /// Completes the caller DH handshake after receiving the callee's `g_b`.
    ///
    /// Returns `(g_a, key_fingerprint, emojis)` and zeroizes the private exponent.
    pub fn finish_caller(
        &mut self,
        peer_g_b: &[u8],
    ) -> Result<(Vec<u8>, i64, [&'static str; 4]), CallError> {
        if self.role != CallRole::Caller {
            return Err(CallError::InvalidState("finish_caller called for callee"));
        }
        let private_a = self
            .private_exp
            .take()
            .ok_or(CallError::InvalidState("caller DH already finalized"))?;
        let key = dh_compute_shared(peer_g_b, &private_a, &self.dh_p)?;
        let fingerprint = secret_key_fingerprint(key.as_bytes());
        let emojis = voip_emoji_fingerprint(key.as_bytes(), &self.local_public);
        self.shared_key = Some(key);
        self.key_fingerprint = Some(fingerprint);
        self.emojis = Some(emojis);
        Ok((self.local_public.to_vec(), fingerprint, emojis))
    }

    /// Completes the callee DH handshake after receiving `g_a` and `expected_fingerprint`.
    ///
    /// Verifies `SHA-256(g_a) == g_a_hash`, safe-prime bounds on `g_a`, and the key fingerprint.
    pub fn finish_callee(
        &mut self,
        peer_g_a: &[u8],
        expected_fingerprint: i64,
    ) -> Result<[&'static str; 4], CallError> {
        if self.role != CallRole::Callee {
            return Err(CallError::InvalidState("finish_callee called for caller"));
        }
        let expected_hash = self
            .g_a_hash
            .ok_or(CallError::InvalidState("callee missing g_a_hash"))?;
        if !constant_time_eq(&sha256(peer_g_a), &expected_hash) {
            return Err(CallError::HashMismatch);
        }
        let private_b = self
            .private_exp
            .take()
            .ok_or(CallError::InvalidState("callee DH already finalized"))?;
        let key = dh_compute_shared(peer_g_a, &private_b, &self.dh_p)?;
        let fingerprint = secret_key_fingerprint(key.as_bytes());
        if fingerprint != expected_fingerprint {
            return Err(CallError::HashMismatch);
        }
        let emojis = voip_emoji_fingerprint(key.as_bytes(), peer_g_a);
        self.shared_key = Some(key);
        self.key_fingerprint = Some(fingerprint);
        self.emojis = Some(emojis);
        Ok(emojis)
    }

    /// Encrypts a VoIP UDP datagram as `routing_tag[16] || msg_key[16] || ciphertext`.
    ///
    /// Uses direction offset `x = 0` for the caller and `x = 8` for the callee.
    /// Supplying at least `27` bytes of `padding_entropy` covers any payload length.
    pub fn encrypt_packet(
        &self,
        routing_tag: [u8; TAG_LEN],
        body: &[u8],
        padding_entropy: &[u8],
    ) -> Result<Vec<u8>, CallError> {
        let (msg_key, ciphertext) = self.seal_payload(body, padding_entropy)?;
        let mut datagram = Vec::with_capacity(TAG_LEN + MSG_KEY_LEN + ciphertext.len());
        datagram.extend_from_slice(&routing_tag);
        datagram.extend_from_slice(&msg_key);
        datagram.extend_from_slice(&ciphertext);
        Ok(datagram)
    }

    /// Verifies and decrypts a VoIP UDP datagram, returning `(routing_tag, body)`.
    pub fn decrypt_packet(&self, datagram: &[u8]) -> Result<([u8; TAG_LEN], Vec<u8>), CallError> {
        if datagram.len() < MIN_DATAGRAM_LEN {
            return Err(CallError::InvalidPacket("datagram shorter than 48 bytes"));
        }
        let mut routing_tag = [0u8; TAG_LEN];
        routing_tag.copy_from_slice(&datagram[..TAG_LEN]);
        let mut msg_key = [0u8; MSG_KEY_LEN];
        msg_key.copy_from_slice(&datagram[TAG_LEN..TAG_LEN + MSG_KEY_LEN]);
        let ciphertext = &datagram[TAG_LEN + MSG_KEY_LEN..];
        let body = self.open_payload(&msg_key, ciphertext)?;
        Ok((routing_tag, body))
    }

    /// Encrypts a payload for `phone.sendSignalingData` as `msg_key[16] || ciphertext`.
    pub fn encrypt_signaling(
        &self,
        data: &[u8],
        padding_entropy: &[u8],
    ) -> Result<Vec<u8>, CallError> {
        let (msg_key, ciphertext) = self.seal_payload(data, padding_entropy)?;
        let mut out = Vec::with_capacity(MSG_KEY_LEN + ciphertext.len());
        out.extend_from_slice(&msg_key);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    /// Verifies and decrypts a payload received via `phone.sendSignalingData`.
    pub fn decrypt_signaling(&self, data: &[u8]) -> Result<Vec<u8>, CallError> {
        if data.len() < MIN_SIGNALING_LEN {
            return Err(CallError::InvalidPacket(
                "signaling payload shorter than 32 bytes",
            ));
        }
        let mut msg_key = [0u8; MSG_KEY_LEN];
        msg_key.copy_from_slice(&data[..MSG_KEY_LEN]);
        self.open_payload(&msg_key, &data[MSG_KEY_LEN..])
    }

    /// Returns the 4-emoji verification fingerprint once DH completes.
    #[must_use]
    pub const fn emoji_fingerprint(&self) -> Option<[&'static str; 4]> {
        self.emojis
    }

    /// Returns the 64-bit call key fingerprint once DH completes.
    #[must_use]
    pub const fn key_fingerprint(&self) -> Option<i64> {
        self.key_fingerprint
    }

    /// Zeroizes and drops private DH exponents and the shared call key.
    pub fn clear_secrets(&mut self) {
        self.private_exp = None;
        self.shared_key = None;
    }

    pub(crate) const fn local_role(&self) -> CallRole {
        self.role
    }

    pub(crate) fn has_shared_key(&self) -> bool {
        self.shared_key.is_some()
    }

    /// Returns the negotiated 256-byte Diffie-Hellman call key once established.
    #[must_use]
    pub fn shared_key(&self) -> Option<&[u8; DH_KEY_LEN]> {
        self.shared_key.as_ref().map(AuthKey::as_bytes)
    }

    fn tx_direction(&self) -> Direction {
        match self.role {
            CallRole::Caller => Direction::ClientToServer,
            CallRole::Callee => Direction::ServerToClient,
        }
    }

    fn rx_direction(&self) -> Direction {
        match self.role {
            CallRole::Caller => Direction::ServerToClient,
            CallRole::Callee => Direction::ClientToServer,
        }
    }

    fn seal_payload(
        &self,
        body: &[u8],
        padding_entropy: &[u8],
    ) -> Result<([u8; MSG_KEY_LEN], Vec<u8>), CallError> {
        let key = self
            .shared_key
            .as_ref()
            .ok_or(CallError::InvalidState("call key not established"))?;
        if body.len() > MAX_PAYLOAD_LEN {
            return Err(CallError::InvalidPacket("payload exceeds 65535 bytes"));
        }
        let raw_len = LENGTH_PREFIX_LEN + body.len();
        let pad_len = min_padding_len(raw_len);
        if padding_entropy.len() < pad_len {
            return Err(CallError::Crypto(CryptoError::InvalidPadding));
        }
        let mut plaintext = Vec::with_capacity(raw_len + pad_len);
        plaintext.extend_from_slice(&(body.len() as u32).to_le_bytes());
        plaintext.extend_from_slice(body);
        plaintext.extend_from_slice(&padding_entropy[..pad_len]);

        let dir = self.tx_direction();
        let msg_key = voip_msg_key(key.as_bytes(), &plaintext, dir);
        let (mut aes_key, mut aes_iv) = voip_derive_aes(key.as_bytes(), &msg_key, dir);
        let encrypt_res = aes256_ige_encrypt_in_place(&aes_key, &aes_iv, &mut plaintext);
        aes_key.zeroize();
        aes_iv.zeroize();
        encrypt_res?;
        Ok((msg_key, plaintext))
    }

    fn open_payload(
        &self,
        msg_key: &[u8; MSG_KEY_LEN],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>, CallError> {
        let key = self
            .shared_key
            .as_ref()
            .ok_or(CallError::InvalidState("call key not established"))?;
        if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(BLOCK_SIZE) {
            return Err(CallError::Crypto(CryptoError::InvalidLength));
        }
        let dir = self.rx_direction();
        let (mut aes_key, mut aes_iv) = voip_derive_aes(key.as_bytes(), msg_key, dir);
        let decrypt_res = aes256_ige_decrypt(&aes_key, &aes_iv, ciphertext);
        aes_key.zeroize();
        aes_iv.zeroize();
        let mut plaintext = decrypt_res?;

        let expected = voip_msg_key(key.as_bytes(), &plaintext, dir);
        if !constant_time_eq(&expected, msg_key) {
            plaintext.zeroize();
            return Err(CallError::Crypto(CryptoError::MsgKeyMismatch));
        }
        if plaintext.len() < LENGTH_PREFIX_LEN + MIN_PADDING_LEN {
            plaintext.zeroize();
            return Err(CallError::InvalidPacket("decrypted payload too short"));
        }
        let mut len_bytes = [0u8; LENGTH_PREFIX_LEN];
        len_bytes.copy_from_slice(&plaintext[..LENGTH_PREFIX_LEN]);
        let body_len = u32::from_le_bytes(len_bytes) as usize;
        let Some(end) = LENGTH_PREFIX_LEN.checked_add(body_len) else {
            plaintext.zeroize();
            return Err(CallError::InvalidPacket(
                "decrypted payload length overflow",
            ));
        };
        if end > plaintext.len() || body_len > MAX_PAYLOAD_LEN {
            plaintext.zeroize();
            return Err(CallError::InvalidPacket(
                "decrypted body length out of bounds",
            ));
        }
        let pad_len = plaintext.len() - end;
        if !(MIN_PADDING_LEN..=MAX_ACCEPTED_PADDING_LEN).contains(&pad_len) {
            plaintext.zeroize();
            return Err(CallError::InvalidPacket("invalid decrypted padding length"));
        }
        plaintext.copy_within(LENGTH_PREFIX_LEN..end, 0);
        plaintext[body_len..].zeroize();
        plaintext.truncate(body_len);
        Ok(plaintext)
    }
}

impl Drop for CallCrypto {
    fn drop(&mut self) {
        self.clear_secrets();
    }
}

const fn min_padding_len(unpadded_len: usize) -> usize {
    let rem = unpadded_len % BLOCK_SIZE;
    let align = if rem == 0 { 0 } else { BLOCK_SIZE - rem };
    if align < MIN_PADDING_LEN {
        align + BLOCK_SIZE
    } else {
        align
    }
}
