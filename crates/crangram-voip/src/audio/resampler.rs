use crate::audio::{AudioPipeError, FRAME_SAMPLES_20MS, OPUS_SAMPLE_RATE};

const DEFAULT_SCRATCH_CAPACITY: usize = FRAME_SAMPLES_20MS * 2;

/// Streaming stateful linear-interpolating resampler converting between arbitrary
/// sample rates and mono or interleaved channel layouts.
///
/// Reuses an internal downmix scratch buffer so steady-state calls avoid allocating.
#[derive(Debug)]
pub struct MonoResampler {
    input_rate: f64,
    output_rate: f64,
    input_channels: usize,
    phase: f64,
    prev_sample: f32,
    has_prev: bool,
    mono_scratch: Vec<f32>,
}

impl MonoResampler {
    /// Creates a resampler from interleaved `(input_sample_rate, input_channels)` to 48 kHz mono.
    pub fn new(input_sample_rate: f32, input_channels: usize) -> Result<Self, AudioPipeError> {
        Self::with_rates(input_sample_rate, input_channels, OPUS_SAMPLE_RATE as f32)
    }

    /// Creates a resampler between arbitrary input and output sample rates.
    pub fn with_rates(
        input_sample_rate: f32,
        input_channels: usize,
        output_sample_rate: f32,
    ) -> Result<Self, AudioPipeError> {
        if !input_sample_rate.is_finite()
            || input_sample_rate <= 0.0
            || !output_sample_rate.is_finite()
            || output_sample_rate <= 0.0
            || input_channels == 0
        {
            return Err(AudioPipeError::InvalidSampleRate);
        }
        Ok(Self {
            input_rate: f64::from(input_sample_rate),
            output_rate: f64::from(output_sample_rate),
            input_channels,
            phase: 0.0,
            prev_sample: 0.0,
            has_prev: false,
            mono_scratch: Vec::with_capacity(DEFAULT_SCRATCH_CAPACITY),
        })
    }

    /// Returns the configured input sample rate in hertz.
    pub fn input_sample_rate(&self) -> f32 {
        self.input_rate as f32
    }

    /// Returns the configured output sample rate in hertz.
    pub fn output_sample_rate(&self) -> f32 {
        self.output_rate as f32
    }

    /// Returns the expected number of interleaved input channels.
    pub fn input_channels(&self) -> usize {
        self.input_channels
    }

    /// Clears interpolation history while retaining scratch buffer capacity.
    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.prev_sample = 0.0;
        self.has_prev = false;
        self.mono_scratch.clear();
    }

    /// Downmixes interleaved input frames and appends resampled mono samples to `out`.
    pub fn resample_to_mono(&mut self, interleaved_in: &[f32], out: &mut Vec<f32>) {
        self.mono_scratch.clear();
        if self.input_channels == 1 {
            self.mono_scratch.extend_from_slice(interleaved_in);
        } else {
            let inv_ch = 1.0 / self.input_channels as f32;
            for frame in interleaved_in.chunks_exact(self.input_channels) {
                let sum: f32 = frame.iter().copied().sum();
                self.mono_scratch.push(sum * inv_ch);
            }
        }
        let step = self.input_rate / self.output_rate;
        Self::resample_mono_into(
            &self.mono_scratch,
            step,
            &mut self.phase,
            &mut self.prev_sample,
            &mut self.has_prev,
            |sample| out.push(sample),
        );
    }

    /// Resamples mono input samples and appends `output_channels`-interleaved frames to `out`.
    pub fn resample_mono_to_interleaved(
        &mut self,
        mono_in: &[f32],
        output_channels: usize,
        out: &mut Vec<f32>,
    ) {
        if output_channels == 0 {
            return;
        }
        let step = self.input_rate / self.output_rate;
        Self::resample_mono_into(
            mono_in,
            step,
            &mut self.phase,
            &mut self.prev_sample,
            &mut self.has_prev,
            |sample| {
                for _ in 0..output_channels {
                    out.push(sample);
                }
            },
        );
    }

    /// Emits any trailing fractional output sample buffered at the end of a finite clip.
    pub fn flush_to_mono(&mut self, out: &mut Vec<f32>) {
        if !self.has_prev {
            return;
        }
        let step = self.input_rate / self.output_rate;
        while self.phase < 0.0 {
            out.push(self.prev_sample);
            self.phase += step;
        }
    }

    fn resample_mono_into(
        mono: &[f32],
        step: f64,
        phase: &mut f64,
        prev_sample: &mut f32,
        has_prev: &mut bool,
        mut emit: impl FnMut(f32),
    ) {
        let len = mono.len();
        if len == 0 {
            return;
        }
        if !*has_prev {
            *phase = 0.0;
            *prev_sample = mono[0];
            *has_prev = true;
        }

        let limit = (len - 1) as f64;
        while *phase < limit {
            let idx = phase.floor() as isize;
            let frac = (*phase - idx as f64) as f32;
            let s0 = if idx < 0 {
                *prev_sample
            } else {
                mono[idx as usize]
            };
            let s1 = mono[(idx + 1) as usize];
            emit(s0 + (s1 - s0) * frac);
            *phase += step;
        }

        *prev_sample = mono[len - 1];
        *phase -= len as f64;
    }
}
