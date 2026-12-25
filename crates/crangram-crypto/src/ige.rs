//! AES-256-IGE (Infinite Garble Extension) block mode used by MTProto 2.0.

use aes::{
    Aes256,
    cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray},
};
use zeroize::Zeroize;

use crate::CryptoError;

const BLOCK_SIZE: usize = 16;

/// Encrypts `plaintext` with AES-256-IGE using `iv = c_0 || p_0`.
///
/// Requires `plaintext.len()` to be a multiple of 16 bytes.
pub fn aes256_ige_encrypt(
    key: &[u8; 32],
    iv: &[u8; 32],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if !plaintext.len().is_multiple_of(BLOCK_SIZE) {
        return Err(CryptoError::InvalidLength);
    }
    let mut buf = plaintext.to_vec();
    ige_encrypt_aligned(key, iv, &mut buf);
    Ok(buf)
}

/// Decrypts `ciphertext` with AES-256-IGE using `iv = c_0 || p_0`.
///
/// Requires `ciphertext.len()` to be a multiple of 16 bytes.
pub fn aes256_ige_decrypt(
    key: &[u8; 32],
    iv: &[u8; 32],
    ciphertext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if !ciphertext.len().is_multiple_of(BLOCK_SIZE) {
        return Err(CryptoError::InvalidLength);
    }
    let mut buf = ciphertext.to_vec();
    ige_decrypt_aligned(key, iv, &mut buf);
    Ok(buf)
}

/// Encrypts `buf` in place with AES-256-IGE using `iv = c_0 || p_0`.
///
/// Requires `buf.len()` to be a multiple of 16 bytes.
pub fn aes256_ige_encrypt_in_place(
    key: &[u8; 32],
    iv: &[u8; 32],
    buf: &mut [u8],
) -> Result<(), CryptoError> {
    if !buf.len().is_multiple_of(BLOCK_SIZE) {
        return Err(CryptoError::InvalidLength);
    }
    ige_encrypt_aligned(key, iv, buf);
    Ok(())
}

/// Decrypts `buf` in place with AES-256-IGE using `iv = c_0 || p_0`.
///
/// Requires `buf.len()` to be a multiple of 16 bytes.
pub fn aes256_ige_decrypt_in_place(
    key: &[u8; 32],
    iv: &[u8; 32],
    buf: &mut [u8],
) -> Result<(), CryptoError> {
    if !buf.len().is_multiple_of(BLOCK_SIZE) {
        return Err(CryptoError::InvalidLength);
    }
    ige_decrypt_aligned(key, iv, buf);
    Ok(())
}

pub(crate) fn ige_encrypt_aligned(key: &[u8; 32], iv: &[u8; 32], buf: &mut [u8]) {
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut prev_c = [0u8; BLOCK_SIZE];
    let mut prev_p = [0u8; BLOCK_SIZE];
    prev_c.copy_from_slice(&iv[..BLOCK_SIZE]);
    prev_p.copy_from_slice(&iv[BLOCK_SIZE..]);

    let mut plain_block = [0u8; BLOCK_SIZE];
    let mut work = [0u8; BLOCK_SIZE];
    let (chunks, _) = buf.as_chunks_mut::<BLOCK_SIZE>();
    for chunk in chunks {
        plain_block = *chunk;
        xor_block(&mut work, &plain_block, &prev_c);
        cipher.encrypt_block(GenericArray::from_mut_slice(&mut work));
        xor_block(chunk, &work, &prev_p);
        prev_c = *chunk;
        prev_p = plain_block;
    }

    prev_c.zeroize();
    prev_p.zeroize();
    plain_block.zeroize();
    work.zeroize();
}

pub(crate) fn ige_decrypt_aligned(key: &[u8; 32], iv: &[u8; 32], buf: &mut [u8]) {
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut prev_c = [0u8; BLOCK_SIZE];
    let mut prev_p = [0u8; BLOCK_SIZE];
    prev_c.copy_from_slice(&iv[..BLOCK_SIZE]);
    prev_p.copy_from_slice(&iv[BLOCK_SIZE..]);

    let mut cipher_block = [0u8; BLOCK_SIZE];
    let mut work = [0u8; BLOCK_SIZE];
    let (chunks, _) = buf.as_chunks_mut::<BLOCK_SIZE>();
    for chunk in chunks {
        cipher_block = *chunk;
        xor_block(&mut work, &cipher_block, &prev_p);
        cipher.decrypt_block(GenericArray::from_mut_slice(&mut work));
        xor_block(chunk, &work, &prev_c);
        prev_p = *chunk;
        prev_c = cipher_block;
    }

    prev_c.zeroize();
    prev_p.zeroize();
    cipher_block.zeroize();
    work.zeroize();
}

fn xor_block(dst: &mut [u8; BLOCK_SIZE], a: &[u8; BLOCK_SIZE], b: &[u8; BLOCK_SIZE]) {
    for ((out, x), y) in dst.iter_mut().zip(a.iter()).zip(b.iter()) {
        *out = *x ^ *y;
    }
}
