use thiserror::Error;

/// Errors returned by pure-Rust `tgcalls/v2` certificate, signaling, RTP/SRTP, and session logic.
#[derive(Debug, Error)]
pub enum TgCallsError {
    /// Failed to derive or encode the self-signed ECDSA P-256 certificate or PKCS#8 private key.
    #[error("certificate error: {0}")]
    Certificate(&'static str),
    /// Signaling ciphertext was too short to carry the `msg_key` and 4-byte sequence number.
    #[error("signaling packet too short")]
    SignalingTooShort,
    /// Signaling `msg_key` authentication failed in constant-time verification.
    #[error("signaling msg_key mismatch")]
    MsgKeyMismatch,
    /// Signaling packet sequence number (masked to 30 bits) was already seen in the replay window.
    #[error("replayed signaling packet sequence {0}")]
    ReplayedSignalingPacket(u32),
    /// Signaling JSON payload was malformed, invalid UTF-8, or missing required fields.
    #[error("invalid signaling json: {0}")]
    InvalidJson(String),
    /// RTP header or padding was truncated or invalid.
    #[error("invalid RTP packet: {0}")]
    InvalidRtp(&'static str),
    /// SRTP profile negotiated or supplied is not supported.
    #[error("unsupported SRTP profile: {0}")]
    UnsupportedSrtpProfile(String),
    /// SRTP keying material length did not match the selected profile.
    #[error("invalid SRTP keying material length: expected {expected}, got {actual}")]
    InvalidKeyingMaterial {
        /// Required keying material byte length.
        expected: usize,
        /// Provided keying material byte length.
        actual: usize,
    },
    /// SRTP authentication tag verification failed.
    #[error("SRTP authentication failed")]
    SrtpAuthFailed,
    /// SRTP packet failed replay protection or ROC estimation.
    #[error("SRTP replay or invalid packet index")]
    SrtpReplay,
    /// SRTP packet index reached the 48-bit wrap limit.
    #[error("SRTP packet index exhausted")]
    SrtpIndexExhausted,
    /// DTLS handshake or configuration failure.
    #[error("DTLS error: {0}")]
    Dtls(String),
    /// Peer DTLS leaf certificate did not match any `sha-256` fingerprint in `InitialSetup`.
    #[error("DTLS peer certificate fingerprint mismatch")]
    FingerprintMismatch,
    /// Call session has already disconnected or failed permanently.
    #[error("tgcalls session closed")]
    Closed,
    /// Audio encoder, decoder, jitter buffer, or DSP error.
    #[error(transparent)]
    Audio(#[from] crate::audio::AudioPipeError),
}
