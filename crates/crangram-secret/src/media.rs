//! Secret Chat encrypted media helpers and TL attachment builders.

use core::fmt;

use crangram_crypto::{decrypt_file_bytes, encrypt_file_bytes, encrypted_file_key_fingerprint};
use crangram_tl::secret::{
    enums::{DecryptedMessageMedia, DocumentAttribute},
    types::{
        DecryptedMessageMediaDocumentV143, DecryptedMessageMediaPhotoV45, DocumentAttributeAudioV46,
    },
};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::SecretError;

/// Encryption key, IV, fingerprint, and original size for a Secret Chat file attachment.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct EncryptedMediaMeta {
    /// 256-bit AES-256-IGE encryption key.
    pub key: [u8; 32],
    /// 256-bit AES-256-IGE initialization vector.
    pub iv: [u8; 32],
    /// 32-bit Telegram file key fingerprint derived from `MD5(key || iv)`.
    pub key_fingerprint: i32,
    /// Original unpadded plaintext file length in bytes.
    pub original_size: usize,
}

impl fmt::Debug for EncryptedMediaMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedMediaMeta")
            .field("key_fingerprint", &self.key_fingerprint)
            .field("original_size", &self.original_size)
            .finish_non_exhaustive()
    }
}

/// Thumbnail and full-resolution dimensions for a Secret Chat photo attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoDimensions<'a> {
    /// Inline JPEG thumbnail bytes.
    pub thumb: &'a [u8],
    /// Thumbnail width in pixels.
    pub thumb_w: i32,
    /// Thumbnail height in pixels.
    pub thumb_h: i32,
    /// Full photo width in pixels.
    pub width: i32,
    /// Full photo height in pixels.
    pub height: i32,
}

/// Thumbnail and metadata fields for a Layer 143 Secret Chat document attachment.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentDescriptor<'a> {
    /// Optional inline preview thumbnail bytes.
    pub thumb: &'a [u8],
    /// Thumbnail width in pixels.
    pub thumb_w: i32,
    /// Thumbnail height in pixels.
    pub thumb_h: i32,
    /// MIME type string (for example `"application/pdf"` or `"audio/ogg"`).
    pub mime_type: String,
    /// Document attributes describing filename, video size, sticker, or voice waveform.
    pub attributes: Vec<DocumentAttribute>,
    /// Caption text displayed with the document.
    pub caption: String,
}

/// Encrypts `plaintext` with AES-256-IGE and returns `(ciphertext, metadata)`.
#[must_use]
pub fn encrypt_secret_file(
    plaintext: &[u8],
    key: [u8; 32],
    iv: [u8; 32],
) -> (Vec<u8>, EncryptedMediaMeta) {
    let ciphertext = encrypt_file_bytes(&key, &iv, plaintext);
    let key_fingerprint = encrypted_file_key_fingerprint(&key, &iv);
    let meta = EncryptedMediaMeta {
        key,
        iv,
        key_fingerprint,
        original_size: plaintext.len(),
    };
    (ciphertext, meta)
}

/// Verifies `meta.key_fingerprint` and decrypts an AES-256-IGE Secret Chat file payload.
pub fn decrypt_secret_file(
    ciphertext: &[u8],
    meta: &EncryptedMediaMeta,
) -> Result<Vec<u8>, SecretError> {
    let expected = encrypted_file_key_fingerprint(&meta.key, &meta.iv);
    if expected != meta.key_fingerprint {
        return Err(SecretError::KeyFingerprintMismatch);
    }
    decrypt_file_bytes(&meta.key, &meta.iv, ciphertext, meta.original_size)
        .map_err(SecretError::Crypto)
}

/// Builds a Layer 45 `DecryptedMessageMedia::PhotoV45` attachment descriptor.
pub fn build_photo_media(
    meta: &EncryptedMediaMeta,
    dims: PhotoDimensions<'_>,
    caption: String,
) -> Result<DecryptedMessageMedia, SecretError> {
    let size = i32::try_from(meta.original_size)
        .map_err(|_| SecretError::SerializationError("photo size exceeds i32 limit"))?;
    Ok(DecryptedMessageMedia::PhotoV45(Box::new(
        DecryptedMessageMediaPhotoV45 {
            thumb: dims.thumb.to_vec(),
            thumb_w: dims.thumb_w,
            thumb_h: dims.thumb_h,
            w: dims.width,
            h: dims.height,
            size,
            key: meta.key.to_vec(),
            iv: meta.iv.to_vec(),
            caption,
        },
    )))
}

/// Builds a Layer 143 `DecryptedMessageMedia::DocumentV143` attachment descriptor (`i64` size).
pub fn build_document_media(
    meta: &EncryptedMediaMeta,
    desc: DocumentDescriptor<'_>,
) -> Result<DecryptedMessageMedia, SecretError> {
    let size = i64::try_from(meta.original_size)
        .map_err(|_| SecretError::SerializationError("document size exceeds i64 limit"))?;
    Ok(DecryptedMessageMedia::DocumentV143(Box::new(
        DecryptedMessageMediaDocumentV143 {
            thumb: desc.thumb.to_vec(),
            thumb_w: desc.thumb_w,
            thumb_h: desc.thumb_h,
            mime_type: desc.mime_type,
            size,
            key: meta.key.to_vec(),
            iv: meta.iv.to_vec(),
            attributes: desc.attributes,
            caption: desc.caption,
        },
    )))
}

/// Builds a Layer 46 voice-note `DocumentAttribute::AudioV46` with packed 5-bit waveform samples.
#[must_use]
pub fn build_voice_note_attribute(
    duration_secs: i32,
    waveform_samples: Option<&[u8]>,
) -> DocumentAttribute {
    let waveform = waveform_samples.map(encode_voice_waveform);
    DocumentAttribute::AudioV46(Box::new(DocumentAttributeAudioV46 {
        voice: true,
        duration: duration_secs,
        title: None,
        performer: None,
        waveform,
    }))
}

/// Builds a Layer 46 voice-note `DocumentAttribute::AudioV46` from already-packed 5-bit waveform bytes.
#[must_use]
pub fn build_voice_note_attribute_packed(
    duration_secs: i32,
    packed_waveform: Vec<u8>,
) -> DocumentAttribute {
    let waveform = if packed_waveform.is_empty() {
        None
    } else {
        Some(packed_waveform)
    };
    DocumentAttribute::AudioV46(Box::new(DocumentAttributeAudioV46 {
        voice: true,
        duration: duration_secs,
        title: None,
        performer: None,
        waveform,
    }))
}

/// Packs normalized 5-bit amplitude samples (`0..=31`) into Telegram's LSB-first waveform bytes.
#[must_use]
pub fn encode_voice_waveform(samples: &[u8]) -> Vec<u8> {
    let byte_len = (samples.len().saturating_mul(5)).div_ceil(8);
    let mut out = vec![0u8; byte_len];
    for (idx, &raw) in samples.iter().enumerate() {
        let sample = raw & 0x1f;
        let bit_pos = idx * 5;
        let byte_idx = bit_pos / 8;
        let shift = bit_pos % 8;
        out[byte_idx] |= sample << shift;
        if shift > 3 {
            out[byte_idx + 1] |= sample >> (8 - shift);
        }
    }
    out
}

/// Unpacks Telegram's LSB-first 5-bit voice waveform bytes into values in `0..=31`.
#[must_use]
pub fn decode_voice_waveform(packed: &[u8]) -> Vec<u8> {
    let count = (packed.len().saturating_mul(8)) / 5;
    let mut out = Vec::with_capacity(count);
    for idx in 0..count {
        let bit_pos = idx * 5;
        let byte_idx = bit_pos / 8;
        let shift = bit_pos % 8;
        let mut val = packed[byte_idx] >> shift;
        if shift > 3
            && let Some(&next) = packed.get(byte_idx + 1)
        {
            val |= next << (8 - shift);
        }
        out.push(val & 0x1f);
    }
    out
}
