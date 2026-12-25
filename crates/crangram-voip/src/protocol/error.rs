use crangram_crypto::CryptoError;
use crangram_tl::TlError;
use thiserror::Error;

use crate::audio::AudioPipeError;

/// Errors produced by VoIP signaling, key exchange, packet framing, or session transitions.
#[derive(Debug, Error)]
pub enum CallError {
    /// Cryptographic validation, DH key exchange, or encryption/decryption failed.
    #[error("crypto error: {0}")]
    Crypto(#[from] CryptoError),
    /// Opus codec, jitter buffer, or DSP pipeline error.
    #[error("audio error: {0}")]
    Audio(#[from] AudioPipeError),
    /// Telegram TL encoding or decoding error.
    #[error("tl error: {0}")]
    Tl(#[from] TlError),
    /// Operation is invalid in the current call state.
    #[error("invalid call state: {0}")]
    InvalidState(&'static str),
    /// Peer public key commitment hash or call key fingerprint did not match.
    #[error("key commitment or fingerprint mismatch")]
    HashMismatch,
    /// Received packet header, version, tag, length, or payload was malformed.
    #[error("invalid packet: {0}")]
    InvalidPacket(&'static str),
    /// No reflector or peer-to-peer endpoint is available for sending.
    #[error("no call endpoint available")]
    NoEndpoint,
}
