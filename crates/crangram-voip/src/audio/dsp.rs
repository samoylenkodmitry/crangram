use std::f32::consts::PI;

use crate::audio::AudioPipeError;

const DEFAULT_HPF_CUTOFF_HZ: f32 = 85.0;
const DEFAULT_AEC_TAPS: usize = 256;
const AEC_MU_NORMAL: f32 = 0.25;
const AEC_MU_DOUBLE_TALK: f32 = 0.02;
const AEC_MIN_REF_POWER: f32 = 1e-4;
const AEC_REG_EPS: f32 = 1e-3;
const AEC_MAX_WEIGHT: f32 = 2.0;

/// Single-pole high-pass DC and low-frequency rumble blocker.
#[derive(Debug, Clone)]
pub struct HighPassFilter {
    coeff: f32,
    prev_in: f32,
    prev_out: f32,
}

impl HighPassFilter {
    /// Creates a high-pass filter with the given cutoff frequency in hertz.
    pub fn new(sample_rate: f32, cutoff_hz: f32) -> Self {
        let coeff = if sample_rate > 0.0 && cutoff_hz > 0.0 {
            1.0 / (1.0 + (2.0 * PI * cutoff_hz / sample_rate))
        } else {
            1.0
        };
        Self {
            coeff: coeff.clamp(0.0, 0.9999),
            prev_in: 0.0,
            prev_out: 0.0,
        }
    }

    /// Filters a single sample in place.
    pub fn process_sample(&mut self, sample: f32) -> f32 {
        let input = if sample.is_finite() { sample } else { 0.0 };
        let output = self.coeff * (self.prev_out + input - self.prev_in);
        self.prev_in = input;
        self.prev_out = if output.is_finite() { output } else { 0.0 };
        self.prev_out
    }

    /// Filters a frame of samples in place.
    pub fn process_frame(&mut self, samples: &mut [f32]) {
        for sample in samples {
            *sample = self.process_sample(*sample);
        }
    }

    /// Clears filter delay state.
    pub fn reset(&mut self) {
        self.prev_in = 0.0;
        self.prev_out = 0.0;
    }
}

/// Time-domain NLMS acoustic echo canceller with double-talk step-size guarding.
#[derive(Debug)]
pub struct EchoCanceller {
    weights: Vec<f32>,
    ref_ring: Vec<f32>,
    far_queue: Vec<f32>,
    far_read: usize,
    far_write: usize,
    far_count: usize,
    write_pos: usize,
    near_power: f32,
    far_power: f32,
}

impl EchoCanceller {
    /// Creates an NLMS adaptive filter with `taps` coefficients (minimum `16`).
    pub fn new(taps: usize) -> Self {
        let len = taps.max(16);
        let queue_cap = (len * 8).max(2048);
        Self {
            weights: vec![0.0; len],
            ref_ring: vec![0.0; len],
            far_queue: vec![0.0; queue_cap],
            far_read: 0,
            far_write: 0,
            far_count: 0,
            write_pos: 0,
            near_power: 0.0,
            far_power: 0.0,
        }
    }

    /// Queues far-end playback samples for sample-aligned echo cancellation.
    pub fn feed_reference(&mut self, far_out: &[f32]) {
        let cap = self.far_queue.len();
        for &sample in far_out {
            let clean = if sample.is_finite() { sample } else { 0.0 };
            self.far_queue[self.far_write] = clean;
            self.far_write = next_ring_index(self.far_write, cap);
            if self.far_count == cap {
                self.far_read = next_ring_index(self.far_read, cap);
            } else {
                self.far_count += 1;
            }
        }
    }

    /// Cancels predicted far-end echo from `near_in` in place without allocating.
    pub fn process_frame(&mut self, near_in: &mut [f32]) {
        let taps = self.ref_ring.len();
        let queue_cap = self.far_queue.len();

        for sample in near_in {
            let far = if self.far_count > 0 {
                let queued = self.far_queue[self.far_read];
                self.far_read = next_ring_index(self.far_read, queue_cap);
                self.far_count -= 1;
                queued
            } else {
                0.0
            };
            self.ref_ring[self.write_pos] = far;
            self.write_pos = next_ring_index(self.write_pos, taps);
            self.far_power = self.far_power * 0.99 + far * far * 0.01;

            let near = if sample.is_finite() { *sample } else { 0.0 };
            self.near_power = self.near_power * 0.99 + near * near * 0.01;

            let split = self.write_pos;
            let (tail_ref, head_ref) = self.ref_ring.split_at(split);
            let (w_new, w_old) = self.weights.split_at_mut(split);

            let mut estimate = 0.0_f32;
            let mut ref_power = 0.0_f32;
            for (&w, &r) in w_new.iter().zip(tail_ref.iter().rev()) {
                estimate += w * r;
                ref_power += r * r;
            }
            for (&w, &r) in w_old.iter().zip(head_ref.iter().rev()) {
                estimate += w * r;
                ref_power += r * r;
            }

            let err = near - estimate;
            if ref_power > AEC_MIN_REF_POWER {
                let mu = if self.near_power > self.far_power * 1.5 {
                    AEC_MU_DOUBLE_TALK
                } else {
                    AEC_MU_NORMAL
                };
                let step = mu * err / (ref_power + AEC_REG_EPS);
                for (w, &r) in w_new.iter_mut().zip(tail_ref.iter().rev()) {
                    *w = (*w + step * r).clamp(-AEC_MAX_WEIGHT, AEC_MAX_WEIGHT);
                }
                for (w, &r) in w_old.iter_mut().zip(head_ref.iter().rev()) {
                    *w = (*w + step * r).clamp(-AEC_MAX_WEIGHT, AEC_MAX_WEIGHT);
                }
            }
            *sample = err.clamp(-2.0, 2.0);
        }
    }

    /// Zeroes adaptive weights, reference ring, queued playback samples, and energy trackers.
    pub fn reset(&mut self) {
        self.weights.fill(0.0);
        self.ref_ring.fill(0.0);
        self.far_queue.fill(0.0);
        self.far_read = 0;
        self.far_write = 0;
        self.far_count = 0;
        self.write_pos = 0;
        self.near_power = 0.0;
        self.far_power = 0.0;
    }
}

/// Envelope-tracking soft expander/gate noise suppressor.
#[derive(Debug, Clone)]
pub struct NoiseSuppressor {
    noise_floor: f32,
    gain: f32,
    floor_gain: f32,
    threshold_ratio: f32,
    attack_coeff: f32,
    release_coeff: f32,
}

impl NoiseSuppressor {
    /// Creates a noise suppressor tuned for speech at `sample_rate`.
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(1.0);
        Self {
            noise_floor: 0.005,
            gain: 1.0,
            floor_gain: 0.15,
            threshold_ratio: 2.2,
            attack_coeff: exp_coeff(sr, 0.003),
            release_coeff: exp_coeff(sr, 0.080),
        }
    }

    /// Applies smooth soft-gate suppression to `samples` in place.
    pub fn process_frame(&mut self, samples: &mut [f32]) {
        let rms = frame_rms(samples);
        if rms < self.noise_floor {
            self.noise_floor = self.noise_floor * 0.8 + rms * 0.2;
        } else {
            self.noise_floor = self.noise_floor * 0.995 + rms * 0.005;
        }
        let low_knee = (self.noise_floor * self.threshold_ratio).max(0.002);
        let high_knee = low_knee * 2.0;
        let target = if rms <= low_knee {
            self.floor_gain
        } else if rms >= high_knee {
            1.0
        } else {
            let t = (rms - low_knee) / (high_knee - low_knee);
            self.floor_gain + (1.0 - self.floor_gain) * t
        };

        for sample in samples {
            let coeff = if target > self.gain {
                self.attack_coeff
            } else {
                self.release_coeff
            };
            self.gain = target + coeff * (self.gain - target);
            *sample *= self.gain;
        }
    }

    /// Resets tracked noise floor and gain state.
    pub fn reset(&mut self) {
        self.noise_floor = 0.005;
        self.gain = 1.0;
    }
}

/// Smooth target-RMS automatic gain control with a C1-continuous soft limiter.
#[derive(Debug, Clone)]
pub struct AutoGainControl {
    target_rms: f32,
    min_gain: f32,
    max_gain: f32,
    silence_gate: f32,
    gain: f32,
    attack_coeff: f32,
    release_coeff: f32,
}

impl AutoGainControl {
    /// Creates an AGC stage calibrated for speech at `sample_rate`.
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(1.0);
        Self {
            target_rms: 0.18,
            min_gain: 0.25,
            max_gain: 6.0,
            silence_gate: 0.005,
            gain: 1.0,
            attack_coeff: exp_coeff(sr, 0.008),
            release_coeff: exp_coeff(sr, 0.120),
        }
    }

    /// Normalizes loudness of `samples` in place and soft-limits peaks inside `(-1.0, 1.0)`.
    pub fn process_frame(&mut self, samples: &mut [f32]) {
        let rms = frame_rms(samples);
        let target = if rms < self.silence_gate {
            1.0
        } else {
            (self.target_rms / rms).clamp(self.min_gain, self.max_gain)
        };

        for sample in samples {
            let coeff = if target < self.gain {
                self.attack_coeff
            } else {
                self.release_coeff
            };
            self.gain = target + coeff * (self.gain - target);
            *sample = soft_limit(*sample * self.gain);
        }
    }

    /// Resets gain state to unity.
    pub fn reset(&mut self) {
        self.gain = 1.0;
    }
}

/// Combined capture DSP pipeline: HPF -> AEC -> NS -> AGC.
#[derive(Debug)]
pub struct VoiceDsp {
    hpf: HighPassFilter,
    aec: EchoCanceller,
    ns: NoiseSuppressor,
    agc: AutoGainControl,
}

impl VoiceDsp {
    /// Creates a capture DSP pipeline configured for `sample_rate`.
    pub fn new(sample_rate: f32) -> Result<Self, AudioPipeError> {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return Err(AudioPipeError::InvalidSampleRate);
        }
        Ok(Self {
            hpf: HighPassFilter::new(sample_rate, DEFAULT_HPF_CUTOFF_HZ),
            aec: EchoCanceller::new(DEFAULT_AEC_TAPS),
            ns: NoiseSuppressor::new(sample_rate),
            agc: AutoGainControl::new(sample_rate),
        })
    }

    /// Feeds far-end speaker output into the echo canceller reference buffer.
    pub fn feed_playback_reference(&mut self, far_out: &[f32]) {
        self.aec.feed_reference(far_out);
    }

    /// Processes a near-end capture frame in place and returns its RMS level in `0.0..=1.0`.
    pub fn process_capture(&mut self, near_in: &mut [f32]) -> f32 {
        self.hpf.process_frame(near_in);
        self.aec.process_frame(near_in);
        self.ns.process_frame(near_in);
        self.agc.process_frame(near_in);
        frame_rms(near_in).clamp(0.0, 1.0)
    }

    /// Resets all DSP stages without allocating.
    pub fn reset(&mut self) {
        self.hpf.reset();
        self.aec.reset();
        self.ns.reset();
        self.agc.reset();
    }
}

fn frame_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples.iter().map(|&s| s * s).sum();
    (sum_sq / samples.len() as f32).sqrt()
}

fn exp_coeff(sample_rate: f32, time_const_secs: f32) -> f32 {
    if time_const_secs <= 0.0 {
        return 0.0;
    }
    (-1.0 / (sample_rate * time_const_secs)).exp()
}

fn next_ring_index(idx: usize, len: usize) -> usize {
    let next = idx + 1;
    if next == len { 0 } else { next }
}

fn soft_limit(sample: f32) -> f32 {
    const KNEE: f32 = 0.8;
    const HEADROOM: f32 = 1.0 - KNEE;
    let abs = sample.abs();
    if abs <= KNEE {
        sample
    } else {
        let compressed = KNEE + HEADROOM * ((abs - KNEE) / HEADROOM).tanh();
        compressed.copysign(sample)
    }
}
