//! Unified error type for `crangram-client`.

use crangram_crypto::CryptoError;
use crangram_mtproto::MtprotoError;
use crangram_secret::SecretError;
use crangram_tl::TlError;
use crangram_voip::{audio::AudioPipeError, protocol::CallError};
use cranpose_services::{BlobStoreError, SocketError};
use thiserror::Error;

/// Errors returned by `crangram-client` transport, storage, crypto, media, and audio operations.
#[derive(Debug, Error)]
pub enum ClientError {
    /// Non-blocking TCP/UDP/DNS socket error.
    #[error("socket error: {0}")]
    Socket(#[from] SocketError),
    /// Durable blob store error.
    #[error("storage error: {0}")]
    Storage(#[from] BlobStoreError),
    /// The folder of media files cannot be opened.
    #[error("media folder error: {0}")]
    MediaFolder(String),
    /// Platform secure entropy failure.
    #[error("entropy unavailable: {0}")]
    Entropy(String),
    /// MTProto framing, handshake, or session error.
    #[error("MTProto error: {0}")]
    Mtproto(#[from] MtprotoError),
    /// TL serialization or deserialization error.
    #[error("TL codec error: {0}")]
    Tl(#[from] TlError),
    /// Pure-Rust cryptography error.
    #[error("crypto error: {0}")]
    Crypto(#[from] CryptoError),
    /// Secret Chat E2E protocol error.
    #[error("secret chat error: {0}")]
    Secret(#[from] SecretError),
    /// VoIP signaling or media protocol error.
    #[error("VoIP error: {0}")]
    Voip(#[from] CallError),
    /// Opus / Ogg / resampling audio pipeline error.
    #[error("audio pipeline error: {0}")]
    Audio(#[from] AudioPipeError),
    /// Platform microphone or speaker device error.
    #[error("audio device error: {0}")]
    AudioDevice(String),
    /// Server-returned TL `rpc_error`.
    #[error("RPC error {code}: {message}")]
    Rpc {
        /// Numeric Telegram error code.
        code: i32,
        /// Telegram error identifier string.
        message: String,
    },
    /// Operation is invalid in the current client state.
    #[error("invalid client state: {0}")]
    InvalidState(&'static str),
    /// Requested capability or TL variant is not supported yet.
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
}
