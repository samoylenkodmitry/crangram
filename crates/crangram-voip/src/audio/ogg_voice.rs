use std::borrow::Cow;

use opus_pure::{Application, MAX_PACKET_SAMPLES, OggOpusReader, OpusEncoder, Trim};

use crate::audio::{AudioPipeError, MonoResampler, OPUS_SAMPLE_RATE};

const VOICE_NOTE_BITRATE_BPS: i32 = 32_000;
const VOICE_NOTE_COMPLEXITY: i32 = 5;
const MAX_WAVEFORM_SAMPLES: usize = 100;
const WAVEFORM_BITS: usize = 5;
/// Largest envelope produced by the voice-note encoder, in bytes.
pub const MAX_VOICE_WAVEFORM_BYTES: usize = (MAX_WAVEFORM_SAMPLES * WAVEFORM_BITS).div_ceil(8);
const WAVEFORM_MASK: u16 = (1 << WAVEFORM_BITS) - 1;

/// Encoded Telegram Ogg Opus voice note with duration and 5-bit packed waveform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceNoteEncoded {
    /// Complete RFC 7845 Ogg Opus stream bytes.
    pub ogg_bytes: Vec<u8>,
    /// Voice note duration in rounded whole seconds.
    pub duration_secs: i32,
    /// Telegram 5-bit packed waveform envelope (up to 100 samples in 63 bytes).
    pub waveform: Vec<u8>,
}

/// Resamples mono PCM to 48 kHz, encodes an Ogg Opus voice note, and packs its waveform.
pub fn encode_voice_note(
    pcm: &[f32],
    sample_rate: f32,
) -> Result<VoiceNoteEncoded, AudioPipeError> {
    if !sample_rate.is_finite() || sample_rate <= 0.0 {
        return Err(AudioPipeError::InvalidSampleRate);
    }

    let mono_48k: Cow<'_, [f32]> = if (sample_rate - OPUS_SAMPLE_RATE as f32).abs() <= f32::EPSILON
    {
        Cow::Borrowed(pcm)
    } else {
        let mut resampler = MonoResampler::new(sample_rate, 1)?;
        let expected = ((pcm.len() as f64) * f64::from(OPUS_SAMPLE_RATE) / f64::from(sample_rate))
            .ceil() as usize;
        let mut resampled = Vec::with_capacity(expected.saturating_add(16));
        resampler.resample_to_mono(pcm, &mut resampled);
        resampler.flush_to_mono(&mut resampled);
        Cow::Owned(resampled)
    };

    let mut encoder = OpusEncoder::new(OPUS_SAMPLE_RATE as i32, 1, Application::Voip)
        .map_err(|err| AudioPipeError::Codec(err.to_string()))?;
    encoder.bitrate_bps = VOICE_NOTE_BITRATE_BPS;
    encoder.complexity = VOICE_NOTE_COMPLEXITY;
    let ogg_bytes = encoder
        .encode_ogg(&mono_48k, Vec::new())
        .map_err(|err| AudioPipeError::Codec(err.to_string()))?;

    let duration_secs = if mono_48k.is_empty() {
        0
    } else {
        (mono_48k.len() as f64 / f64::from(OPUS_SAMPLE_RATE))
            .round()
            .max(1.0) as i32
    };
    let waveform = pack_waveform(&mono_48k);

    Ok(VoiceNoteEncoded {
        ogg_bytes,
        duration_secs,
        waveform,
    })
}

/// Decodes an Ogg Opus voice note into mono 48 kHz `f32` PCM and duration in seconds.
pub fn decode_voice_note(ogg_bytes: &[u8]) -> Result<(Vec<f32>, u32), AudioPipeError> {
    let mut reader = OggOpusReader::new_strict(ogg_bytes)
        .map_err(|err| AudioPipeError::InvalidOgg(err.to_string()))?;
    let head = reader.head().clone();
    let channels = usize::from(head.channel_count);
    if channels == 0 {
        return Err(AudioPipeError::InvalidOgg(
            "OpusHead declares zero channels".to_owned(),
        ));
    }

    let mut decoder = head
        .decoder(OPUS_SAMPLE_RATE as i32)
        .map_err(|err| AudioPipeError::InvalidOgg(err.to_string()))?;
    let mut trim = Trim::new(&head, OPUS_SAMPLE_RATE as i32, channels)
        .map_err(|err| AudioPipeError::InvalidOgg(err.to_string()))?;

    let mut block = vec![0.0_f32; MAX_PACKET_SAMPLES * channels];
    let mut mono_out = Vec::new();
    for packet in reader.packets() {
        let packet = packet.map_err(|err| AudioPipeError::InvalidOgg(err.to_string()))?;
        let decoded = decoder
            .decode(&packet.data, MAX_PACKET_SAMPLES, &mut block)
            .map_err(|err| AudioPipeError::Codec(err.to_string()))?;
        let kept = trim.keep(&packet, &block[..decoded * channels]);
        if channels == 1 {
            mono_out.extend_from_slice(kept);
        } else {
            let inv_ch = 1.0 / channels as f32;
            for frame in kept.chunks_exact(channels) {
                let sum: f32 = frame.iter().copied().sum();
                mono_out.push(sum * inv_ch);
            }
        }
    }

    let duration_secs = (trim.samples_emitted() as f64 / f64::from(OPUS_SAMPLE_RATE))
        .round()
        .max(0.0) as u32;
    Ok((mono_out, duration_secs))
}

/// Unpacks Telegram's 5-bit packed waveform into `bars` normalized amplitudes in `0.0..=1.0`.
pub fn extract_waveform_bars(waveform_5bit: &[u8], bars: usize) -> Vec<f32> {
    if bars == 0 {
        return Vec::new();
    }
    let total_samples = (waveform_5bit.len() * 8) / WAVEFORM_BITS;
    if total_samples == 0 {
        return vec![0.0; bars];
    }

    let mut out = Vec::with_capacity(bars);
    if bars == total_samples {
        for idx in 0..bars {
            out.push(unpack_sample(waveform_5bit, idx));
        }
    } else if bars < total_samples {
        for bar in 0..bars {
            let start = bar * total_samples / bars;
            let end = ((bar + 1) * total_samples / bars)
                .max(start + 1)
                .min(total_samples);
            let mut peak = 0.0_f32;
            for idx in start..end {
                peak = peak.max(unpack_sample(waveform_5bit, idx));
            }
            out.push(peak);
        }
    } else {
        let last = (total_samples - 1) as f32;
        let denom = (bars - 1) as f32;
        for bar in 0..bars {
            let pos = (bar as f32 / denom) * last;
            let lo = pos.floor() as usize;
            let hi = (lo + 1).min(total_samples - 1);
            let frac = pos - lo as f32;
            let s0 = unpack_sample(waveform_5bit, lo);
            let s1 = unpack_sample(waveform_5bit, hi);
            out.push(s0 + (s1 - s0) * frac);
        }
    }
    out
}

fn pack_waveform(pcm: &[f32]) -> Vec<u8> {
    if pcm.is_empty() {
        return Vec::new();
    }
    let sample_count = MAX_WAVEFORM_SAMPLES.min(pcm.len());
    let mut peaks = [0.0_f32; MAX_WAVEFORM_SAMPLES];
    let mut max_peak = 0.0_f32;
    let total = pcm.len();

    for (idx, peak_slot) in peaks[..sample_count].iter_mut().enumerate() {
        let start = idx * total / sample_count;
        let end = ((idx + 1) * total / sample_count).max(start + 1).min(total);
        let mut peak = 0.0_f32;
        for &sample in &pcm[start..end] {
            if sample.is_finite() {
                peak = peak.max(sample.abs());
            }
        }
        *peak_slot = peak;
        max_peak = max_peak.max(peak);
    }

    let byte_len = (sample_count * WAVEFORM_BITS).div_ceil(8);
    let mut packed = vec![0_u8; byte_len];
    if max_peak <= 0.0 {
        return packed;
    }

    let scale = 31.0 / max_peak;
    for (idx, &peak) in peaks[..sample_count].iter().enumerate() {
        let quantized = (peak * scale).round().clamp(0.0, 31.0) as u16;
        let bit_offset = idx * WAVEFORM_BITS;
        let byte_idx = bit_offset / 8;
        let bit_shift = bit_offset % 8;
        let shifted = (quantized & WAVEFORM_MASK) << bit_shift;
        packed[byte_idx] |= shifted as u8;
        if let Some(next_byte) = packed.get_mut(byte_idx + 1) {
            *next_byte |= (shifted >> 8) as u8;
        }
    }
    packed
}

fn unpack_sample(packed: &[u8], idx: usize) -> f32 {
    let bit_offset = idx * WAVEFORM_BITS;
    let byte_idx = bit_offset / 8;
    let bit_shift = bit_offset % 8;
    let lo = u16::from(packed[byte_idx]);
    let hi = packed.get(byte_idx + 1).copied().map_or(0, u16::from);
    let raw = ((lo | (hi << 8)) >> bit_shift) & WAVEFORM_MASK;
    f32::from(raw) / 31.0
}
