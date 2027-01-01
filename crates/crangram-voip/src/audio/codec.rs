use opus_pure::{Application, OpusDecoder, OpusEncoder};

use crate::audio::AudioPipeError;

/// Canonical Opus sample rate used across VoIP frames and Ogg voice notes.
pub const OPUS_SAMPLE_RATE: u32 = 48_000;

/// Number of mono samples in a single 20 ms Opus frame at 48 kHz.
pub const FRAME_SAMPLES_20MS: usize = 960;

/// Maximum single-frame Opus payload size in bytes.
pub const MAX_OPUS_PACKET: usize = 1275;

const MIN_BITRATE_BPS: i32 = 500;
const MAX_BITRATE_BPS: i32 = 300_000;
const DEFAULT_VOIP_BITRATE_BPS: i32 = 32_000;
const DEFAULT_VOIP_COMPLEXITY: i32 = 5;
const DEFAULT_PACKET_LOSS_PERC: i32 = 5;
const LOSS_DECAY_PER_FRAME: f32 = 0.72;
const MAX_PLC_FRAMES: u32 = 16;

/// Mono 48 kHz VoIP Opus encoder.
#[derive(Debug)]
pub struct VoiceEncoder {
    inner: OpusEncoder,
}

impl VoiceEncoder {
    /// Creates a new mono 48 kHz VoIP encoder configured with in-band FEC.
    pub fn new() -> Result<Self, AudioPipeError> {
        let mut inner = OpusEncoder::new(OPUS_SAMPLE_RATE as i32, 1, Application::Voip)
            .map_err(|err| AudioPipeError::Codec(err.to_string()))?;
        inner.bitrate_bps = DEFAULT_VOIP_BITRATE_BPS;
        inner.complexity = DEFAULT_VOIP_COMPLEXITY;
        inner.use_inband_fec = true;
        inner.packet_loss_perc = DEFAULT_PACKET_LOSS_PERC;
        Ok(Self { inner })
    }

    /// Number of leading samples to trim at 48 kHz when muxing a recording.
    #[must_use]
    pub fn lookahead(&self) -> usize {
        self.inner.lookahead()
    }

    /// Sets the target bitrate in bits per second, clamped to Opus's valid mono range.
    pub fn set_bitrate_bps(&mut self, bps: i32) {
        self.inner.bitrate_bps = bps.clamp(MIN_BITRATE_BPS, MAX_BITRATE_BPS);
    }

    /// Sets encoder computational complexity, clamped to `0..=10`.
    pub fn set_complexity(&mut self, complexity: i32) {
        self.inner.complexity = complexity.clamp(0, 10);
    }

    /// Encodes one 20 ms mono frame (`960` samples) into `out`, returning written byte count.
    pub fn encode_frame(
        &mut self,
        pcm_960: &[f32],
        out: &mut [u8],
    ) -> Result<usize, AudioPipeError> {
        if pcm_960.len() != FRAME_SAMPLES_20MS {
            return Err(AudioPipeError::Codec(format!(
                "expected {FRAME_SAMPLES_20MS} PCM samples, got {}",
                pcm_960.len()
            )));
        }
        let budget = out.len().min(MAX_OPUS_PACKET);
        let written = self
            .inner
            .encode(pcm_960, FRAME_SAMPLES_20MS, &mut out[..budget])
            .map_err(|err| AudioPipeError::Codec(err.to_string()))?;
        if written > MAX_OPUS_PACKET {
            return Err(AudioPipeError::FrameTooLarge);
        }
        Ok(written)
    }

    /// Resets encoder coding state while preserving configured parameters.
    pub fn reset(&mut self) {
        if let Err(err) = self.inner.reset_state() {
            log::warn!("voice encoder reset failed: {err}");
        }
    }
}

/// Mono 48 kHz VoIP Opus decoder with smooth exponential packet-loss concealment.
#[derive(Debug)]
pub struct VoiceDecoder {
    inner: OpusDecoder,
    last_frame: [f32; FRAME_SAMPLES_20MS],
    has_frame: bool,
    loss_streak: u32,
}

impl VoiceDecoder {
    /// Creates a new mono 48 kHz Opus decoder.
    pub fn new() -> Result<Self, AudioPipeError> {
        let inner = OpusDecoder::new(OPUS_SAMPLE_RATE as i32, 1)
            .map_err(|err| AudioPipeError::Codec(err.to_string()))?;
        Ok(Self {
            inner,
            last_frame: [0.0; FRAME_SAMPLES_20MS],
            has_frame: false,
            loss_streak: 0,
        })
    }

    /// Decodes a single Opus packet into `out_960`, returning decoded sample count.
    pub fn decode_frame(
        &mut self,
        packet: &[u8],
        out_960: &mut [f32],
    ) -> Result<usize, AudioPipeError> {
        self.validate_decode_args(packet, out_960)?;
        let produced = self
            .inner
            .decode(
                packet,
                FRAME_SAMPLES_20MS,
                &mut out_960[..FRAME_SAMPLES_20MS],
            )
            .map_err(|err| AudioPipeError::Codec(err.to_string()))?;
        self.record_frame(&out_960[..produced]);
        Ok(produced)
    }

    // Group Opus packets can carry up to 120 ms (RFC 6716 section 3.2).
    pub(crate) fn decode_packet(
        &mut self,
        packet: &[u8],
        out: &mut [f32],
    ) -> Result<usize, AudioPipeError> {
        self.validate_decode_args(packet, out)?;
        let produced = self
            .inner
            .decode(packet, out.len(), out)
            .map_err(|err| AudioPipeError::Codec(err.to_string()))?;
        self.record_frame(&out[produced.saturating_sub(FRAME_SAMPLES_20MS)..produced]);
        Ok(produced)
    }

    /// Recovers a missing frame using in-band FEC carried inside `next_packet`.
    pub fn decode_fec(
        &mut self,
        next_packet: &[u8],
        out_960: &mut [f32],
    ) -> Result<usize, AudioPipeError> {
        self.validate_decode_args(next_packet, out_960)?;
        let produced = self
            .inner
            .decode_fec(
                next_packet,
                FRAME_SAMPLES_20MS,
                &mut out_960[..FRAME_SAMPLES_20MS],
            )
            .map_err(|err| AudioPipeError::Codec(err.to_string()))?;
        self.record_frame(&out_960[..produced]);
        Ok(produced)
    }

    /// Fills `out_960` with an exponentially faded copy of the last decoded frame.
    pub fn conceal_loss(&mut self, out_960: &mut [f32]) {
        if !self.has_frame || self.loss_streak >= MAX_PLC_FRAMES {
            out_960.fill(0.0);
            self.loss_streak = self.loss_streak.saturating_add(1);
            return;
        }

        let start_gain = LOSS_DECAY_PER_FRAME.powi(self.loss_streak as i32);
        let step = LOSS_DECAY_PER_FRAME.powf(1.0 / FRAME_SAMPLES_20MS as f32);
        let mut gain = start_gain;

        let copy_len = out_960.len().min(FRAME_SAMPLES_20MS);
        for (dst, &src) in out_960[..copy_len]
            .iter_mut()
            .zip(&self.last_frame[..copy_len])
        {
            *dst = src * gain;
            gain *= step;
        }
        if out_960.len() > copy_len {
            out_960[copy_len..].fill(0.0);
        }
        self.loss_streak = self.loss_streak.saturating_add(1);
    }

    /// Resets decoder coding state and concealment history without allocating.
    pub fn reset(&mut self) {
        if let Err(err) = self.inner.reset_state() {
            log::warn!("voice decoder reset failed: {err}");
        }
        self.last_frame.fill(0.0);
        self.has_frame = false;
        self.loss_streak = 0;
    }

    fn validate_decode_args(&self, packet: &[u8], out_960: &[f32]) -> Result<(), AudioPipeError> {
        if packet.len() > MAX_OPUS_PACKET {
            return Err(AudioPipeError::FrameTooLarge);
        }
        if packet.is_empty() {
            return Err(AudioPipeError::Codec(
                "empty packet passed to decoder; use conceal_loss for missing frames".to_owned(),
            ));
        }
        if out_960.len() < FRAME_SAMPLES_20MS {
            return Err(AudioPipeError::Codec(format!(
                "output buffer too small: need {FRAME_SAMPLES_20MS}, got {}",
                out_960.len()
            )));
        }
        Ok(())
    }

    fn record_frame(&mut self, samples: &[f32]) {
        let copy_len = samples.len().min(FRAME_SAMPLES_20MS);
        self.last_frame[..copy_len].copy_from_slice(&samples[..copy_len]);
        if copy_len < FRAME_SAMPLES_20MS {
            self.last_frame[copy_len..].fill(0.0);
        }
        self.has_frame = true;
        self.loss_streak = 0;
    }
}
