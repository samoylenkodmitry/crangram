use thiserror::Error;

/// Errors produced by the audio codec, container, resampling, or framing pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AudioPipeError {
    /// Opus encoder or decoder error.
    #[error("codec error: {0}")]
    Codec(String),
    /// Invalid or unsupported Ogg Opus stream.
    #[error("invalid ogg stream: {0}")]
    InvalidOgg(String),
    /// Sample rate or channel configuration is unsupported.
    #[error("invalid sample rate")]
    InvalidSampleRate,
    /// Packet exceeds the maximum allowed Opus packet size.
    #[error("frame too large")]
    FrameTooLarge,
}
