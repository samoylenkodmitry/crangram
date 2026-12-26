mod cert;
mod error;
mod rtp_srtp;
mod session;
mod signaling;

pub use cert::{generate_self_signed_cert, sha256_fingerprint_colon_hex, verify_cert_fingerprint};
pub use error::TgCallsError;
pub use rtp_srtp::{
    OPUS_CLOCK_RATE, OPUS_FRAME_SAMPLES, OPUS_PAYLOAD_TYPE, RtpMarker, RtpPacket, SrtpContext,
    SrtpRole, UnprotectOutcome, encode_rtp, is_rtcp_packet, parse_rtp,
};
pub use session::{TgCallsConfig, TgCallsOutput, TgCallsSession, WebRtcIceServer};
pub use signaling::{
    DtlsFingerprint, InitialSetup, MediaContent, MediaState, PayloadType, RtpExtension,
    SignalingCrypto, SignalingMessage, decode_signaling_message, encode_signaling_message,
};
