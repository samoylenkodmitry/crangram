//! The recording owns a microphone only during active, unmuted camera segments.

use std::{io::Cursor, sync::Arc, time::Duration};

use crangram_voip::audio::{FRAME_SAMPLES_20MS, MAX_OPUS_PACKET, OPUS_SAMPLE_RATE, VoiceEncoder};
use mp4_track::{Codec, Edit, Mp4Writer, OpusConfig, SampleInput, TrackConfig, TrackKind};

use super::{CameraCaptureError, RoundVideoCapture, VIDEO_TIMESCALE};
use crate::{
    ClientError,
    audio_bridge::{AudioMode, CallAudioBridge},
};

#[derive(Default)]
pub(super) struct MicrophoneTrack {
    source: Option<CallAudioBridge>,
    samples: Arc<Vec<f32>>,
    segment_start: Option<usize>,
}

pub(super) fn sample_at(time: Duration) -> usize {
    let bounded = time.min(RoundVideoCapture::LIMIT);
    (bounded.as_micros() * u128::from(OPUS_SAMPLE_RATE) / 1_000_000) as usize
}

impl MicrophoneTrack {
    pub(super) fn start(&mut self, elapsed: Duration) -> Result<(), ClientError> {
        if self.source.is_some() {
            return Ok(());
        }
        if Arc::get_mut(&mut self.samples).is_none() {
            return Err(ClientError::AudioDevice(
                "Video note encoding is still active.".into(),
            ));
        }
        let mut bridge = CallAudioBridge::new();
        bridge.start_capture(AudioMode::VoiceNote)?;
        self.segment_start = Some(sample_at(elapsed));
        self.source = Some(bridge);
        Ok(())
    }

    // Camera publications and segment boundaries drain the existing input ring.
    // Pad an earlier muted interval only after receiving real microphone data.
    pub(super) fn drain(&mut self) {
        let (Some(source), Some(samples)) = (&mut self.source, Arc::get_mut(&mut self.samples))
        else {
            return;
        };
        let before = samples.len();
        source.drain_capture(samples);
        if samples.len() > before
            && let Some(start) = self.segment_start.take()
        {
            let count = samples.len() - before;
            if start > before {
                samples.resize(start + count, 0.0);
                samples.copy_within(before..before + count, start);
                samples[before..start].fill(0.0);
            } else if start < before {
                samples.copy_within(before.., start);
                samples.truncate(start + count);
            }
        }
        samples.truncate(sample_at(RoundVideoCapture::LIMIT));
    }

    pub(super) fn stop(&mut self) {
        if let Some(source) = &mut self.source {
            source.stop_capture();
            self.drain();
            self.source = None;
            self.segment_start = None;
        }
    }

    pub(super) fn snapshot(&self) -> Arc<Vec<f32>> {
        Arc::clone(&self.samples)
    }
}

fn encode_error(err: impl std::fmt::Display) -> CameraCaptureError {
    CameraCaptureError::EncodeFailed(err.to_string())
}

// https://opus-codec.org/docs/opus_in_isobmff.html section 4.3.2.
// dOps stores multibyte fields in network order. Edit out codec lookahead
// and the padding in the last packet so both tracks end on the same frame.
fn track_config(pre_skip: u16, duration_ms: u64) -> TrackConfig {
    let mut raw = vec![0, 1]; // Version zero and one output channel.
    raw.extend_from_slice(&pre_skip.to_be_bytes());
    raw.extend_from_slice(&OPUS_SAMPLE_RATE.to_be_bytes());
    raw.extend_from_slice(&0i16.to_be_bytes());
    raw.push(0); // Family zero for mono.
    let config = OpusConfig {
        raw,
        channels: 1,
        pre_skip,
        input_sample_rate: OPUS_SAMPLE_RATE,
        output_gain: 0,
        mapping_family: 0,
        sidecars: Vec::new(),
    };
    TrackConfig {
        kind: TrackKind::Audio,
        timescale: OPUS_SAMPLE_RATE,
        language: "und".into(),
        handler_name: "SoundHandler".into(),
        codec: Codec::Opus { config },
        width: 0.0,
        height: 0.0,
        edit_list: vec![Edit {
            segment_duration: duration_ms * u64::from(VIDEO_TIMESCALE) / 1_000,
            media_time: Some(u64::from(pre_skip)),
            media_rate: 1.0,
        }],
    }
}

pub(super) fn write_track(
    writer: &mut Mp4Writer<Cursor<Vec<u8>>>,
    microphone: &[f32],
    duration_ms: u64,
) -> Result<(), CameraCaptureError> {
    let mut encoder = VoiceEncoder::new().map_err(encode_error)?;
    let delay = u16::try_from(encoder.lookahead()).map_err(encode_error)?;
    let track = writer
        .add_track(track_config(delay, duration_ms))
        .map_err(encode_error)?;
    let total = sample_at(Duration::from_millis(duration_ms));
    let sound = &microphone[..microphone.len().min(total)];
    let mut packet = [0u8; MAX_OPUS_PACKET];
    for start in (0..total + usize::from(delay)).step_by(FRAME_SAMPLES_20MS) {
        let mut frame = [0.0; FRAME_SAMPLES_20MS];
        if let Some(tail) = sound.get(start..) {
            let count = tail.len().min(frame.len());
            frame[..count].copy_from_slice(&tail[..count]);
        }
        let len = encoder
            .encode_frame(&frame, &mut packet)
            .map_err(encode_error)?;
        writer
            .write_sample(
                track,
                &SampleInput {
                    data: &packet[..len],
                    duration: FRAME_SAMPLES_20MS as u32,
                    cts_offset: 0,
                    is_sync: true,
                },
            )
            .map_err(encode_error)?;
    }
    Ok(())
}
