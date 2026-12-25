//! Error types returned by the sans-I/O MTProto 2.0 engine.

use crangram_crypto::CryptoError;
use crangram_tl::TlError;
use thiserror::Error;

use crate::rpc_error::RpcErrorInfo;

/// Errors produced by MTProto framing, handshake, cryptography, and session handling.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MtprotoError {
    /// TL serialization, deserialization, or gzip decompression failed.
    #[error("TL error: {0}")]
    Tl(#[from] TlError),
    /// Cryptographic primitive or key validation failed.
    #[error("crypto error: {0}")]
    Crypto(#[from] CryptoError),
    /// Transport framing error or server-reported negative transport error code.
    #[error("transport error: {0}")]
    Transport(String),
    /// MTProto envelope or session invariant violation.
    #[error("protocol error: {0}")]
    Protocol(String),
    /// Server rejected an outgoing message with `bad_msg_notification`.
    #[error("bad message {bad_msg_id}: error code {error_code}")]
    BadMsg {
        /// Server MTProto error code.
        error_code: i32,
        /// Rejected client message identifier.
        bad_msg_id: i64,
    },
    /// Server returned a TL `rpc_error` for a request.
    #[error("{0}")]
    RpcError(RpcErrorInfo),
    /// Operation requires an authorization key that has not been negotiated yet.
    #[error("authorization key is missing")]
    AuthKeyMissing,
    /// Authorization key exchange failed validation or was rejected by the server.
    #[error("auth key handshake failed: {0}")]
    HandshakeFailed(String),
    /// Method was called in an invalid state machine phase.
    #[error("invalid MTProto state: {0}")]
    InvalidState(&'static str),
}
