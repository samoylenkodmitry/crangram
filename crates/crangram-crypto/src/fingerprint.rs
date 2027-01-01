//! Secret Chat key visualization, 12x12 identicon grid, hex formatting, and VoIP emoji fingerprints.

use core::fmt::Write;

use sha2::{Digest, Sha256};

use crate::{emoji_table::EMOJI_TABLE, kdf};

/// Returns the 64-bit Secret Chat key fingerprint (`SHA-1(key)[12..20]` little-endian).
#[must_use]
pub fn secret_key_fingerprint(key: &[u8; 256]) -> i64 {
    let digest = kdf::sha1(key);
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&digest[12..20]);
    i64::from_le_bytes(raw)
}

/// Computes the 36-byte Secret Chat key visualization (`SHA-1(key)[0..16] || SHA-256(key || g_a)[0..20]`).
#[must_use]
pub fn secret_key_visualization(key: &[u8; 256], g_a: &[u8]) -> [u8; 36] {
    let sha1_digest = kdf::sha1(key);
    let sha256_digest = hash_key_and_ga(key, g_a);
    let mut out = [0u8; 36];
    out[..16].copy_from_slice(&sha1_digest[..16]);
    out[16..].copy_from_slice(&sha256_digest[..20]);
    out
}

/// Builds the 12x12 Secret Chat identicon grid with color indices in `0..=3`.
#[must_use]
pub fn identicon_grid(key: &[u8; 256], g_a: &[u8]) -> [[u8; 12]; 12] {
    let data = secret_key_visualization(key, g_a);
    let mut grid = [[0u8; 12]; 12];
    let mut bit_offset = 0usize;
    for row in &mut grid {
        for cell in row.iter_mut() {
            *cell = (data[bit_offset / 8] >> (bit_offset % 8)) & 0x03;
            bit_offset += 2;
        }
    }
    grid
}

/// Formats `bytes` as lowercase hex separated into space-delimited 2-byte groups.
#[must_use]
pub fn format_hex_fingerprint(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2 + bytes.len() / 2);
    for (idx, byte) in bytes.iter().enumerate() {
        if idx > 0 && idx.is_multiple_of(2) {
            out.push(' ');
        }
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Computes the 4-emoji VoIP call verification fingerprint using Telegram's 333-emoji table.
#[must_use]
pub fn voip_emoji_fingerprint(key: &[u8; 256], g_a: &[u8]) -> [&'static str; 4] {
    call_emoji_from_digest(&hash_key_and_ga(key, g_a))
}

/// Maps a verified call's 32-byte digest to the four Telegram verification symbols.
#[must_use]
pub fn call_emoji_from_digest(digest: &[u8; 32]) -> [&'static str; 4] {
    let mut emojis = [""; 4];
    let emoji_count = EMOJI_TABLE.len() as u64;
    let (chunks, _) = digest.as_chunks::<8>();
    for (slot, chunk) in emojis.iter_mut().zip(chunks) {
        let value = u64::from_be_bytes([
            chunk[0] & 0x7f,
            chunk[1],
            chunk[2],
            chunk[3],
            chunk[4],
            chunk[5],
            chunk[6],
            chunk[7],
        ]);
        let index = (value % emoji_count) as usize;
        *slot = EMOJI_TABLE[index];
    }
    emojis
}

fn hash_key_and_ga(key: &[u8; 256], g_a: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(key);
    hasher.update(g_a);
    hasher.finalize().into()
}
