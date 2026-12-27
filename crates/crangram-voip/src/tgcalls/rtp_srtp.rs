use core::{fmt, hint::black_box};

use aes::{
    Aes128,
    cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray},
};
use crangram_crypto::constant_time_eq;
use dimpl::{KeyingMaterial, SrtpProfile};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::tgcalls::TgCallsError;

/// Canonical WebRTC Opus RTP payload type.
pub const OPUS_PAYLOAD_TYPE: u8 = 111;

/// Canonical WebRTC Opus RTP clock rate in Hz.
pub const OPUS_CLOCK_RATE: u32 = 48_000;

/// RTP timestamp increment for one 20 ms Opus frame at 48 kHz.
pub const OPUS_FRAME_SAMPLES: u32 = 960;

/// Canonical WebRTC H.264 RTP payload type.
pub const H264_PAYLOAD_TYPE: u8 = 102;

/// Canonical WebRTC H.264 RTP clock rate in Hz.
pub const H264_CLOCK_RATE: u32 = 90_000;

const RTP_MIN_HEADER_LEN: usize = 12;
const RTCP_MIN_HEADER_LEN: usize = 8;
const SRTP_KEY_LEN: usize = 16;
const SRTP_SALT_LEN: usize = 14;
const SRTP_AUTH_KEY_LEN: usize = 20;
const SRTP_TAG_LEN: usize = 10;
const SRTP_KM_LEN_AES128_SHA1_80: usize = SRTP_KEY_LEN * 2 + SRTP_SALT_LEN * 2;
const MAX_INDEX: u64 = (1u64 << 48) - 1;
const MAX_RX_STREAMS: usize = 8;
const MAX_TX_STREAMS: usize = 4;

/// RTP marker bit flag for outgoing packets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtpMarker {
    /// Marker bit cleared (`0`).
    Clear,
    /// Marker bit set (`1`, typically on the first packet after silence or call start).
    Set,
}

/// Local DTLS role determining RFC 5764 SRTP client/server key assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SrtpRole {
    /// DTLS client (`active`); encrypts with client write keys, decrypts with server write keys.
    Client,
    /// DTLS server (`passive`); encrypts with server write keys, decrypts with client write keys.
    Server,
}

/// Parsed RFC 3550 RTP packet view.
pub(crate) type RtpExtensionSlice<'a> = (u16, &'a [u8]);

/// Parsed RFC 3550 RTP packet header and payload slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtpPacket<'a> {
    /// Marker bit.
    pub marker: bool,
    /// 7-bit RTP payload type.
    pub payload_type: u8,
    /// 16-bit wrapping sequence number.
    pub seq: u16,
    /// 32-bit RTP media timestamp.
    pub timestamp: u32,
    /// 32-bit synchronization source identifier.
    pub ssrc: u32,
    /// Header length in bytes before the payload.
    pub header_len: usize,
    /// Optional RFC 3550 / RFC 5285 header extension `(profile, data)`.
    pub extension: Option<RtpExtensionSlice<'a>>,
    /// Media payload slice with header, extension, and padding stripped.
    pub payload: &'a [u8],
}

impl RtpPacket<'_> {
    /// Extracts clockwise video rotation (`0`, `90`, `180`, `270`) from an RFC 5285
    /// `urn:3gpp:video-orientation` (CVO) header extension with ID `ext_id`.
    #[must_use]
    pub fn cvo_rotation_deg(&self, ext_id: u8) -> Option<i32> {
        let (profile, data) = self.extension?;
        let byte = match profile {
            0xBEDE => find_one_byte_extension(data, ext_id)?.first().copied()?,
            0x1000 => find_two_byte_extension(data, ext_id)?.first().copied()?,
            _ => return None,
        };
        let deg = match byte & 0x03 {
            0 => 0,
            1 => 90,
            2 => 180,
            _ => 270,
        };
        Some(deg)
    }
}

fn find_one_byte_extension(data: &[u8], target_id: u8) -> Option<&[u8]> {
    let mut i = 0usize;
    while i < data.len() {
        let header = data[i];
        if header == 0 {
            i += 1;
            continue;
        }
        let id = header >> 4;
        if id == 15 {
            break;
        }
        let len = usize::from(header & 0x0F) + 1;
        i += 1;
        let end = i.checked_add(len)?;
        if end > data.len() {
            break;
        }
        if id == target_id {
            return Some(&data[i..end]);
        }
        i = end;
    }
    None
}

fn find_two_byte_extension(data: &[u8], target_id: u8) -> Option<&[u8]> {
    let mut i = 0usize;
    while i < data.len() {
        let id = data[i];
        if id == 0 {
            i += 1;
            continue;
        }
        if i + 1 >= data.len() {
            break;
        }
        let len = usize::from(data[i + 1]);
        i += 2;
        let end = i.checked_add(len)?;
        if end > data.len() {
            break;
        }
        if id == target_id {
            return Some(&data[i..end]);
        }
        i = end;
    }
    None
}

/// Outcome of passing a packet in the RTP/RTCP demux range to [`SrtpContext::unprotect_rtp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnprotectOutcome<'a> {
    /// Authenticated and decrypted RTP packet view referencing the caller's scratch buffer.
    Rtp(RtpPacket<'a>),
    /// Packet was RTCP (`PT` in `192..=223`) and ignored cleanly.
    RtcpIgnored,
}

/// Returns `true` when `packet` carries an RTCP payload type (`192..=223` in byte 1).
#[must_use]
pub fn is_rtcp_packet(packet: &[u8]) -> bool {
    packet.len() >= 2 && (packet[0] >> 6) == 2 && (192..=223).contains(&packet[1])
}

/// Serializes an RFC 3550 RTP header (no CSRC/extension/padding) and `payload` into `out`.
pub fn encode_rtp(packet: RtpPacket<'_>, out: &mut Vec<u8>) {
    out.clear();
    out.reserve(RTP_MIN_HEADER_LEN + packet.payload.len());
    out.push(0x80);
    out.push(((u8::from(packet.marker)) << 7) | (packet.payload_type & 0x7F));
    out.extend_from_slice(&packet.seq.to_be_bytes());
    out.extend_from_slice(&packet.timestamp.to_be_bytes());
    out.extend_from_slice(&packet.ssrc.to_be_bytes());
    out.extend_from_slice(packet.payload);
}

/// Parses an RFC 3550 RTP packet including optional CSRC list, header extension, and padding.
pub fn parse_rtp(bytes: &[u8]) -> Result<RtpPacket<'_>, TgCallsError> {
    let (header_len, extension) = parse_rtp_header_ext(bytes)?;
    let has_padding = (bytes[0] & 0x20) != 0;
    let payload_end = if has_padding {
        let Some(&pad_len) = bytes.last() else {
            return Err(TgCallsError::InvalidRtp("empty padded packet"));
        };
        let pad = usize::from(pad_len);
        if pad == 0 || header_len + pad > bytes.len() {
            return Err(TgCallsError::InvalidRtp("invalid RTP padding length"));
        }
        bytes.len() - pad
    } else {
        bytes.len()
    };

    Ok(RtpPacket {
        marker: (bytes[1] & 0x80) != 0,
        payload_type: bytes[1] & 0x7F,
        seq: u16::from_be_bytes([bytes[2], bytes[3]]),
        timestamp: u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        ssrc: u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        header_len,
        extension,
        payload: &bytes[header_len..payload_end],
    })
}

fn parse_rtp_header_len(bytes: &[u8]) -> Result<usize, TgCallsError> {
    parse_rtp_header_ext(bytes).map(|(len, _)| len)
}

fn parse_rtp_header_ext(
    bytes: &[u8],
) -> Result<(usize, Option<RtpExtensionSlice<'_>>), TgCallsError> {
    if bytes.len() < RTP_MIN_HEADER_LEN {
        return Err(TgCallsError::InvalidRtp("packet shorter than 12 bytes"));
    }
    if (bytes[0] >> 6) != 2 {
        return Err(TgCallsError::InvalidRtp("unsupported RTP version"));
    }
    let csrc_count = usize::from(bytes[0] & 0x0F);
    let mut header_len = RTP_MIN_HEADER_LEN + csrc_count * 4;
    if header_len > bytes.len() {
        return Err(TgCallsError::InvalidRtp("truncated CSRC list"));
    }
    let mut extension = None;
    if (bytes[0] & 0x10) != 0 {
        if header_len + 4 > bytes.len() {
            return Err(TgCallsError::InvalidRtp("truncated RTP extension header"));
        }
        let profile = u16::from_be_bytes([bytes[header_len], bytes[header_len + 1]]);
        let ext_words = usize::from(u16::from_be_bytes([
            bytes[header_len + 2],
            bytes[header_len + 3],
        ]));
        let body_start = header_len + 4;
        header_len = body_start
            .checked_add(ext_words * 4)
            .ok_or(TgCallsError::InvalidRtp("RTP extension length overflow"))?;
        if header_len > bytes.len() {
            return Err(TgCallsError::InvalidRtp("truncated RTP extension body"));
        }
        extension = Some((profile, &bytes[body_start..header_len]));
    }
    Ok((header_len, extension))
}

struct SessionKeys {
    cipher: Aes128,
    salt: [u8; SRTP_SALT_LEN],
    auth_key: [u8; SRTP_AUTH_KEY_LEN],
}

impl SessionKeys {
    fn derive_with_labels(
        master_key: &[u8; SRTP_KEY_LEN],
        master_salt: &[u8; SRTP_SALT_LEN],
        enc_label: u8,
        auth_label: u8,
        salt_label: u8,
    ) -> Self {
        let master = Aes128::new(GenericArray::from_slice(master_key));
        let mut enc_key = [0u8; SRTP_KEY_LEN];
        prf_derive(&master, master_salt, enc_label, &mut enc_key);
        let mut auth_key = [0u8; SRTP_AUTH_KEY_LEN];
        prf_derive(&master, master_salt, auth_label, &mut auth_key);
        let mut salt = [0u8; SRTP_SALT_LEN];
        prf_derive(&master, master_salt, salt_label, &mut salt);

        let cipher = Aes128::new(GenericArray::from_slice(&enc_key));
        enc_key.zeroize();
        Self {
            cipher,
            salt,
            auth_key,
        }
    }

    fn derive(master_key: &[u8; SRTP_KEY_LEN], master_salt: &[u8; SRTP_SALT_LEN]) -> Self {
        Self::derive_with_labels(master_key, master_salt, 0x00, 0x01, 0x02)
    }

    fn derive_rtcp(master_key: &[u8; SRTP_KEY_LEN], master_salt: &[u8; SRTP_SALT_LEN]) -> Self {
        Self::derive_with_labels(master_key, master_salt, 0x03, 0x04, 0x05)
    }

    fn compute_srtcp_tag(&self, auth_portion: &[u8]) -> Result<[u8; SRTP_TAG_LEN], TgCallsError> {
        let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(&self.auth_key)
            .map_err(|_| TgCallsError::SrtpAuthFailed)?;
        mac.update(auth_portion);
        let digest = mac.finalize().into_bytes();
        let mut tag = [0u8; SRTP_TAG_LEN];
        tag.copy_from_slice(&digest[..SRTP_TAG_LEN]);
        Ok(tag)
    }

    fn apply_aes128_cm(&self, ssrc: u32, index: u64, data: &mut [u8]) {
        let mut counter = [0u8; 16];
        counter[..SRTP_SALT_LEN].copy_from_slice(&self.salt);
        let ssrc_bytes = ssrc.to_be_bytes();
        for (dst, &src) in counter[4..8].iter_mut().zip(&ssrc_bytes) {
            *dst ^= src;
        }
        let idx_bytes = index.to_be_bytes();
        for (dst, &src) in counter[8..14].iter_mut().zip(&idx_bytes[2..8]) {
            *dst ^= src;
        }

        let mut keystream = [0u8; 16];
        let mut offset = 16usize;
        for byte in data {
            if offset == 16 {
                keystream = counter;
                self.cipher
                    .encrypt_block(GenericArray::from_mut_slice(&mut keystream));
                let next = u128::from_be_bytes(counter).wrapping_add(1);
                counter = next.to_be_bytes();
                offset = 0;
            }
            *byte ^= keystream[offset];
            offset += 1;
        }
        counter.zeroize();
        keystream.zeroize();
    }

    fn compute_tag(
        &self,
        auth_portion: &[u8],
        roc: u32,
    ) -> Result<[u8; SRTP_TAG_LEN], TgCallsError> {
        let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(&self.auth_key)
            .map_err(|_| TgCallsError::SrtpAuthFailed)?;
        mac.update(auth_portion);
        mac.update(&roc.to_be_bytes());
        let digest = mac.finalize().into_bytes();
        let mut tag = [0u8; SRTP_TAG_LEN];
        tag.copy_from_slice(&digest[..SRTP_TAG_LEN]);
        Ok(tag)
    }
}

impl Drop for SessionKeys {
    fn drop(&mut self) {
        self.cipher = Aes128::new(&GenericArray::default());
        let _ = black_box(&mut self.cipher);
        self.salt.zeroize();
        self.auth_key.zeroize();
    }
}

impl ZeroizeOnDrop for SessionKeys {}

#[derive(Debug, Clone, Copy)]
struct RxStreamState {
    ssrc: u32,
    roc: u32,
    s_l: u16,
    replay_mask: u64,
}

impl RxStreamState {
    fn estimate_index(&self, seq: u16) -> Option<(u32, u64)> {
        let roc = self.roc;
        let s_l = self.s_l;
        let v = if s_l < 0x8000 {
            if i32::from(seq) - i32::from(s_l) > 0x8000 {
                roc.checked_sub(1)?
            } else {
                roc
            }
        } else if i32::from(s_l) - 0x8000 > i32::from(seq) {
            roc.wrapping_add(1)
        } else {
            roc
        };
        let index = (u64::from(v) << 16) | u64::from(seq);
        let highest = (u64::from(roc) << 16) | u64::from(s_l);
        if index <= highest {
            let diff = highest - index;
            if diff >= 64 || ((self.replay_mask >> diff) & 1) != 0 {
                return None;
            }
        }
        Some((v, index))
    }

    fn record_valid(&mut self, est_roc: u32, seq: u16, est_index: u64) {
        let highest = (u64::from(self.roc) << 16) | u64::from(self.s_l);
        if est_index > highest {
            let shift = est_index - highest;
            self.replay_mask = if shift >= 64 {
                1
            } else {
                (self.replay_mask << shift) | 1
            };
            self.roc = est_roc;
            self.s_l = seq;
        } else {
            let diff = highest - est_index;
            if diff < 64 {
                self.replay_mask |= 1 << diff;
            }
        }
    }
}

/// RFC 3711 SRTP/SRTCP context supporting `SRTP_AES128_CM_SHA1_80` from DTLS-SRTP keying material.
pub struct SrtpContext {
    tx: SessionKeys,
    rx: SessionKeys,
    tx_rtcp: SessionKeys,
    rx_rtcp: SessionKeys,
    tx_streams: Vec<(u32, u64)>,
    tx_rtcp_index: u32,
    rx_streams: Vec<RxStreamState>,
}

impl fmt::Debug for SrtpContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SrtpContext")
            .field("tx_streams", &self.tx_streams.len())
            .field("rx_streams", &self.rx_streams.len())
            .finish_non_exhaustive()
    }
}

impl ZeroizeOnDrop for SrtpContext {}

impl SrtpContext {
    /// Derives send and receive SRTP/SRTCP session keys from DTLS-SRTP [`KeyingMaterial`].
    pub fn from_keying_material(
        km: &KeyingMaterial,
        profile: SrtpProfile,
        role: SrtpRole,
    ) -> Result<Self, TgCallsError> {
        if profile != SrtpProfile::AES128_CM_SHA1_80 {
            return Err(TgCallsError::UnsupportedSrtpProfile(profile.to_string()));
        }
        if km.len() != SRTP_KM_LEN_AES128_SHA1_80 {
            return Err(TgCallsError::InvalidKeyingMaterial {
                expected: SRTP_KM_LEN_AES128_SHA1_80,
                actual: km.len(),
            });
        }
        let mut client_key = Zeroizing::new([0u8; SRTP_KEY_LEN]);
        let mut server_key = Zeroizing::new([0u8; SRTP_KEY_LEN]);
        let mut client_salt = Zeroizing::new([0u8; SRTP_SALT_LEN]);
        let mut server_salt = Zeroizing::new([0u8; SRTP_SALT_LEN]);

        client_key.copy_from_slice(&km[0..16]);
        server_key.copy_from_slice(&km[16..32]);
        client_salt.copy_from_slice(&km[32..46]);
        server_salt.copy_from_slice(&km[46..60]);

        let (tx, rx, tx_rtcp, rx_rtcp) = match role {
            SrtpRole::Client => (
                SessionKeys::derive(&client_key, &client_salt),
                SessionKeys::derive(&server_key, &server_salt),
                SessionKeys::derive_rtcp(&client_key, &client_salt),
                SessionKeys::derive_rtcp(&server_key, &server_salt),
            ),
            SrtpRole::Server => (
                SessionKeys::derive(&server_key, &server_salt),
                SessionKeys::derive(&client_key, &client_salt),
                SessionKeys::derive_rtcp(&server_key, &server_salt),
                SessionKeys::derive_rtcp(&client_key, &client_salt),
            ),
        };

        Ok(Self {
            tx,
            rx,
            tx_rtcp,
            rx_rtcp,
            tx_streams: Vec::with_capacity(2),
            tx_rtcp_index: 0,
            rx_streams: Vec::with_capacity(2),
        })
    }

    /// Encrypts and authenticates an RTP packet for `payload` into a newly allocated SRTP frame.
    pub fn protect_rtp(
        &mut self,
        ssrc: u32,
        payload_type: u8,
        timestamp: u32,
        marker: RtpMarker,
        payload: &[u8],
    ) -> Result<Vec<u8>, TgCallsError> {
        self.protect_rtp_with_cvo(ssrc, payload_type, timestamp, marker, None, payload)
    }

    /// Encrypts and authenticates an RTP packet with an optional 1-byte RFC 5285 CVO extension
    /// `(ext_id, cvo_byte)` in the RTP header.
    pub fn protect_rtp_with_cvo(
        &mut self,
        ssrc: u32,
        payload_type: u8,
        timestamp: u32,
        marker: RtpMarker,
        cvo_ext: Option<(u8, u8)>,
        payload: &[u8],
    ) -> Result<Vec<u8>, TgCallsError> {
        let index = self.alloc_tx_index(ssrc)?;
        let roc = (index >> 16) as u32;
        let seq = index as u16;

        let ext_len = if cvo_ext.is_some_and(|(id, _)| (1..=14).contains(&id)) {
            8usize
        } else {
            0usize
        };
        let header_len = RTP_MIN_HEADER_LEN + ext_len;
        let mut packet = Vec::with_capacity(header_len + payload.len() + SRTP_TAG_LEN);
        if let Some((ext_id, cvo_byte)) = cvo_ext.filter(|(id, _)| (1..=14).contains(id)) {
            packet.push(0x90); // V=2, X=1
            packet
                .push(((u8::from(matches!(marker, RtpMarker::Set))) << 7) | (payload_type & 0x7F));
            packet.extend_from_slice(&seq.to_be_bytes());
            packet.extend_from_slice(&timestamp.to_be_bytes());
            packet.extend_from_slice(&ssrc.to_be_bytes());
            // RFC 5285 one-byte header extension (0xBEDE), length = 1 32-bit word.
            packet.extend_from_slice(&0xBEDE_u16.to_be_bytes());
            packet.extend_from_slice(&1_u16.to_be_bytes());
            packet.push((ext_id << 4) & 0xF0); // len-1 = 0 (1 byte payload)
            packet.push(cvo_byte);
            packet.push(0);
            packet.push(0);
            packet.extend_from_slice(payload);
        } else {
            encode_rtp(
                RtpPacket {
                    marker: matches!(marker, RtpMarker::Set),
                    payload_type,
                    seq,
                    timestamp,
                    ssrc,
                    header_len: RTP_MIN_HEADER_LEN,
                    extension: None,
                    payload,
                },
                &mut packet,
            );
        }
        self.tx
            .apply_aes128_cm(ssrc, index, &mut packet[header_len..]);
        let tag = self.tx.compute_tag(&packet, roc)?;
        packet.extend_from_slice(&tag);
        Ok(packet)
    }

    /// Authenticates and decrypts an incoming RFC 3711 SRTCP compound packet into `out`.
    pub fn unprotect_rtcp(&mut self, packet: &[u8], out: &mut Vec<u8>) -> Result<(), TgCallsError> {
        const SRTCP_TRAILER_LEN: usize = 4 + SRTP_TAG_LEN;
        if packet.len() < RTCP_MIN_HEADER_LEN + SRTCP_TRAILER_LEN {
            return Err(TgCallsError::InvalidRtp("SRTCP packet too short"));
        }
        let auth_len = packet.len() - SRTP_TAG_LEN;
        let auth_portion = &packet[..auth_len];
        let tag = &packet[auth_len..];
        let expected_tag = self.rx_rtcp.compute_srtcp_tag(auth_portion)?;
        if !constant_time_eq(&expected_tag, tag) {
            return Err(TgCallsError::SrtpAuthFailed);
        }
        let idx_start = auth_len - 4;
        let srtcp_word = u32::from_be_bytes([
            auth_portion[idx_start],
            auth_portion[idx_start + 1],
            auth_portion[idx_start + 2],
            auth_portion[idx_start + 3],
        ]);
        let encrypted = (srtcp_word & 0x8000_0000) != 0;
        let idx = srtcp_word & 0x7FFF_FFFF;
        let ssrc = u32::from_be_bytes([
            auth_portion[4],
            auth_portion[5],
            auth_portion[6],
            auth_portion[7],
        ]);
        out.clear();
        out.extend_from_slice(&auth_portion[..idx_start]);
        if encrypted && out.len() > RTCP_MIN_HEADER_LEN {
            self.rx_rtcp
                .apply_aes128_cm(ssrc, u64::from(idx), &mut out[RTCP_MIN_HEADER_LEN..]);
        }
        Ok(())
    }

    /// Encrypts and authenticates an RTCP packet into an RFC 3711 SRTCP frame.
    pub fn protect_rtcp(&mut self, rtcp: &[u8]) -> Result<Vec<u8>, TgCallsError> {
        if rtcp.len() < RTCP_MIN_HEADER_LEN {
            return Err(TgCallsError::InvalidRtp("RTCP packet shorter than 8 bytes"));
        }
        let ssrc = u32::from_be_bytes([rtcp[4], rtcp[5], rtcp[6], rtcp[7]]);
        let idx = self.tx_rtcp_index & 0x7FFF_FFFF;
        self.tx_rtcp_index = self.tx_rtcp_index.wrapping_add(1) & 0x7FFF_FFFF;

        let mut packet = Vec::with_capacity(rtcp.len() + 4 + SRTP_TAG_LEN);
        packet.extend_from_slice(rtcp);
        self.tx_rtcp
            .apply_aes128_cm(ssrc, u64::from(idx), &mut packet[RTCP_MIN_HEADER_LEN..]);
        let srtcp_index_word = 0x8000_0000_u32 | idx;
        packet.extend_from_slice(&srtcp_index_word.to_be_bytes());
        let tag = self.tx_rtcp.compute_srtcp_tag(&packet)?;
        packet.extend_from_slice(&tag);
        Ok(packet)
    }

    fn alloc_tx_index(&mut self, ssrc: u32) -> Result<u64, TgCallsError> {
        if let Some((_, idx)) = self.tx_streams.iter_mut().find(|(s, _)| *s == ssrc) {
            if *idx >= MAX_INDEX {
                return Err(TgCallsError::SrtpIndexExhausted);
            }
            let current = *idx;
            *idx += 1;
            return Ok(current);
        }
        if self.tx_streams.len() >= MAX_TX_STREAMS {
            self.tx_streams.remove(0);
        }
        self.tx_streams.push((ssrc, 1));
        Ok(0)
    }

    /// Authenticates, replay-checks, and decrypts an incoming SRTP datagram into `out`.
    ///
    /// RTCP datagrams (`PT` `192..=223`) return `Ok(UnprotectOutcome::RtcpIgnored)`.
    pub fn unprotect_rtp<'a>(
        &mut self,
        packet: &[u8],
        out: &'a mut Vec<u8>,
    ) -> Result<UnprotectOutcome<'a>, TgCallsError> {
        if is_rtcp_packet(packet) {
            return Ok(UnprotectOutcome::RtcpIgnored);
        }
        if packet.len() < RTP_MIN_HEADER_LEN + SRTP_TAG_LEN {
            return Err(TgCallsError::InvalidRtp("SRTP packet too short"));
        }
        let auth_len = packet.len() - SRTP_TAG_LEN;
        let auth_portion = &packet[..auth_len];
        let tag = &packet[auth_len..];
        let header_len = parse_rtp_header_len(auth_portion)?;
        let seq = u16::from_be_bytes([auth_portion[2], auth_portion[3]]);
        let ssrc = u32::from_be_bytes([
            auth_portion[8],
            auth_portion[9],
            auth_portion[10],
            auth_portion[11],
        ]);

        let stream_pos = self.rx_streams.iter().position(|s| s.ssrc == ssrc);
        let (est_roc, est_index) = match stream_pos {
            Some(pos) => self.rx_streams[pos]
                .estimate_index(seq)
                .ok_or(TgCallsError::SrtpReplay)?,
            None => (0, u64::from(seq)),
        };

        let expected_tag = self.rx.compute_tag(auth_portion, est_roc)?;
        if !constant_time_eq(&expected_tag, tag) {
            return Err(TgCallsError::SrtpAuthFailed);
        }

        if let Some(pos) = stream_pos {
            self.rx_streams[pos].record_valid(est_roc, seq, est_index);
        } else {
            if self.rx_streams.len() >= MAX_RX_STREAMS {
                self.rx_streams.remove(0);
            }
            self.rx_streams.push(RxStreamState {
                ssrc,
                roc: est_roc,
                s_l: seq,
                replay_mask: 1,
            });
        }

        out.clear();
        out.extend_from_slice(auth_portion);
        self.rx
            .apply_aes128_cm(ssrc, est_index, &mut out[header_len..]);
        let rtp = parse_rtp(out)?;
        Ok(UnprotectOutcome::Rtp(rtp))
    }
}

fn prf_derive(cipher: &Aes128, master_salt: &[u8; SRTP_SALT_LEN], label: u8, out: &mut [u8]) {
    let mut iv = [0u8; 16];
    iv[..SRTP_SALT_LEN].copy_from_slice(master_salt);
    iv[7] ^= label;

    let mut block_idx = 0u16;
    for chunk in out.chunks_mut(16) {
        iv[14..16].copy_from_slice(&block_idx.to_be_bytes());
        let mut block = iv;
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut block));
        chunk.copy_from_slice(&block[..chunk.len()]);
        block.zeroize();
        block_idx = block_idx.wrapping_add(1);
    }
    iv.zeroize();
}

#[cfg(test)]
#[path = "tests/cvo_rotation.rs"]
mod tests;
