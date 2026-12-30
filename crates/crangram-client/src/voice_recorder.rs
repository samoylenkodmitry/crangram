//! Voice-note recording controls (lock, pause/resume, local playback preview, seek, discard)
//! and circular Telegram round video note uploads (`M14`).

use crate::model::AttachmentReply;

/// Number of waveform bars computed for a recorded voice preview.
pub const RECORDING_WAVEFORM_BARS: usize = 32;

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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoiceRecorderSnapshot {
    /// Current recording/preview phase.
    pub phase: VoiceRecordingPhase,
    /// Whether hands-free lock mode is enabled.
    pub locked: bool,
    /// Total recorded audio duration in whole seconds.
    pub duration_secs: u32,
    /// Live microphone RMS level (`0.0..=1.0`) while actively capturing.
    pub level: f32,
    /// Preview playback cursor (`0.0..=1.0`).
    pub preview_progress: f32,
    /// Normalized waveform amplitude bars (`0.05..=1.0`) for preview scrubbing.
    pub waveform: Vec<f32>,
    /// Whether enough PCM audio has been captured to preview or send.
    pub has_audio: bool,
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
