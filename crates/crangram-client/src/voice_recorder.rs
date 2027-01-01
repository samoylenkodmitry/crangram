//! Voice-note recording controls (lock, pause/resume, local playback preview, seek, discard)
//! and circular Telegram round video note uploads (`M14`).

use crate::model::AttachmentReply;

/// Number of waveform bars computed for a recorded voice preview.
pub const RECORDING_WAVEFORM_BARS: usize = 32;

/// Minimum allowed trimmed span as a fraction of total recorded audio (`5%`).
pub const MIN_VOICE_TRIM_SPAN: f32 = 0.05;

/// Maximum circular video note duration advertised by Telegram (`60` seconds).
pub const MAX_ROUND_VIDEO_SECS: i32 = 60;

/// Lifecycle phase of the composer voice-note recorder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VoiceRecordingPhase {
    /// Recorder is closed and no audio is staged.
    #[default]
    Idle,
    /// Microphone capture is actively appending samples.
    Recording,
    /// Capture is paused; recorded audio is retained for resume, preview, discard, or send.
    Paused,
    /// Captured audio is playing back locally through the audio output bridge.
    PreviewPlaying,
}

impl VoiceRecordingPhase {
    /// Returns `true` when the voice recording bar should be displayed.
    #[must_use]
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Idle)
    }
}

/// UI-facing snapshot of the composer voice recorder (`DirtySlices::RECORDING`).
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceRecorderSnapshot {
    /// Current recording/preview phase.
    pub phase: VoiceRecordingPhase,
    /// Whether hands-free lock mode is enabled.
    pub locked: bool,
    /// Whether Reset can restore samples excluded before a recording resumed.
    pub has_cuts: bool,
    /// Duration of the captured samples, independent of wall time and pauses.
    pub audio_duration: std::time::Duration,
    /// Total recorded audio duration in whole seconds.
    pub duration_secs: u32,
    /// Final trimmed duration in whole seconds (equals `duration_secs` when untrimmed).
    pub trimmed_duration_secs: u32,
    /// Normalized start trim handle (`0.0..=1.0`, always `< trim_end`).
    pub trim_start: f32,
    /// Normalized end trim handle (`0.0..=1.0`, always `> trim_start`).
    pub trim_end: f32,
    /// Live microphone RMS level (`0.0..=1.0`) while actively capturing.
    pub level: f32,
    /// Preview playback cursor (`0.0..=1.0`).
    pub preview_progress: f32,
    /// Normalized waveform amplitude bars (`0.05..=1.0`) for preview scrubbing.
    pub waveform: Vec<f32>,
    /// Whether enough PCM audio has been captured to preview or send.
    pub has_audio: bool,
}

impl Default for VoiceRecorderSnapshot {
    fn default() -> Self {
        Self {
            phase: VoiceRecordingPhase::Idle,
            locked: false,
            has_cuts: false,
            audio_duration: std::time::Duration::ZERO,
            duration_secs: 0,
            trimmed_duration_secs: 0,
            trim_start: 0.0,
            trim_end: 1.0,
            level: 0.0,
            preview_progress: 0.0,
            waveform: Vec::new(),
            has_audio: false,
        }
    }
}

/// Clamps normalized `(start, end)` voice trim handles so `0.0 <= start < end <= 1.0`
/// with at least [`MIN_VOICE_TRIM_SPAN`] separating them.
#[must_use]
pub fn clamp_voice_trim_range(start: f32, end: f32) -> (f32, f32) {
    let mut s = if start.is_finite() {
        start.clamp(0.0, 1.0 - MIN_VOICE_TRIM_SPAN)
    } else {
        0.0
    };
    let mut e = if end.is_finite() {
        end.clamp(MIN_VOICE_TRIM_SPAN, 1.0)
    } else {
        1.0
    };
    if e - s < MIN_VOICE_TRIM_SPAN {
        if s + MIN_VOICE_TRIM_SPAN <= 1.0 {
            e = s + MIN_VOICE_TRIM_SPAN;
        } else {
            s = (e - MIN_VOICE_TRIM_SPAN).max(0.0);
        }
    }
    (s, e)
}

/// Maps normalized `(start, end)` trim handles into a non-empty sample index range on `pcm_len`.
#[must_use]
pub fn trimmed_pcm_bounds(pcm_len: usize, start: f32, end: f32) -> std::ops::Range<usize> {
    if pcm_len == 0 {
        return 0..0;
    }
    let (s, e) = clamp_voice_trim_range(start, end);
    let start_idx = ((s * pcm_len as f32).floor() as usize).min(pcm_len.saturating_sub(1));
    let end_idx = ((e * pcm_len as f32).ceil() as usize)
        .max(start_idx + 1)
        .min(pcm_len);
    start_idx..end_idx
}

impl VoiceRecorderSnapshot {
    /// Returns `true` while the recorder is active (recording, paused, or previewing).
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.phase.is_active()
    }
}

/// Circular round video note payload dispatched to Telegram (`M14`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundVideoUpload {
    /// Delivery choice captured by the composer before opening the picker.
    pub delivery: crate::SendDeliveryMode,
    /// Original or generated filename (e.g. `"video_note.mp4"`).
    pub file_name: String,
    /// MIME type (`"video/mp4"` or `"video/quicktime"`).
    pub mime_type: String,
    /// Encoded video container bytes.
    pub bytes: Vec<u8>,
    /// Optional clip duration in seconds (`0` when unknown).
    pub duration_secs: i32,
    /// Optional square video edge width in pixels (`384` default when `0`).
    pub width: i32,
    /// Optional square video edge height in pixels (`384` default when `0`).
    pub height: i32,
    /// Optional reply or quote captured from the composer.
    pub reply: Option<AttachmentReply>,
}

/// Computes `bars` normalized RMS waveform heights (`0.05..=1.0`) from mono PCM samples.
#[must_use]
pub fn compute_pcm_waveform(pcm: &[f32], bars: usize) -> Vec<f32> {
    if pcm.is_empty() || bars == 0 {
        return Vec::new();
    }
    let chunk = (pcm.len() / bars).max(1);
    let mut rms = Vec::with_capacity(bars);
    let mut peak = 0.0_f32;
    for i in 0..bars {
        let start = i * chunk;
        if start >= pcm.len() {
            rms.push(0.0);
            continue;
        }
        let end = if i + 1 == bars {
            pcm.len()
        } else {
            (start + chunk).min(pcm.len())
        };
        let mut sum_sq = 0.0_f32;
        for &sample in &pcm[start..end] {
            if sample.is_finite() {
                sum_sq += sample * sample;
            }
        }
        let value = (sum_sq / (end - start).max(1) as f32).sqrt();
        if value > peak {
            peak = value;
        }
        rms.push(value);
    }
    let norm = peak.max(0.001);
    rms.into_iter()
        .map(|v| (v / norm).clamp(0.05, 1.0))
        .collect()
}
