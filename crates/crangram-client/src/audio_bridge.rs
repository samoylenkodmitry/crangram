//! Lock-free audio bridge connecting `cranpose_audio` streams to 48 kHz `SampleRing` buffers.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};

use crangram_voip::audio::{FRAME_SAMPLES_20MS, MonoResampler, OPUS_SAMPLE_RATE, SampleRing};
use cranpose_audio::{
    RenderStatus,
    backend::{
        AudioSink, AudioSource, InputFormat, InputPreset, Recorder, Renderer, open, open_microphone,
    },
};

use crate::error::ClientError;

const RING_CAPACITY_SAMPLES: usize = OPUS_SAMPLE_RATE as usize * 2;
const MAX_CALLBACK_CHUNK_FRAMES: usize = 256;
const SCRATCH_CAPACITY_SAMPLES: usize = 4_096;
const PLAYBACK_MONO_CHUNK: usize = 256;

/// Capture preset selection for [`CallAudioBridge::start_capture`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioMode {
    /// Voice-note recording without echo cancellation.
    VoiceNote,
    /// Full-duplex VoIP call with echo cancellation where supported.
    Call,
}

/// Safe, lock-free capture/playback bridge backed by `cranpose_audio` and `SampleRing`.
pub struct CallAudioBridge {
    capture_ring: Arc<SampleRing>,
    playback_ring: Arc<SampleRing>,
    mic_level_bits: Arc<AtomicU32>,
    capture_active: Arc<AtomicBool>,
    playback_active: Arc<AtomicBool>,
    voice_ducked: Arc<AtomicBool>,
    played_samples: Arc<AtomicU64>,
    source: Option<Box<dyn AudioSource>>,
    sink: Option<Box<dyn AudioSink>>,
    capture_scratch: Vec<f32>,
    playback_demand: Option<coroflow::Sender<()>>,
}

impl Default for CallAudioBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl CallAudioBridge {
    /// Allocates capture and playback rings without opening OS audio devices yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            capture_ring: Arc::new(SampleRing::new(RING_CAPACITY_SAMPLES)),
            playback_ring: Arc::new(SampleRing::new(RING_CAPACITY_SAMPLES)),
            mic_level_bits: Arc::new(AtomicU32::new(0)),
            capture_active: Arc::new(AtomicBool::new(false)),
            playback_active: Arc::new(AtomicBool::new(false)),
            voice_ducked: Arc::new(AtomicBool::new(false)),
            played_samples: Arc::new(AtomicU64::new(0)),
            source: None,
            playback_demand: None,
            sink: None,
            capture_scratch: Vec::with_capacity(FRAME_SAMPLES_20MS * 4),
        }
    }

    pub(crate) fn set_playback_demand(&mut self, demand: coroflow::Sender<()>) {
        self.playback_demand = Some(demand);
    }

    /// Starts microphone capture into the internal 48 kHz mono ring buffer.
    pub fn start_capture(&mut self, mode: AudioMode) -> Result<(), ClientError> {
        self.stop_capture();
        self.capture_ring.clear();
        self.mic_level_bits.store(0, Ordering::Relaxed);
        self.capture_active.store(true, Ordering::Release);

        let preset = match mode {
            AudioMode::VoiceNote => InputPreset::VoiceRecognition,
            AudioMode::Call => InputPreset::VoiceCommunication,
        };
        let recorder = RingRecorder::new(
            Arc::clone(&self.capture_ring),
            Arc::clone(&self.mic_level_bits),
            Arc::clone(&self.capture_active),
            self.playback_demand.clone(),
        );
        match open_microphone(Box::new(recorder), preset) {
            Ok(source) => {
                self.source = Some(source);
                Ok(())
            }
            Err(err) => {
                self.capture_active.store(false, Ordering::Release);
                Err(ClientError::AudioDevice(err.to_string()))
            }
        }
    }

    /// Stops microphone capture and drops the platform input stream.
    pub fn stop_capture(&mut self) {
        self.capture_active.store(false, Ordering::Release);
        self.source = None;
        self.mic_level_bits.store(0, Ordering::Relaxed);
    }

    /// Returns `true` while microphone capture is open and running.
    #[must_use]
    pub fn is_capturing(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|source| source.is_running())
    }

    /// Returns the most recent normalized microphone RMS level (`0.0..=1.0`).
    #[must_use]
    pub fn mic_level(&self) -> f32 {
        f32::from_bits(self.mic_level_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    /// Appends all available captured 48 kHz mono samples into `out`.
    pub fn drain_capture(&mut self, out: &mut Vec<f32>) {
        loop {
            self.capture_scratch.resize(FRAME_SAMPLES_20MS * 4, 0.0);
            let read = self.capture_ring.pop_slice(&mut self.capture_scratch);
            if read == 0 {
                break;
            }
            out.extend_from_slice(&self.capture_scratch[..read]);
        }
    }

    /// Pops one exact 20 ms (960-sample) 48 kHz mono frame if available.
    pub fn pop_capture_frame_20ms(&self, dst: &mut [f32; FRAME_SAMPLES_20MS]) -> bool {
        if self.capture_ring.len() < FRAME_SAMPLES_20MS {
            return false;
        }
        let read = self.capture_ring.pop_slice(dst);
        read == FRAME_SAMPLES_20MS
    }

    /// Opens the platform audio output stream fed from the 48 kHz mono playback ring.
    pub fn start_playback(&mut self) -> Result<(), ClientError> {
        if self.sink.as_ref().is_some_and(|sink| sink.is_running()) {
            self.playback_active.store(true, Ordering::Release);
            return Ok(());
        }
        self.stop_playback();
        self.playback_ring.clear();
        self.played_samples.store(0, Ordering::Relaxed);
        self.playback_active.store(true, Ordering::Release);
        let renderer = RingRenderer::new(
            Arc::clone(&self.playback_ring),
            Arc::clone(&self.playback_active),
            Arc::clone(&self.voice_ducked),
            Arc::clone(&self.played_samples),
            self.playback_demand.clone(),
        );
        match open(Box::new(renderer)) {
            Ok(sink) => {
                self.sink = Some(sink);
                Ok(())
            }
            Err(err) => {
                self.playback_active.store(false, Ordering::Release);
                Err(ClientError::AudioDevice(err.to_string()))
            }
        }
    }

    pub(crate) fn duck_voice(&self, ducked: bool) {
        self.voice_ducked.store(ducked, Ordering::Relaxed);
    }

    /// Stops playback and drops the platform output stream.
    pub fn stop_playback(&mut self) {
        self.playback_active.store(false, Ordering::Release);
        self.sink = None;
        self.duck_voice(false);
        self.playback_ring.clear();
        self.played_samples.store(0, Ordering::Relaxed);
    }

    /// Discards queued playback samples without closing the output stream.
    pub fn clear_playback(&self) {
        self.playback_ring.clear();
        self.played_samples.store(0, Ordering::Relaxed);
    }

    /// Returns the number of 48 kHz mono samples consumed by the output renderer since start/clear.
    #[must_use]
    pub fn playback_played_samples(&self) -> u64 {
        self.played_samples.load(Ordering::Relaxed)
    }

    /// Returns `true` while the output stream is open and running.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.sink.as_ref().is_some_and(|sink| sink.is_running())
    }

    /// Pushes 48 kHz mono PCM samples into the playback ring, returning how many fit.
    pub fn push_playback(&self, samples_48k: &[f32]) -> usize {
        self.playback_ring.push_slice(samples_48k)
    }

    /// Returns the approximate number of samples waiting in the playback ring.
    #[must_use]
    pub fn playback_queued(&self) -> usize {
        self.playback_ring.len()
    }
}

struct RingRecorder {
    demand: Option<coroflow::Sender<()>>,
    ring: Arc<SampleRing>,
    level_bits: Arc<AtomicU32>,
    active: Arc<AtomicBool>,
    resampler: Option<MonoResampler>,
    last_rate_bits: u32,
    last_channels: usize,
    scratch: Vec<f32>,
}

impl RingRecorder {
    fn new(
        ring: Arc<SampleRing>,
        level_bits: Arc<AtomicU32>,
        active: Arc<AtomicBool>,
        demand: Option<coroflow::Sender<()>>,
    ) -> Self {
        let nominal = OPUS_SAMPLE_RATE as f32;
        Self {
            ring,
            level_bits,
            demand,
            active,
            resampler: MonoResampler::new(nominal, 1).ok(),
            last_rate_bits: nominal.to_bits(),
            last_channels: 1,
            scratch: Vec::with_capacity(SCRATCH_CAPACITY_SAMPLES),
        }
    }

    fn ensure_format(&mut self, format: InputFormat) {
        let rate_bits = format.sample_rate.to_bits();
        if rate_bits != self.last_rate_bits || format.channels != self.last_channels {
            self.resampler = MonoResampler::new(format.sample_rate, format.channels).ok();
            self.last_rate_bits = rate_bits;
            self.last_channels = format.channels;
        }
    }
}

impl Recorder for RingRecorder {
    fn record(
        &mut self,
        input: &[f32],
        format: InputFormat,
        _captured: Option<std::time::Instant>,
    ) {
        if !self.active.load(Ordering::Relaxed) || input.is_empty() || format.channels == 0 {
            return;
        }
        let mut energy = 0.0_f32;
        let mut counted = 0usize;
        let rate_matches = (format.sample_rate - OPUS_SAMPLE_RATE as f32).abs() <= 1.0;

        if rate_matches && format.channels == 1 {
            self.ring.push_slice(input);
            for &sample in input {
                energy += sample * sample;
            }
            counted = input.len();
        } else {
            self.ensure_format(format);
            let Some(ref mut resampler) = self.resampler else {
                return;
            };
            let chunk_samples = MAX_CALLBACK_CHUNK_FRAMES * format.channels;
            for chunk in input.chunks(chunk_samples) {
                let aligned = chunk.len() - (chunk.len() % format.channels);
                if aligned == 0 {
                    continue;
                }
                self.scratch.clear();
                resampler.resample_to_mono(&chunk[..aligned], &mut self.scratch);
                if !self.scratch.is_empty() {
                    self.ring.push_slice(&self.scratch);
                    for &sample in &self.scratch {
                        energy += sample * sample;
                    }
                    counted += self.scratch.len();
                }
            }
        }

        if counted > 0 {
            let rms = (energy / counted as f32).sqrt().clamp(0.0, 1.0);
            self.level_bits.store(rms.to_bits(), Ordering::Relaxed);
            if let Some(wake) = &self.demand
                && self.ring.len() >= FRAME_SAMPLES_20MS
            {
                let _ = wake.try_send(());
            }
        }
    }
}

struct RingRenderer {
    demand: Option<coroflow::Sender<()>>,
    ring: Arc<SampleRing>,
    active: Arc<AtomicBool>,
    voice_ducked: Arc<AtomicBool>,
    played_samples: Arc<AtomicU64>,
    sample_rate: f32,
    channels: usize,
    resampler: Option<MonoResampler>,
    mono_chunk: [f32; PLAYBACK_MONO_CHUNK],
    scratch: Vec<f32>,
    pending_offset: usize,
}

impl RingRenderer {
    fn new(
        ring: Arc<SampleRing>,
        active: Arc<AtomicBool>,
        voice_ducked: Arc<AtomicBool>,
        played_samples: Arc<AtomicU64>,
        demand: Option<coroflow::Sender<()>>,
    ) -> Self {
        let nominal = OPUS_SAMPLE_RATE as f32;
        Self {
            ring,
            active,
            voice_ducked,
            played_samples,
            demand,
            sample_rate: nominal,
            channels: 2,
            resampler: MonoResampler::with_rates(nominal, 1, nominal).ok(),
            mono_chunk: [0.0; PLAYBACK_MONO_CHUNK],
            scratch: Vec::with_capacity(SCRATCH_CAPACITY_SAMPLES),
            pending_offset: 0,
        }
    }

    fn render_direct(&mut self, out: &mut [f32]) {
        let channels = self.channels;
        let frames = out.len() / channels;
        let mut written = 0usize;
        while written < frames {
            let take = (frames - written).min(PLAYBACK_MONO_CHUNK);
            let popped = self.ring.pop_slice(&mut self.mono_chunk[..take]);
            if popped == 0 {
                break;
            }
            for (frame_idx, &sample) in self.mono_chunk[..popped].iter().enumerate() {
                let base = (written + frame_idx) * channels;
                for slot in &mut out[base..base + channels] {
                    *slot = sample;
                }
            }
            written += popped;
            self.played_samples
                .fetch_add(popped as u64, Ordering::Relaxed);
        }
    }

    fn render_resampled(&mut self, out: &mut [f32]) {
        let Some(ref mut resampler) = self.resampler else {
            return;
        };
        let mut out_pos = 0usize;
        while out_pos < out.len() {
            if self.pending_offset < self.scratch.len() {
                let avail = self.scratch.len() - self.pending_offset;
                let copy = avail.min(out.len() - out_pos);
                out[out_pos..out_pos + copy].copy_from_slice(
                    &self.scratch[self.pending_offset..self.pending_offset + copy],
                );
                self.pending_offset += copy;
                out_pos += copy;
                continue;
            }
            self.scratch.clear();
            self.pending_offset = 0;
            let popped = self.ring.pop_slice(&mut self.mono_chunk);
            if popped == 0 {
                break;
            }
            self.played_samples
                .fetch_add(popped as u64, Ordering::Relaxed);
            resampler.resample_mono_to_interleaved(
                &self.mono_chunk[..popped],
                self.channels,
                &mut self.scratch,
            );
        }
    }
}

impl Renderer for RingRenderer {
    fn set_device_format(&mut self, sample_rate: f32, channels: usize) {
        if channels == 0 || !sample_rate.is_finite() || sample_rate <= 0.0 {
            return;
        }
        if (sample_rate - self.sample_rate).abs() > 1.0 || channels != self.channels {
            self.sample_rate = sample_rate;
            self.channels = channels;
            self.resampler =
                MonoResampler::with_rates(OPUS_SAMPLE_RATE as f32, 1, sample_rate).ok();
            self.scratch.clear();
            self.pending_offset = 0;
        }
    }

    fn render(&mut self, out: &mut [f32]) -> RenderStatus {
        out.fill(0.0);
        if self.channels == 0 {
            return RenderStatus::Idle;
        }

        let before = self.played_samples.load(Ordering::Relaxed);
        let rate_matches = (self.sample_rate - OPUS_SAMPLE_RATE as f32).abs() <= 1.0;
        if rate_matches {
            self.render_direct(out);
        } else {
            self.render_resampled(out);
        }

        // Apply the focus gain to queued audio too. Never change the decoded source.
        if self.voice_ducked.load(Ordering::Relaxed) {
            for sample in out {
                *sample *= cranpose_services::DUCKED_GAIN;
            }
        }

        let after = self.played_samples.load(Ordering::Relaxed);
        if let Some(wake) = &self.demand
            && after != before
            && (self.ring.len() < FRAME_SAMPLES_20MS
                || after / FRAME_SAMPLES_20MS as u64 != before / FRAME_SAMPLES_20MS as u64)
        {
            let _ = wake.try_send(());
        }
        if self.active.load(Ordering::Relaxed) || !self.ring.is_empty() {
            RenderStatus::Continue
        } else {
            RenderStatus::Idle
        }
    }
}
