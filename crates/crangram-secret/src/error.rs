//! Error types for Telegram Secret Chats end-to-end encryption and persistence.

use crangram_crypto::CryptoError;
use crangram_tl::TlError;
use thiserror::Error;

/// Errors returned by `crangram-secret` operations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SecretError {
    /// Failed to encode or decode a TL message payload.
    #[error("TL codec error: {0}")]
    Tl(#[from] TlError),
    /// Cryptographic validation, key derivation, or cipher operation failed.
    #[error("cryptographic error: {0}")]
    Crypto(#[from] CryptoError),
    /// An operation was called in a chat state that does not permit it.
    #[error("invalid secret chat state: {0}")]
    InvalidState(&'static str),
    /// The key fingerprint did not match the derived or active shared key.
    #[error("key fingerprint mismatch")]
    KeyFingerprintMismatch,
    /// An incoming encrypted message violated sequence-number parity or ordering.
    #[error("sequence number violation: expected {expected}, got {got}")]
    SeqNoViolation {
        /// Expected incoming sequence number.
        expected: i32,
        /// Sequence number received from the peer.
        got: i32,
    },
    /// The secret chat has been discarded and its key material has been zeroized.
    #[error("secret chat discarded")]
    ChatDiscarded,
    /// A conflicting or invalid PFS rekeying state transition occurred.
    #[error("rekey conflict")]
    RekeyConflict,
    /// Binary store encoding or decoding failed.
    #[error("serialization error: {0}")]
    SerializationError(&'static str),
}
