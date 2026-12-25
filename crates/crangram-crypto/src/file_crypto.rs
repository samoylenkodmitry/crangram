//! Secret Chat encrypted file helpers using AES-256-IGE and MD5 key fingerprints.

use crate::{CryptoError, ige, kdf};

const BLOCK_SIZE: usize = 16;

/// Computes the 32-bit key fingerprint for an encrypted Secret Chat file.
#[must_use]
pub fn encrypted_file_key_fingerprint(key: &[u8; 32], iv: &[u8; 32]) -> i32 {
    let mut combined = [0u8; 64];
    combined[..32].copy_from_slice(key);
    combined[32..].copy_from_slice(iv);
    let digest = kdf::md5(&combined);
    let lo = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]);
    let hi = u32::from_le_bytes([digest[4], digest[5], digest[6], digest[7]]);
    (lo ^ hi).cast_signed()
}

/// Pads `plaintext` with trailing zeros to a 16-byte boundary and encrypts it with AES-256-IGE.
#[must_use]
pub fn encrypt_file_bytes(key: &[u8; 32], iv: &[u8; 32], plaintext: &[u8]) -> Vec<u8> {
    let rem = plaintext.len() % BLOCK_SIZE;
    let pad_len = if rem == 0 { 0 } else { BLOCK_SIZE - rem };
    let mut buf = Vec::with_capacity(plaintext.len() + pad_len);
    buf.extend_from_slice(plaintext);
    buf.resize(plaintext.len() + pad_len, 0);
    ige::ige_encrypt_aligned(key, iv, &mut buf);
    buf
}

/// Decrypts an AES-256-IGE encrypted file payload and truncates it to `original_len`.
pub fn decrypt_file_bytes(
    key: &[u8; 32],
    iv: &[u8; 32],
    ciphertext: &[u8],
    original_len: usize,
) -> Result<Vec<u8>, CryptoError> {
    if !ciphertext.len().is_multiple_of(BLOCK_SIZE) || original_len > ciphertext.len() {
        return Err(CryptoError::InvalidLength);
    }
    let mut buf = ciphertext.to_vec();
    ige::ige_decrypt_aligned(key, iv, &mut buf);
    buf.truncate(original_len);
    Ok(buf)
}
