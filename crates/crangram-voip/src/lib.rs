//! Pure-Rust Telegram VoIP engine.

#![deny(unsafe_code)]
#![deny(missing_docs)]

/// Signed Telegram conference membership and authenticated packets.
pub mod conference;

/// Audio codec, Ogg voice-note container, resampling, jitter buffer, and speech DSP.
pub mod audio;

/// Sans-I/O VoIP signaling, Diffie-Hellman call crypto, packet framing, endpoints, and session.
pub mod protocol;

/// Pure-Rust `tgcalls/v2` + WebRTC (ICE, DTLS-SRTP, RTP/Opus) interoperability session.
pub mod tgcalls;
