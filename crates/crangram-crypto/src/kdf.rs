//! Hash primitives, MTProto 2.0 / Secret Chat / VoIP KDFs, and constant-time equality.

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

use crate::{CryptoError, ige};

const MIN_MTPROTO2_PADDING: usize = 12;
const MAX_MTPROTO2_PADDING: usize = 1024;
const BLOCK_SIZE: usize = 16;

/// Direction offset selector used by MTProto 2.0, Secret Chats, and VoIP KDFs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Client-to-server, originator-to-peer, or caller-to-callee (`x = 0`).
    ClientToServer,
    /// Server-to-client, peer-to-originator, or callee-to-caller (`x = 8`).
    ServerToClient,
}

impl Direction {
    const fn offset(self) -> usize {
        match self {
            Self::ClientToServer => 0,
            Self::ServerToClient => 8,
        }
    }
}

/// Computes the SHA-256 digest of `data`.
#[must_use]
pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// Computes the SHA-1 digest of `data`.
#[must_use]
pub fn sha1(data: &[u8]) -> [u8; 20] {
    Sha1::digest(data).into()
}

/// Computes the MD5 digest of `data`.
#[must_use]
pub fn md5(data: &[u8]) -> [u8; 16] {
    Md5::digest(data).into()
}

/// Computes the SHA-1 digest of an authorization key.
#[must_use]
pub fn auth_key_sha1(key: &[u8]) -> [u8; 20] {
    sha1(key)
}

/// Derives a 32-byte key from `password` and `salt` using PBKDF2-HMAC-SHA256.
#[must_use]
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(password, salt, iterations.max(1), &mut out);
    out
}

/// Compares two byte slices in constant time with respect to their contents.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Computes the 128-bit MTProto 2.0 `msg_key` for a padded plaintext payload.
#[must_use]
pub fn mtproto2_msg_key(
    auth_key: &[u8; 256],
    plaintext_with_padding: &[u8],
    dir: Direction,
) -> [u8; 16] {
    let x = dir.offset();
    let mut hasher = Sha256::new();
    hasher.update(&auth_key[88 + x..120 + x]);
    hasher.update(plaintext_with_padding);
    let digest = hasher.finalize();
    let mut msg_key = [0u8; 16];
    msg_key.copy_from_slice(&digest[8..24]);
    msg_key
}

/// Derives the MTProto 2.0 `(aes_key, aes_iv)` pair from `auth_key`, `msg_key`, and `dir`.
#[must_use]
pub fn mtproto2_derive_aes(
    auth_key: &[u8; 256],
    msg_key: &[u8; 16],
    dir: Direction,
) -> ([u8; 32], [u8; 32]) {
    let x = dir.offset();
    let mut hasher_a = Sha256::new();
    hasher_a.update(msg_key);
    hasher_a.update(&auth_key[x..x + 36]);
    let mut sha256_a: [u8; 32] = hasher_a.finalize().into();

    let mut hasher_b = Sha256::new();
    hasher_b.update(&auth_key[40 + x..76 + x]);
    hasher_b.update(msg_key);
    let mut sha256_b: [u8; 32] = hasher_b.finalize().into();

    let mut aes_key = [0u8; 32];
    aes_key[..8].copy_from_slice(&sha256_a[..8]);
    aes_key[8..24].copy_from_slice(&sha256_b[8..24]);
    aes_key[24..32].copy_from_slice(&sha256_a[24..32]);

    let mut aes_iv = [0u8; 32];
    aes_iv[..8].copy_from_slice(&sha256_b[..8]);
    aes_iv[8..24].copy_from_slice(&sha256_a[8..24]);
    aes_iv[24..32].copy_from_slice(&sha256_b[24..32]);

    sha256_a.zeroize();
    sha256_b.zeroize();
    (aes_key, aes_iv)
}

/// Pads and encrypts `plaintext_body` with MTProto 2.0 AES-256-IGE.
///
/// Chooses the largest padding length `pad_len` in `12..=1024` such that
/// `pad_len <= padding_entropy.len()` and `(plaintext_body.len() + pad_len) % 16 == 0`.
pub fn mtproto2_encrypt(
    auth_key: &[u8; 256],
    dir: Direction,
    plaintext_body: &[u8],
    padding_entropy: &[u8],
) -> Result<([u8; 16], Vec<u8>), CryptoError> {
    let min_pad = min_padding_len(plaintext_body.len());
    if padding_entropy.len() < min_pad {
        return Err(CryptoError::InvalidPadding);
    }
    let capped = padding_entropy.len().min(MAX_MTPROTO2_PADDING);
    let pad_len = min_pad + ((capped - min_pad) / BLOCK_SIZE) * BLOCK_SIZE;

    let mut buf = Vec::with_capacity(plaintext_body.len() + pad_len);
    buf.extend_from_slice(plaintext_body);
    buf.extend_from_slice(&padding_entropy[..pad_len]);

    let msg_key = mtproto2_msg_key(auth_key, &buf, dir);
    let (mut aes_key, mut aes_iv) = mtproto2_derive_aes(auth_key, &msg_key, dir);
    ige::ige_encrypt_aligned(&aes_key, &aes_iv, &mut buf);
    aes_key.zeroize();
    aes_iv.zeroize();
    Ok((msg_key, buf))
}

/// Decrypts `ciphertext` with MTProto 2.0 AES-256-IGE and verifies `msg_key` in constant time.
pub fn mtproto2_decrypt(
    auth_key: &[u8; 256],
    dir: Direction,
    msg_key: &[u8; 16],
    ciphertext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(BLOCK_SIZE) {
        return Err(CryptoError::InvalidLength);
    }
    let (mut aes_key, mut aes_iv) = mtproto2_derive_aes(auth_key, msg_key, dir);
    let mut plaintext = ciphertext.to_vec();
    ige::ige_decrypt_aligned(&aes_key, &aes_iv, &mut plaintext);
    aes_key.zeroize();
    aes_iv.zeroize();

    let expected = mtproto2_msg_key(auth_key, &plaintext, dir);
    if !constant_time_eq(&expected, msg_key) {
        plaintext.zeroize();
        return Err(CryptoError::MsgKeyMismatch);
    }
    Ok(plaintext)
}

/// Computes the legacy MTProto 1.0 / Secret Chat v1 `msg_key`.
#[must_use]
pub fn secret_msg_key_v1(plaintext_with_padding: &[u8]) -> [u8; 16] {
    let digest = sha1(plaintext_with_padding);
    let mut msg_key = [0u8; 16];
    msg_key.copy_from_slice(&digest[4..20]);
    msg_key
}

/// Derives the legacy MTProto 1.0 / Secret Chat v1 `(aes_key, aes_iv)` pair.
#[must_use]
pub fn secret_kdf_v1(
    auth_key: &[u8; 256],
    msg_key: &[u8; 16],
    dir: Direction,
) -> ([u8; 32], [u8; 32]) {
    let x = dir.offset();
    let mut ha = Sha1::new();
    ha.update(msg_key);
    ha.update(&auth_key[x..32 + x]);
    let mut sha1_a: [u8; 20] = ha.finalize().into();

    let mut hb = Sha1::new();
    hb.update(&auth_key[32 + x..48 + x]);
    hb.update(msg_key);
    hb.update(&auth_key[48 + x..64 + x]);
    let mut sha1_b: [u8; 20] = hb.finalize().into();

    let mut hc = Sha1::new();
    hc.update(&auth_key[64 + x..96 + x]);
    hc.update(msg_key);
    let mut sha1_c: [u8; 20] = hc.finalize().into();

    let mut hd = Sha1::new();
    hd.update(msg_key);
    hd.update(&auth_key[96 + x..128 + x]);
    let mut sha1_d: [u8; 20] = hd.finalize().into();

    let mut aes_key = [0u8; 32];
    aes_key[..8].copy_from_slice(&sha1_a[..8]);
    aes_key[8..20].copy_from_slice(&sha1_b[8..20]);
    aes_key[20..32].copy_from_slice(&sha1_c[4..16]);

    let mut aes_iv = [0u8; 32];
    aes_iv[..12].copy_from_slice(&sha1_a[8..20]);
    aes_iv[12..20].copy_from_slice(&sha1_b[..8]);
    aes_iv[20..24].copy_from_slice(&sha1_c[16..20]);
    aes_iv[24..32].copy_from_slice(&sha1_d[..8]);

    sha1_a.zeroize();
    sha1_b.zeroize();
    sha1_c.zeroize();
    sha1_d.zeroize();
    (aes_key, aes_iv)
}

/// Computes the Secret Chat v2 `msg_key` (`x = 0` originator->peer, `x = 8` peer->originator).
#[must_use]
pub fn secret_msg_key_v2(
    auth_key: &[u8; 256],
    plaintext_with_padding: &[u8],
    dir: Direction,
) -> [u8; 16] {
    mtproto2_msg_key(auth_key, plaintext_with_padding, dir)
}

/// Derives the Secret Chat v2 `(aes_key, aes_iv)` pair.
#[must_use]
pub fn secret_kdf_v2(
    auth_key: &[u8; 256],
    msg_key: &[u8; 16],
    dir: Direction,
) -> ([u8; 32], [u8; 32]) {
    mtproto2_derive_aes(auth_key, msg_key, dir)
}

/// Computes the VoIP Call Protocol v2 `msg_key` (`x = 0` caller->callee, `x = 8` callee->caller).
#[must_use]
pub fn voip_msg_key(
    auth_key: &[u8; 256],
    plaintext_with_padding: &[u8],
    dir: Direction,
) -> [u8; 16] {
    mtproto2_msg_key(auth_key, plaintext_with_padding, dir)
}

/// Derives the VoIP Call Protocol v2 `(aes_key, aes_iv)` pair.
#[must_use]
pub fn voip_derive_aes(
    auth_key: &[u8; 256],
    msg_key: &[u8; 16],
    dir: Direction,
) -> ([u8; 32], [u8; 32]) {
    mtproto2_derive_aes(auth_key, msg_key, dir)
}

const fn min_padding_len(body_len: usize) -> usize {
    let rem = body_len % BLOCK_SIZE;
    let align = if rem == 0 { 0 } else { BLOCK_SIZE - rem };
    if align < MIN_MTPROTO2_PADDING {
        align + BLOCK_SIZE
    } else {
        align
    }
}
