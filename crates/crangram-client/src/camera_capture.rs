//! Live camera capture helpers for circular round video notes (`README.md:642`)
//! and live / dual-camera stories (`README.md:928`).
//!
//! Cranpose supplies upright frames. The pure-Rust baseline encoder writes
//! the H.264 track through the ISO-BMFF muxer.

mod round_audio;
mod round_video;
use std::io::Cursor;

use crangram_voip::tgcalls::BaselineH264Encoder;
use mp4_track::{
    AvcConfig, Codec, FourCc, Mp4Writer, SampleInput, TrackConfig, TrackKind, WriterConfig,
};
pub use round_video::{RoundVideoCapture, encode_round_video_selection};
use thiserror::Error;

use crate::media_editor::{RgbaImage, encode_png};

/// Default square resolution for live-recorded Telegram circular video notes.
pub const ROUND_VIDEO_EDGE_PX: u32 = 240;
/// Maximum number of frames buffered for an in-chat live round video recording.
pub const MAX_CAPTURED_VIDEO_FRAMES: usize = 300;
const VIDEO_TIMESCALE: u32 = 90_000;

/// Error returned while encoding live camera frames into a round video or story asset.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum CameraCaptureError {
    /// No camera frames were captured before finalizing.
    #[error("capture at least one camera frame before sending")]
    NoFrames,
    /// Frame dimensions or RGBA buffer length were invalid.
    #[error("invalid camera frame buffer")]
    InvalidFrame,
    /// H.264 encoding or MP4 muxing failed.
    #[error("video encoding failed: {0}")]
    EncodeFailed(String),
}

/// One upright RGBA8 frame captured from Cranpose's cross-platform camera service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedRgbaFrame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Straight RGBA8 pixel bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
    /// Elapsed capture timestamp in milliseconds from start of recording.
    pub timestamp_ms: u64,
}

impl CapturedRgbaFrame {
    /// Validates and constructs a [`CapturedRgbaFrame`].
    pub fn new(
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        timestamp_ms: u64,
    ) -> Result<Self, CameraCaptureError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or(CameraCaptureError::InvalidFrame)?;
        if width == 0 || height == 0 || rgba.len() != expected {
            return Err(CameraCaptureError::InvalidFrame);
        }
        Ok(Self {
            width,
            height,
            rgba,
            timestamp_ms,
        })
    }
}

/// Corner placement for the secondary camera PiP window in dual-camera stories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DualCameraPipCorner {
    /// Top-left corner.
    #[default]
    TopLeft,
    /// Top-right corner.
    TopRight,
    /// Bottom-left corner.
    BottomLeft,
    /// Bottom-right corner.
    BottomRight,
}

impl DualCameraPipCorner {
    /// Cycles clockwise to the next PiP corner.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::TopLeft => Self::TopRight,
            Self::TopRight => Self::BottomRight,
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
        }
    }

    /// Short human-readable label for the UI corner badge.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top-Left",
            Self::TopRight => "Top-Right",
            Self::BottomLeft => "Bottom-Left",
            Self::BottomRight => "Bottom-Right",
        }
    }
}

/// Encoded H.264 MP4 output produced from live camera frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedCameraVideo {
    /// Spec-compliant ISO-BMFF MP4 bytes (`avc1` H.264 track).
    pub bytes: Vec<u8>,
    /// Output video width in pixels.
    pub width: u32,
    /// Output video height in pixels.
    pub height: u32,
    /// Duration rounded to whole seconds (minimum 1).
    pub duration_secs: i32,
}

/// Encodes captured camera frames into a square H.264 MP4 suitable for Telegram
/// circular round video notes (`DocumentAttributeVideo { round_message: true }`).
pub fn encode_round_video_mp4(
    frames: &[CapturedRgbaFrame],
    edge_px: u32,
) -> Result<EncodedCameraVideo, CameraCaptureError> {
    encode_round_video_with_audio(frames, edge_px, &[])
}

/// Encodes a circular video note with synchronized mono 48 kHz microphone PCM.
/// An empty slice produces a video-only file for a muted recording.
pub fn encode_round_video_with_audio(
    frames: &[CapturedRgbaFrame],
    edge_px: u32,
    microphone: &[f32],
) -> Result<EncodedCameraVideo, CameraCaptureError> {
    let count = frames.len().min(MAX_CAPTURED_VIDEO_FRAMES);
    encode_round_video_selection(&frames[..count], edge_px, microphone, 0..count)
}

/// Encodes captured camera frames into an H.264 MP4 suitable for live or
/// dual-camera Telegram stories.
pub fn encode_story_video_mp4(
    frames: &[CapturedRgbaFrame],
    target_w: u32,
    target_h: u32,
) -> Result<EncodedCameraVideo, CameraCaptureError> {
    let aligned_w = (target_w.clamp(64, 384) / 16) * 16;
    let aligned_h = (target_h.clamp(64, 384) / 16) * 16;
    encode_h264_mp4(frames, aligned_w, aligned_h, None, &[])
}

/// Composites a primary camera frame with an optional secondary (front/back) PiP
/// frame into straight RGBA8 pixels, preserving aspect ratio and adding a crisp
/// rounded border around the PiP inset.
pub fn composite_dual_camera_rgba(
    primary: &CapturedRgbaFrame,
    pip: Option<&CapturedRgbaFrame>,
    corner: DualCameraPipCorner,
) -> Result<CapturedRgbaFrame, CameraCaptureError> {
    let mut out = primary.rgba.clone();
    let pw = primary.width as usize;
    let ph = primary.height as usize;
    let Some(pip_frame) = pip else {
        return CapturedRgbaFrame::new(primary.width, primary.height, out, primary.timestamp_ms);
    };

    let pip_w = ((pw * 34) / 100).max(16).min(pw.saturating_sub(8));
    let pip_h = ((pip_w * pip_frame.height as usize) / (pip_frame.width as usize).max(1))
        .max(16)
        .min((ph * 42) / 100)
        .min(ph.saturating_sub(8));
    let margin = (pw.min(ph) / 24).clamp(4, 20);
    let border = (pw.min(ph) / 120).clamp(1, 3);
    let radius = (pip_w.min(pip_h) / 7).max(4) as i32;

    let ox = match corner {
        DualCameraPipCorner::TopLeft | DualCameraPipCorner::BottomLeft => margin,
        DualCameraPipCorner::TopRight | DualCameraPipCorner::BottomRight => {
            pw.saturating_sub(pip_w + margin)
        }
    };
    let oy = match corner {
        DualCameraPipCorner::TopLeft | DualCameraPipCorner::TopRight => margin,
        DualCameraPipCorner::BottomLeft | DualCameraPipCorner::BottomRight => {
            ph.saturating_sub(pip_h + margin)
        }
    };

    let sw = pip_frame.width as usize;
    let sh = pip_frame.height as usize;
    for dy in 0..pip_h {
        for dx in 0..pip_w {
            if !inside_rounded_rect(dx as i32, dy as i32, pip_w as i32, pip_h as i32, radius) {
                continue;
            }
            let dst = ((oy + dy) * pw + (ox + dx)) * 4;
            let on_border = dx < border
                || dy < border
                || dx + border >= pip_w
                || dy + border >= pip_h
                || !inside_rounded_rect(
                    (dx as i32) - border as i32,
                    (dy as i32) - border as i32,
                    (pip_w as i32) - (border as i32) * 2,
                    (pip_h as i32) - (border as i32) * 2,
                    (radius - border as i32).max(1),
                );
            if on_border {
                out[dst] = 255;
                out[dst + 1] = 255;
                out[dst + 2] = 255;
                out[dst + 3] = 235;
                continue;
            }
            let sx = (dx * sw) / pip_w;
            let sy = (dy * sh) / pip_h;
            let src = (sy * sw + sx) * 4;
            if let Some(px) = pip_frame.rgba.get(src..src + 4) {
                out[dst] = px[0];
                out[dst + 1] = px[1];
                out[dst + 2] = px[2];
                out[dst + 3] = 255;
            }
        }
    }

    CapturedRgbaFrame::new(primary.width, primary.height, out, primary.timestamp_ms)
}

/// Composites a primary camera frame with an optional secondary PiP camera frame
/// and encodes the result as a PNG ready for [`crate::StoryDraft`].
pub fn composite_dual_camera_png(
    primary: &CapturedRgbaFrame,
    pip: Option<&CapturedRgbaFrame>,
    corner: DualCameraPipCorner,
) -> Result<Vec<u8>, CameraCaptureError> {
    let composited = composite_dual_camera_rgba(primary, pip, corner)?;
    let img = RgbaImage::new(composited.width, composited.height, composited.rgba)
        .map_err(|err| CameraCaptureError::EncodeFailed(err.to_string()))?;
    encode_png(&img, 4).map_err(|err| CameraCaptureError::EncodeFailed(err.to_string()))
}

fn inside_rounded_rect(x: i32, y: i32, w: i32, h: i32, r: i32) -> bool {
    if x < 0 || y < 0 || x >= w || y >= h {
        return false;
    }
    let rx = if x < r {
        r - x
    } else if x >= w - r {
        x - (w - r - 1)
    } else {
        0
    };
    let ry = if y < r {
        r - y
    } else if y >= h - r {
        y - (h - r - 1)
    } else {
        0
    };
    rx * rx + ry * ry <= r * r
}

fn encode_h264_mp4(
    frames: &[CapturedRgbaFrame],
    target_w: u32,
    target_h: u32,
    note_duration: Option<std::time::Duration>,
    microphone: &[f32],
) -> Result<EncodedCameraVideo, CameraCaptureError> {
    if frames.is_empty() {
        return Err(CameraCaptureError::NoFrames);
    }

    let capped = &frames[..frames.len().min(MAX_CAPTURED_VIDEO_FRAMES)];
    let mut encoder = BaselineH264Encoder::new();
    let mut sps: Option<Vec<u8>> = None;
    let mut pps: Option<Vec<u8>> = None;
    let mut samples: Vec<(Vec<u8>, u32, bool)> = Vec::with_capacity(capped.len());

    // The last frame has no successor. Repeat the last observed interval.
    let mut previous_step_ms = RoundVideoCapture::INITIAL_INTERVAL.as_millis() as u64;
    let mut total_ms = 0u64;

    for (idx, frame) in capped.iter().enumerate() {
        let annex_b =
            encoder.encode_rgba_sized(&frame.rgba, frame.width, frame.height, target_w, target_h);
        if annex_b.is_empty() {
            return Err(CameraCaptureError::InvalidFrame);
        }
        let mut avcc_sample = Vec::with_capacity(annex_b.len());
        let mut is_sync = false;
        for nal in split_annex_b_nals(&annex_b) {
            let Some(&first) = nal.first() else {
                continue;
            };
            let nal_type = first & 0x1F;
            match nal_type {
                7 => {
                    if sps.is_none() {
                        sps = Some(nal.to_vec());
                    }
                }
                8 => {
                    if pps.is_none() {
                        pps = Some(nal.to_vec());
                    }
                }
                _ => {
                    if nal_type == 5 {
                        is_sync = true;
                    }
                    let len = u32::try_from(nal.len())
                        .map_err(|_| CameraCaptureError::EncodeFailed("NAL too large".into()))?;
                    avcc_sample.extend_from_slice(&len.to_be_bytes());
                    avcc_sample.extend_from_slice(nal);
                }
            }
        }
        if avcc_sample.is_empty() {
            continue;
        }
        let next_step = capped
            .get(idx + 1)
            .map(|next| next.timestamp_ms.saturating_sub(frame.timestamp_ms))
            .filter(|&delta| delta > 0);
        let step_ms = if let Some(duration) = note_duration {
            let remaining = u64::try_from(duration.as_millis())
                .unwrap_or(u64::MAX)
                .saturating_sub(total_ms);
            if remaining == 0 {
                break;
            }
            // The first omitted frame defines the exact end of a trimmed note.
            next_step.unwrap_or(remaining).min(remaining)
        } else {
            next_step.unwrap_or(previous_step_ms).clamp(16, 2_000)
        };
        previous_step_ms = step_ms;
        total_ms = total_ms.saturating_add(step_ms);
        let dur_ticks = u32::try_from((step_ms * u64::from(VIDEO_TIMESCALE)) / 1_000)
            .unwrap_or(9_000)
            .max(1);
        samples.push((avcc_sample, dur_ticks, is_sync));
    }

    let (Some(sps), Some(pps)) = (sps, pps) else {
        return Err(CameraCaptureError::EncodeFailed(
            "H.264 encoder did not emit SPS/PPS".to_owned(),
        ));
    };
    if samples.is_empty() {
        return Err(CameraCaptureError::NoFrames);
    }

    let avc_config = build_avc_config(&sps, &pps);
    let mut writer = Mp4Writer::new(
        Cursor::new(Vec::new()),
        WriterConfig {
            movie_timescale: VIDEO_TIMESCALE,
            ..WriterConfig::default()
        },
    )
    .map_err(|err| CameraCaptureError::EncodeFailed(err.to_string()))?;

    let track_id = writer
        .add_track(TrackConfig {
            kind: TrackKind::Video,
            timescale: VIDEO_TIMESCALE,
            language: "und".to_owned(),
            handler_name: "VideoHandler".to_owned(),
            codec: Codec::H264 {
                entry: FourCc::new(*b"avc1"),
                config: avc_config,
            },
            width: target_w as f64,
            height: target_h as f64,
            edit_list: Vec::new(),
        })
        .map_err(|err| CameraCaptureError::EncodeFailed(err.to_string()))?;

    if !microphone.is_empty() {
        round_audio::write_track(&mut writer, microphone, total_ms)?;
    }

    for (data, duration, is_sync) in &samples {
        writer
            .write_sample(
                track_id,
                &SampleInput {
                    data,
                    duration: *duration,
                    cts_offset: 0,
                    is_sync: *is_sync,
                },
            )
            .map_err(|err| CameraCaptureError::EncodeFailed(err.to_string()))?;
    }

    let bytes = writer
        .finish()
        .map_err(|err| CameraCaptureError::EncodeFailed(err.to_string()))?
        .into_inner();
    let duration_secs = i32::try_from((total_ms.div_ceil(1_000)).max(1)).unwrap_or(1);

    Ok(EncodedCameraVideo {
        bytes,
        width: target_w,
        height: target_h,
        duration_secs,
    })
}

pub(crate) fn split_annex_b_nals(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0usize;
    while i + 3 <= data.len() {
        if i + 4 <= data.len() && data[i..i + 4] == [0, 0, 0, 1] {
            starts.push((i, i + 4));
            i += 4;
        } else if data[i..i + 3] == [0, 0, 1] {
            starts.push((i, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(starts.len());
    for (idx, &(_, payload_start)) in starts.iter().enumerate() {
        let end = starts.get(idx + 1).map_or(data.len(), |&(s, _)| s);
        if payload_start < end {
            out.push(&data[payload_start..end]);
        }
    }
    out
}

pub(crate) fn build_avc_config(sps: &[u8], pps: &[u8]) -> AvcConfig {
    let profile = sps.get(1).copied().unwrap_or(66);
    let profile_compat = sps.get(2).copied().unwrap_or(0xC0);
    let level = sps.get(3).copied().unwrap_or(30);
    let sps_len = u16::try_from(sps.len()).unwrap_or(u16::MAX);
    let pps_len = u16::try_from(pps.len()).unwrap_or(u16::MAX);
    let mut raw = Vec::with_capacity(11 + sps.len() + pps.len());
    raw.push(1);
    raw.push(profile);
    raw.push(profile_compat);
    raw.push(level);
    raw.push(0xFF);
    raw.push(0xE1);
    raw.extend_from_slice(&sps_len.to_be_bytes());
    raw.extend_from_slice(sps);
    raw.push(1);
    raw.extend_from_slice(&pps_len.to_be_bytes());
    raw.extend_from_slice(pps);
    AvcConfig {
        raw,
        profile,
        profile_compat,
        level,
        nal_length_size: 4,
        sps: vec![sps.to_vec()],
        pps: vec![pps.to_vec()],
        sidecars: Vec::new(),
    }
}
