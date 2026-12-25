//! Sans-I/O MTProto transport framing codecs and Obfuscated2 AES-256-CTR stream cipher.

use std::collections::VecDeque;

use crangram_crypto::{Aes256Ctr, sha256};
use zeroize::Zeroize;

use crate::error::MtprotoError;

const ABRIDGED_TAG: u8 = 0xef;
const ABRIDGED_EXTENDED_MARKER: u8 = 0x7f;
const INTERMEDIATE_HEADER: u32 = 0xeeee_eeee;
const PADDED_INTERMEDIATE_HEADER: u32 = 0xdddd_dddd;
const TLS_CLIENT_HELLO_PREFIX: [u8; 4] = [0x16, 0x03, 0x01, 0x02];
const OBFUSCATED_HEADER_LEN: usize = 64;
const OBFUSCATED_KEY_START: usize = 8;
const OBFUSCATED_KEY_LEN: usize = 32;
const OBFUSCATED_IV_START: usize = 40;
const OBFUSCATED_IV_END: usize = 56;
const OBFUSCATED_PROTO_OFFSET: usize = 56;
const OBFUSCATED_DC_OFFSET: usize = 60;
const MIN_MTPROTO_FRAME_LEN: usize = 20;
const MAX_PACKET_LEN: usize = 16 * 1024 * 1024;
const MAX_ABRIDGED_WORDS: usize = 0x00ff_ffff;
const PADDED_MAX_EXTRA_BYTES: u8 = 16;

/// Wire framing mode for an MTProto TCP connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportMode {
    /// Abridged framing (`0xef` init byte, 1- or 4-byte word-length header).
    Abridged,
    /// Intermediate framing (`0xeeeeeeee` init header, 4-byte byte-length header).
    Intermediate,
    /// Padded intermediate framing (`0xdddddddd` init header, 0..=15 random trailing bytes).
    PaddedIntermediate,
    /// Obfuscated2 AES-256-CTR stream wrapping padded intermediate framing.
    Obfuscated2 {
        /// Target data center identifier (add `10_000` for test servers).
        dc: i16,
        /// Marks the connection as media-only by negating `dc` in the init header.
        media: bool,
    },
}

/// Stateful sans-I/O MTProto transport encoder and decoder.
pub struct TransportCodec {
    mode: TransportMode,
    init_header: Option<Vec<u8>>,
    encrypt_ctr: Option<Aes256Ctr>,
    decrypt_ctr: Option<Aes256Ctr>,
    pad_state: [u8; 32],
    pad_counter: u64,
    rx_buf: VecDeque<u8>,
}

impl TransportCodec {
    /// Creates a transport codec initialized from caller-supplied 64-byte entropy.
    #[must_use]
    pub fn new(mode: TransportMode, entropy_64: &[u8; OBFUSCATED_HEADER_LEN]) -> Self {
        let pad_state = sha256(entropy_64);
        let (init_header, encrypt_ctr, decrypt_ctr) = match mode {
            TransportMode::Abridged => (vec![ABRIDGED_TAG], None, None),
            TransportMode::Intermediate => (INTERMEDIATE_HEADER.to_le_bytes().to_vec(), None, None),
            TransportMode::PaddedIntermediate => (
                PADDED_INTERMEDIATE_HEADER.to_le_bytes().to_vec(),
                None,
                None,
            ),
            TransportMode::Obfuscated2 { dc, media } => {
                let (header, enc, dec) = build_obfuscated2_init(entropy_64, dc, media);
                (header.to_vec(), Some(enc), Some(dec))
            }
        };

        Self {
            mode,
            init_header: Some(init_header),
            encrypt_ctr,
            decrypt_ctr,
            pad_state,
            pad_counter: 0,
            rx_buf: VecDeque::new(),
        }
    }

    /// Returns the transport initialization header once, and an empty `Vec` on later calls.
    pub fn take_init_header(&mut self) -> Vec<u8> {
        self.init_header.take().unwrap_or_default()
    }

    /// Frames `payload` according to the configured transport mode and encrypts if obfuscated.
    pub fn encode_packet(&mut self, payload: &[u8]) -> Vec<u8> {
        let mut frame = match self.mode {
            TransportMode::Abridged => encode_abridged(payload),
            TransportMode::Intermediate => encode_intermediate(payload),
            TransportMode::PaddedIntermediate | TransportMode::Obfuscated2 { .. } => {
                let pad_len = usize::from(self.next_pad_byte() % PADDED_MAX_EXTRA_BYTES);
                let mut out = Vec::with_capacity(4 + payload.len() + pad_len);
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "transport frames stay below u32::MAX"
                )]
                let total_len = (payload.len() + pad_len) as u32;
                out.extend_from_slice(&total_len.to_le_bytes());
                out.extend_from_slice(payload);
                for _ in 0..pad_len {
                    out.push(self.next_pad_byte());
                }
                out
            }
        };

        if let Some(ctr) = &mut self.encrypt_ctr {
            ctr.apply_keystream(&mut frame);
        }
        frame
    }

    /// Appends raw bytes read from the socket, decrypting them when using `Obfuscated2`.
    pub fn feed_bytes(&mut self, data: &[u8]) {
        if let Some(ctr) = &mut self.decrypt_ctr {
            let mut decrypted = data.to_vec();
            ctr.apply_keystream(&mut decrypted);
            self.rx_buf.extend(decrypted);
        } else {
            self.rx_buf.extend(data);
        }
    }

    /// Decodes the next complete frame from the receive buffer, if enough bytes have arrived.
    ///
    /// Frames shorter than an MTProto envelope carrying negative 32-bit values are returned as
    /// [`MtprotoError::Transport`] (for example `-404` for unregistered auth keys and `-429` for flood).
    pub fn next_packet(&mut self) -> Result<Option<Vec<u8>>, MtprotoError> {
        match self.mode {
            TransportMode::Abridged => self.decode_abridged(),
            TransportMode::Intermediate => self.decode_length_prefixed(FramePadding::Exact),
            TransportMode::PaddedIntermediate | TransportMode::Obfuscated2 { .. } => {
                self.decode_length_prefixed(FramePadding::Padded)
            }
        }
    }

    fn decode_abridged(&mut self) -> Result<Option<Vec<u8>>, MtprotoError> {
        let Some(&first) = self.rx_buf.front() else {
            return Ok(None);
        };
        let (header_len, words) = if first < ABRIDGED_EXTENDED_MARKER {
            (1usize, usize::from(first))
        } else if first == ABRIDGED_EXTENDED_MARKER {
            if self.rx_buf.len() < 4 {
                return Ok(None);
            }
            let b1 = self.rx_buf[1];
            let b2 = self.rx_buf[2];
            let b3 = self.rx_buf[3];
            let count = u32::from_le_bytes([b1, b2, b3, 0]) as usize;
            (4usize, count)
        } else {
            return Err(MtprotoError::Transport(format!(
                "invalid abridged length byte 0x{first:02x}"
            )));
        };

        if words == 0 || words > MAX_ABRIDGED_WORDS {
            return Err(MtprotoError::Transport(format!(
                "invalid abridged word count {words}"
            )));
        }
        let byte_len = words
            .checked_mul(4)
            .filter(|&len| len <= MAX_PACKET_LEN)
            .ok_or_else(|| {
                MtprotoError::Transport("abridged packet exceeds maximum size".to_owned())
            })?;

        if self.rx_buf.len() < header_len + byte_len {
            return Ok(None);
        }
        self.discard_front(header_len);
        let payload = self.take_front(byte_len);
        if payload.len() == 4 {
            let code = i32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
            if code < 0 {
                return Err(format_transport_error(code));
            }
        }
        Ok(Some(payload))
    }

    fn decode_length_prefixed(
        &mut self,
        padding: FramePadding,
    ) -> Result<Option<Vec<u8>>, MtprotoError> {
        if self.rx_buf.len() < 4 {
            return Ok(None);
        }
        let raw_len = i32::from_le_bytes([
            self.rx_buf[0],
            self.rx_buf[1],
            self.rx_buf[2],
            self.rx_buf[3],
        ]);
        if raw_len < 0 {
            self.discard_front(4);
            return Err(format_transport_error(raw_len));
        }
        let byte_len = usize::try_from(raw_len)
            .map_err(|_| MtprotoError::Transport("negative frame length".to_owned()))?;
        if byte_len == 0 || byte_len > MAX_PACKET_LEN {
            return Err(MtprotoError::Transport(format!(
                "frame length {byte_len} outside allowed bounds"
            )));
        }
        if self.rx_buf.len() < 4 + byte_len {
            return Ok(None);
        }
        self.discard_front(4);
        let payload = self.take_front(byte_len);
        let is_error_frame = match padding {
            FramePadding::Exact => payload.len() == 4,
            FramePadding::Padded => payload.len() >= 4 && payload.len() < MIN_MTPROTO_FRAME_LEN,
        };
        if is_error_frame {
            let code = i32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
            if code < 0 {
                return Err(format_transport_error(code));
            }
        }
        Ok(Some(payload))
    }

    fn discard_front(&mut self, count: usize) {
        self.rx_buf.drain(..count);
    }

    fn take_front(&mut self, count: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(count);
        out.extend(self.rx_buf.drain(..count));
        out
    }

    fn next_pad_byte(&mut self) -> u8 {
        let idx = usize::try_from(self.pad_counter % 32).unwrap_or(0);
        if idx == 0 && self.pad_counter > 0 {
            let mut input = [0u8; 40];
            input[..32].copy_from_slice(&self.pad_state);
            input[32..].copy_from_slice(&self.pad_counter.to_le_bytes());
            self.pad_state = sha256(&input);
            input.zeroize();
        }
        self.pad_counter = self.pad_counter.wrapping_add(1);
        self.pad_state[idx]
    }
}

impl Drop for TransportCodec {
    fn drop(&mut self) {
        self.pad_state.zeroize();
        self.pad_counter.zeroize();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FramePadding {
    Exact,
    Padded,
}

fn encode_abridged(payload: &[u8]) -> Vec<u8> {
    let words = payload.len() / 4;
    let mut out = Vec::with_capacity(4 + payload.len());
    if words < usize::from(ABRIDGED_EXTENDED_MARKER) {
        #[expect(clippy::cast_possible_truncation, reason = "words < 0x7f fits in u8")]
        out.push(words as u8);
    } else {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "MTProto frames stay within 24-bit word count"
        )]
        let le = (words as u32).to_le_bytes();
        out.extend_from_slice(&[ABRIDGED_EXTENDED_MARKER, le[0], le[1], le[2]]);
    }
    out.extend_from_slice(payload);
    out
}

fn encode_intermediate(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + payload.len());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "transport frames stay below u32::MAX"
    )]
    let len = payload.len() as u32;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn build_obfuscated2_init(
    entropy_64: &[u8; OBFUSCATED_HEADER_LEN],
    dc: i16,
    media: bool,
) -> ([u8; OBFUSCATED_HEADER_LEN], Aes256Ctr, Aes256Ctr) {
    let mut init = *entropy_64;
    let mut rehash_round: u64 = 0;
    while is_forbidden_prefix(&init) {
        let mut seed_a = [0u8; 73];
        seed_a[..OBFUSCATED_HEADER_LEN].copy_from_slice(&init);
        seed_a[OBFUSCATED_HEADER_LEN..72].copy_from_slice(&rehash_round.to_le_bytes());
        seed_a[72] = 0;
        let first = sha256(&seed_a);
        seed_a[72] = 1;
        let second = sha256(&seed_a);
        seed_a.zeroize();
        init[..32].copy_from_slice(&first);
        init[32..].copy_from_slice(&second);
        rehash_round = rehash_round.wrapping_add(1);
    }

    init[OBFUSCATED_PROTO_OFFSET..OBFUSCATED_PROTO_OFFSET + 4]
        .copy_from_slice(&PADDED_INTERMEDIATE_HEADER.to_le_bytes());
    let encoded_dc = if media {
        dc.saturating_abs().saturating_neg()
    } else {
        dc
    };
    init[OBFUSCATED_DC_OFFSET..OBFUSCATED_DC_OFFSET + 2].copy_from_slice(&encoded_dc.to_le_bytes());

    let mut enc_key = [0u8; OBFUSCATED_KEY_LEN];
    let mut enc_iv = [0u8; 16];
    enc_key.copy_from_slice(&init[OBFUSCATED_KEY_START..OBFUSCATED_KEY_START + OBFUSCATED_KEY_LEN]);
    enc_iv.copy_from_slice(&init[OBFUSCATED_IV_START..OBFUSCATED_IV_END]);

    let mut rev = [0u8; 48];
    rev.copy_from_slice(&init[OBFUSCATED_KEY_START..OBFUSCATED_IV_END]);
    rev.reverse();
    let mut dec_key = [0u8; OBFUSCATED_KEY_LEN];
    let mut dec_iv = [0u8; 16];
    dec_key.copy_from_slice(&rev[..OBFUSCATED_KEY_LEN]);
    dec_iv.copy_from_slice(&rev[OBFUSCATED_KEY_LEN..]);

    let mut enc_ctr = Aes256Ctr::new(&enc_key, &enc_iv);
    let dec_ctr = Aes256Ctr::new(&dec_key, &dec_iv);

    // Advance the outgoing CTR stream across all 64 bytes while transmitting [0..56] in plaintext.
    let mut encrypted = init;
    enc_ctr.apply_keystream(&mut encrypted);
    init[OBFUSCATED_PROTO_OFFSET..].copy_from_slice(&encrypted[OBFUSCATED_PROTO_OFFSET..]);

    encrypted.zeroize();
    enc_key.zeroize();
    enc_iv.zeroize();
    rev.zeroize();
    dec_key.zeroize();
    dec_iv.zeroize();
    (init, enc_ctr, dec_ctr)
}

fn is_forbidden_prefix(buf: &[u8; OBFUSCATED_HEADER_LEN]) -> bool {
    if buf[0] == ABRIDGED_TAG {
        return true;
    }
    let head = [buf[0], buf[1], buf[2], buf[3]];
    if matches!(
        head,
        [b'H', b'E', b'A', b'D']
            | [b'P', b'O', b'S', b'T']
            | [b'G', b'E', b'T', b' ']
            | [b'O', b'P', b'T', b'I']
    ) {
        return true;
    }
    if head == INTERMEDIATE_HEADER.to_le_bytes()
        || head == PADDED_INTERMEDIATE_HEADER.to_le_bytes()
        || head == TLS_CLIENT_HELLO_PREFIX
    {
        return true;
    }
    buf[4..8] == [0, 0, 0, 0]
}

fn format_transport_error(code: i32) -> MtprotoError {
    let detail = match code {
        -404 => "AUTH_KEY_UNREGISTERED (-404)".to_owned(),
        -429 => "transport flood (-429)".to_owned(),
        -444 => "invalid DC (-444)".to_owned(),
        other => format!("transport error code {other}"),
    };
    MtprotoError::Transport(detail)
}
