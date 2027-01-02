//! A bounded timeline for a circular camera note.

use std::{ops::Range, sync::Arc, time::Duration};

use cranpose_services::CameraFrame;

use super::{
    CameraCaptureError, CapturedRgbaFrame, MAX_CAPTURED_VIDEO_FRAMES, ROUND_VIDEO_EDGE_PX,
};
use crate::MAX_ROUND_VIDEO_SECS;

/// A camera note with a fixed pixel budget. Short notes retain twice the
/// sampling rate of a full-length note. A long note keeps every other sample
/// once the buffer fills, retaining the original presentation timestamps.
pub struct RoundVideoCapture {
    frames: Arc<Vec<CapturedRgbaFrame>>,
    elapsed: Duration,
    last_event: Option<Duration>,
    interval: Duration,
    audio: super::round_audio::MicrophoneTrack,
}

impl Default for RoundVideoCapture {
    fn default() -> Self {
        Self {
            frames: Arc::default(),
            elapsed: Duration::ZERO,
            last_event: None,
            interval: Self::INITIAL_INTERVAL,
            audio: Default::default(),
        }
    }
}

impl RoundVideoCapture {
    /// Maximum active duration. Time away from the camera does not count.
    pub const LIMIT: Duration = Duration::from_secs(MAX_ROUND_VIDEO_SECS as u64);

    pub(super) const INITIAL_INTERVAL: Duration = Duration::from_millis(
        Self::LIMIT.as_millis() as u64 / MAX_CAPTURED_VIDEO_FRAMES as u64 / 2,
    );

    /// Returns the time at a frame boundary, including the end of the final sample.
    #[must_use]
    pub fn boundary(&self, index: usize) -> Option<Duration> {
        boundary(&self.frames, index)
    }

    /// Number of stored frames available for review.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// One upright frame in the exact orientation used for sending.
    #[must_use]
    pub fn frame(&self, index: usize) -> Option<&CapturedRgbaFrame> {
        self.frames.get(index)
    }

    /// Starts a fresh camera segment after a pause or interruption.
    pub fn resume(&mut self) {
        self.last_event = None;
    }

    /// Starts a microphone segment at the current camera time. The caller owns
    /// the foreground permission and must stop on pause or loss of access.
    pub fn start_microphone(&mut self) -> Result<(), crate::ClientError> {
        self.audio.start(self.elapsed)
    }

    /// Finishes the microphone segment without discarding earlier sound.
    pub fn stop_microphone(&mut self) {
        self.audio.stop();
    }

    /// Shares the captured mono 48 kHz samples with the video encoder.
    #[must_use]
    pub fn audio_snapshot(&self) -> Arc<Vec<f32>> {
        self.audio.snapshot()
    }

    /// Accepts a camera publication and its monotonic arrival time. The camera
    /// can keep publishing while the encoder holds an immutable snapshot.
    pub fn record(&mut self, frame: &CameraFrame, now: Duration) -> Result<(), CameraCaptureError> {
        let Some(frames) = Arc::get_mut(&mut self.frames) else {
            return Ok(());
        };
        if let Some(last) = self.last_event.replace(now) {
            self.elapsed = self
                .elapsed
                .saturating_add(now.saturating_sub(last))
                .min(Self::LIMIT);
        }
        self.audio.drain();
        if self.elapsed == Self::LIMIT {
            return Ok(());
        }
        let timestamp_ms = u64::try_from(self.elapsed.as_millis())
            .map_err(|_| CameraCaptureError::InvalidFrame)?;
        if frames.last().is_some_and(|last| {
            self.elapsed
                .saturating_sub(Duration::from_millis(last.timestamp_ms))
                < self.interval
        }) {
            return Ok(());
        }
        let square = frame
            .square_rgba8(ROUND_VIDEO_EDGE_PX)
            .ok_or(CameraCaptureError::InvalidFrame)?;
        let sample =
            CapturedRgbaFrame::new(square.width, square.height, square.rgba, timestamp_ms)?;
        if frames.len() == MAX_CAPTURED_VIDEO_FRAMES {
            let mut retain = false;
            frames.retain(|_| {
                retain = !retain;
                retain
            });
            self.interval *= 2;
        }
        frames.push(sample);
        Ok(())
    }

    /// Active elapsed time, including time between retained samples.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }

    /// Whether the note has at least one sample to send.
    #[must_use]
    pub fn has_frames(&self) -> bool {
        !self.frames.is_empty()
    }

    /// Shares an immutable recording with the background encoder. Dropping
    /// the snapshot permits further recording without copying the samples.
    #[must_use]
    pub fn snapshot(&self) -> Arc<Vec<CapturedRgbaFrame>> {
        Arc::clone(&self.frames)
    }
}

fn boundary(frames: &[CapturedRgbaFrame], index: usize) -> Option<Duration> {
    if let Some(frame) = frames.get(index) {
        return Some(Duration::from_millis(frame.timestamp_ms));
    }
    if index != frames.len() {
        return None;
    }
    let last = frames.last()?;
    let step = frames
        .iter()
        .rev()
        .nth(1)
        .and_then(|previous| last.timestamp_ms.checked_sub(previous.timestamp_ms))
        .filter(|step| *step > 0)
        .map(Duration::from_millis)
        .unwrap_or(RoundVideoCapture::INITIAL_INTERVAL);
    Some(
        Duration::from_millis(last.timestamp_ms)
            .saturating_add(step)
            .min(RoundVideoCapture::LIMIT),
    )
}

/// Encodes a nonempty frame range from the original camera and microphone snapshots.
/// The exclusive end determines the sound cut even if only one frame is retained.
pub fn encode_round_video_selection(
    frames: &[CapturedRgbaFrame],
    edge_px: u32,
    microphone: &[f32],
    range: Range<usize>,
) -> Result<super::EncodedCameraVideo, CameraCaptureError> {
    if frames.is_empty() {
        return Err(CameraCaptureError::NoFrames);
    }
    let selected = frames
        .get(range.clone())
        .filter(|rows| !rows.is_empty() && rows.len() <= MAX_CAPTURED_VIDEO_FRAMES)
        .ok_or(CameraCaptureError::InvalidFrame)?;
    let start = Duration::from_millis(selected[0].timestamp_ms);
    let end = boundary(frames, range.end)
        .ok_or(CameraCaptureError::InvalidFrame)?
        .min(RoundVideoCapture::LIMIT);
    if end <= start
        || selected
            .windows(2)
            .any(|pair| pair[0].timestamp_ms >= pair[1].timestamp_ms)
    {
        return Err(CameraCaptureError::InvalidFrame);
    }
    let at = |time| super::round_audio::sample_at(time).min(microphone.len());
    let sound = &microphone[at(start)..at(end)];
    let edge = (edge_px.clamp(64, 384) / 16) * 16;
    super::encode_h264_mp4(selected, edge, edge, Some(end - start), sound)
}
