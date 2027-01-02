//! Pure-Rust MP4 video probing, keyframe-aligned trimming, bitrate/GOP recompression,
//! and cover-frame selection for the pre-send media editor (`README.md:560`, `README.md:562`).

use std::{io::Cursor, time::Duration};

use crangram_voip::tgcalls::BaselineH264Encoder;
use mp4_track::{
    Codec, FourCc, Mp4Reader, Mp4Writer, SampleInput, TrackConfig, TrackKind, WriterConfig,
};

use crate::{
    CapturedRgbaFrame,
    camera_capture::{build_avc_config, split_annex_b_nals},
    media::MAX_FILE_BYTES,
    media_editor::{
        MediaDeliveryFormat, MediaEditError, MediaEditSpec, MediaQuality, ProcessedMedia,
        RgbaImage, resize_bilinear, scaled_dimensions,
    },
};

/// Presentation times of the frames available for a static profile picture.
/// MP4 stores frames in decode order. Apply composition offsets before ordering
/// them and map the first visible frame to the beginning of the clip.
#[must_use]
pub fn profile_video_frames(source: &[u8]) -> Option<Vec<Duration>> {
    let input = Mp4Reader::open(Cursor::new(source)).ok()?;
    if input.is_fragmented() {
        return None;
    }
    let track = input
        .tracks()
        .iter()
        .find(|t| t.kind == TrackKind::Video && t.enabled)?;
    if track.timescale == 0 || track.sample_count == 0 || track.width < 1.0 || track.height < 1.0 {
        return None;
    }
    let mut decode = 0_i64;
    let mut times = Vec::new();
    for sample in input.samples(track.id).ok()? {
        let composition = i64::try_from(sample.cts_offset).ok()?;
        times.push(decode.checked_add(composition)?);
        decode = decode.checked_add(i64::from(sample.duration))?;
    }
    times.sort_unstable();
    times.dedup();
    let first = *times.first()?;
    let scale = u64::from(track.timescale);
    let duration = u64::try_from(decode).ok()?;
    let mut frames = Vec::with_capacity(times.len());
    for timestamp in times {
        let ticks = timestamp.abs_diff(first);
        if ticks >= duration {
            break;
        }
        frames.push(
            Duration::from_secs(ticks / scale)
                + Duration::from_nanos((ticks % scale) * 1_000_000_000 / scale),
        );
    }
    (!frames.is_empty()).then_some(frames)
}

/// Container metadata probed from a non-fragmented MP4 video clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoProbe {
    /// Total playback duration in milliseconds.
    pub duration_ms: u32,
    /// Video frame width in pixels.
    pub width: u32,
    /// Video frame height in pixels.
    pub height: u32,
    /// Whether the container carries an enabled audio track.
    pub has_audio: bool,
    /// Total video sample count.
    pub sample_count: u32,
    /// Sorted presentation timestamps (milliseconds) of every sync keyframe.
    pub keyframe_ms: Vec<u32>,
}

/// Inclusive start / exclusive end trim range for pre-send video editing (`README.md:560`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoTrimRange {
    /// Inclusive trim start in milliseconds (`0` = start of clip).
    pub start_ms: u32,
    /// Exclusive trim end in milliseconds (`0` = full clip duration).
    pub end_ms: u32,
}

impl VideoTrimRange {
    /// Full untrimmed video range.
    pub const FULL: Self = Self {
        start_ms: 0,
        end_ms: 0,
    };

    /// Returns `true` when this trim range shortens a clip of `total_duration_ms`.
    #[must_use]
    pub const fn is_active(self, total_duration_ms: u32) -> bool {
        self.start_ms > 0 || (self.end_ms > 0 && self.end_ms < total_duration_ms)
    }

    /// Resolves `(start_ms, end_ms)` clamped to `total_duration_ms`, or `None` if invalid.
    #[must_use]
    pub const fn resolve(self, total_duration_ms: u32) -> Option<(u32, u32)> {
        if total_duration_ms == 0 {
            return None;
        }
        let end = if self.end_ms == 0 || self.end_ms > total_duration_ms {
            total_duration_ms
        } else {
            self.end_ms
        };
        if self.start_ms >= end {
            return None;
        }
        Some((self.start_ms, end))
    }
}

/// Cover-frame choice for outgoing video attachments (`README.md:562`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum VideoCoverSelection {
    /// Let Telegram derive the default first-frame thumbnail.
    #[default]
    DefaultFrame,
    /// Use the frame at a chosen timestamp in milliseconds (`video_timestamp`).
    TimestampMs(u32),
    /// Upload a custom cover frame image (`video_cover` `InputPhoto` + `thumb`) with an optional timestamp hint.
    CustomImage {
        /// Encoded cover photo bytes (PNG or JPEG).
        bytes: Vec<u8>,
        /// Optional timestamp in milliseconds corresponding to this cover frame.
        timestamp_ms: Option<u32>,
    },
}

impl VideoCoverSelection {
    /// Returns the chosen cover timestamp in milliseconds, if any.
    #[must_use]
    pub const fn timestamp_ms(&self) -> Option<u32> {
        match self {
            Self::DefaultFrame => None,
            Self::TimestampMs(ms) => Some(*ms),
            Self::CustomImage { timestamp_ms, .. } => *timestamp_ms,
        }
    }

    /// Returns the custom cover image bytes, if a custom image was selected.
    #[must_use]
    pub fn custom_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::CustomImage { bytes, .. } => Some(bytes.as_slice()),
            Self::DefaultFrame | Self::TimestampMs(_) => None,
        }
    }
}

/// Processed video metadata returned alongside upload bytes by [`crate::process_media_bytes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessedVideo {
    /// Playback duration of the output clip.
    pub duration: Duration,
    /// Whether the clip should send as a muted looping GIF (`nosound_video` + `DocumentAttributeAnimated`).
    pub muted_gif: bool,
    /// Selected cover frame timestamp in seconds relative to the trimmed clip start (`video_timestamp`).
    pub cover_timestamp_secs: Option<i32>,
    /// Optional custom cover frame image bytes to upload as `video_cover` + `thumb`.
    pub cover_image_bytes: Option<Vec<u8>>,
}

/// Probes duration, dimensions, audio presence, and keyframe timestamps of an MP4 video.
#[must_use]
pub fn probe_video_mp4(source: &[u8]) -> Option<VideoProbe> {
    let input = Mp4Reader::open(Cursor::new(source)).ok()?;
    if input.is_fragmented() {
        return None;
    }
    let track = input
        .tracks()
        .iter()
        .find(|t| t.kind == TrackKind::Video && t.enabled)?;
    if track.width < 1.0
        || track.height < 1.0
        || track.sample_count == 0
        || track.timescale == 0
        || track.duration == 0
    {
        return None;
    }
    let has_audio = input
        .tracks()
        .iter()
        .any(|t| t.kind == TrackKind::Audio && t.enabled && t.sample_count > 0);

    let mut pts_ticks = 0u64;
    let mut keyframe_ms = Vec::new();
    for sample in input.samples(track.id).ok()? {
        if sample.is_sync {
            let ms = ticks_to_ms(pts_ticks, track.timescale);
            keyframe_ms.push(ms);
        }
        pts_ticks = pts_ticks.saturating_add(u64::from(sample.duration));
    }
    let duration_ms = ticks_to_ms(pts_ticks.max(track.duration), track.timescale).max(1);
    Some(VideoProbe {
        duration_ms,
        width: track.width as u32,
        height: track.height as u32,
        has_audio,
        sample_count: track.sample_count,
        keyframe_ms,
    })
}

/// Re-encodes raw RGBA frames at a resolution and quality capped by [`MediaQuality`] into a
/// baseline H.264 MP4 container in pure safe Rust.
pub fn recompress_rgba_video(
    frames: &[CapturedRgbaFrame],
    quality: MediaQuality,
) -> Result<Vec<u8>, MediaEditError> {
    if frames.is_empty() {
        return Err(MediaEditError::EmptyInput);
    }
    let max_edge = match quality {
        MediaQuality::Original => 1920u32,
        MediaQuality::High => 1080u32,
        MediaQuality::Standard => 720u32,
        MediaQuality::Compact => 480u32,
    };
    let src_w = frames[0].width;
    let src_h = frames[0].height;
    let (scaled_w, scaled_h) = if src_w.max(src_h) > max_edge {
        scaled_dimensions(src_w, src_h, max_edge)
    } else {
        (src_w, src_h)
    };
    let target_w = align16(scaled_w);
    let target_h = align16(scaled_h);

    let mut encoder = BaselineH264Encoder::new();
    let mut sps: Option<Vec<u8>> = None;
    let mut pps: Option<Vec<u8>> = None;
    let mut samples: Vec<(Vec<u8>, u32, bool)> = Vec::with_capacity(frames.len());
    let mut total_ms = 0u64;

    for (idx, frame) in frames.iter().enumerate() {
        let resized = if frame.width != target_w || frame.height != target_h {
            let img = RgbaImage::new(frame.width, frame.height, frame.rgba.clone())?;
            resize_bilinear(&img, target_w, target_h)
        } else {
            RgbaImage::new(frame.width, frame.height, frame.rgba.clone())?
        };
        let annex_b =
            encoder.encode_rgba_sized(&resized.pixels, target_w, target_h, target_w, target_h);
        if annex_b.is_empty() {
            return Err(MediaEditError::UnsupportedVideoEdit);
        }
        let mut avcc_sample = Vec::with_capacity(annex_b.len());
        let mut is_sync = false;
        for nal in split_annex_b_nals(&annex_b) {
            let Some(&first) = nal.first() else {
                continue;
            };
            match first & 0x1F {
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
                nal_type => {
                    if nal_type == 5 {
                        is_sync = true;
                    }
                    let len = u32::try_from(nal.len())
                        .map_err(|_| MediaEditError::UnsupportedVideoEdit)?;
                    avcc_sample.extend_from_slice(&len.to_be_bytes());
                    avcc_sample.extend_from_slice(nal);
                }
            }
        }
        if avcc_sample.is_empty() {
            continue;
        }
        let delta_ms = frames
            .get(idx + 1)
            .map_or(100u64, |next| {
                next.timestamp_ms.saturating_sub(frame.timestamp_ms)
            })
            .clamp(33, 500);
        total_ms = total_ms.saturating_add(delta_ms);
        samples.push((avcc_sample, delta_ms as u32, is_sync));
    }

    let (Some(sps), Some(pps)) = (sps, pps) else {
        return Err(MediaEditError::UnsupportedVideoEdit);
    };
    if samples.is_empty() {
        return Err(MediaEditError::UnsupportedVideoEdit);
    }

    let mut writer = Mp4Writer::new(
        Cursor::new(Vec::new()),
        WriterConfig {
            movie_timescale: 1000,
            ..WriterConfig::default()
        },
    )
    .map_err(|_| MediaEditError::UnsupportedVideoEdit)?;
    let track_id = writer
        .add_track(TrackConfig {
            kind: TrackKind::Video,
            timescale: 1000,
            language: "und".to_owned(),
            handler_name: "CranGram Video".to_owned(),
            codec: Codec::H264 {
                entry: FourCc::new(*b"avc1"),
                config: build_avc_config(&sps, &pps),
            },
            width: target_w as f64,
            height: target_h as f64,
            edit_list: Vec::new(),
        })
        .map_err(|_| MediaEditError::UnsupportedVideoEdit)?;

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
            .map_err(|_| MediaEditError::UnsupportedVideoEdit)?;
    }

    let bytes = writer
        .finish()
        .map_err(|_| MediaEditError::UnsupportedVideoEdit)?
        .into_inner();
    if bytes.len() > MAX_FILE_BYTES {
        return Err(MediaEditError::TooLarge);
    }
    Ok(bytes)
}

#[derive(Clone)]
struct VideoSampleRecord {
    pts_ticks: u64,
    duration: u32,
    cts_offset: i32,
    is_sync: bool,
    data: Vec<u8>,
}

pub(crate) fn prepare_video(
    source: &[u8],
    file_name: &str,
    mime_type: &str,
    spec: &MediaEditSpec,
) -> Result<ProcessedMedia, MediaEditError> {
    let muted_gif = spec.delivery == MediaDeliveryFormat::MutedGif;
    if muted_gif && spec.has_image_only_edits() {
        return Err(MediaEditError::UnsupportedAnimation);
    }

    let cover_image_bytes = match &spec.video_cover {
        VideoCoverSelection::CustomImage { bytes, .. } => {
            if bytes.is_empty() {
                return Err(MediaEditError::EmptyInput);
            }
            if bytes.len() > MAX_FILE_BYTES {
                return Err(MediaEditError::TooLarge);
            }
            Some(bytes.clone())
        }
        VideoCoverSelection::DefaultFrame | VideoCoverSelection::TimestampMs(_) => None,
    };

    let requires_remux = muted_gif
        || spec.video_trim != VideoTrimRange::FULL
        || spec.quality != MediaQuality::Original;

    let err_kind = if muted_gif {
        MediaEditError::UnsupportedAnimation
    } else {
        MediaEditError::UnsupportedVideoEdit
    };

    let input = match Mp4Reader::open(Cursor::new(source)) {
        Ok(reader) => reader,
        Err(_) if !requires_remux => {
            // Non-MP4 container (e.g. WebM/MOV) with no trim/recompress/mute: pass through cleanly.
            let cover_timestamp_secs = spec.video_cover.timestamp_ms().map(|ms| (ms / 1000) as i32);
            return Ok(ProcessedMedia {
                video: Some(ProcessedVideo {
                    duration: Duration::from_secs(0),
                    muted_gif: false,
                    cover_timestamp_secs,
                    cover_image_bytes,
                }),
                bytes: source.to_vec(),
                file_name: file_name.to_owned(),
                mime_type: mime_type.to_owned(),
                width: 0,
                height: 0,
            });
        }
        Err(_) => return Err(err_kind),
    };

    let video_track = input
        .tracks()
        .iter()
        .find(|t| t.kind == TrackKind::Video && t.enabled)
        .ok_or_else(|| err_kind.clone())?;
    let valid_codec = !muted_gif || matches!(video_track.codec, Codec::H264 { .. });
    if input.is_fragmented()
        || !valid_codec
        || video_track.width < 1.0
        || video_track.height < 1.0
        || video_track.sample_count == 0
        || video_track.timescale == 0
        || video_track.duration == 0
    {
        return Err(err_kind);
    }

    let mut all_video = Vec::with_capacity(video_track.sample_count as usize);
    let mut pts_ticks = 0u64;
    let mut budget = MAX_FILE_BYTES;
    for sample in input
        .samples(video_track.id)
        .map_err(|_| err_kind.clone())?
    {
        let start = usize::try_from(sample.offset).map_err(|_| err_kind.clone())?;
        let size = sample.size as usize;
        budget = budget.checked_sub(size).ok_or(MediaEditError::TooLarge)?;
        let data = source
            .get(start..start.saturating_add(size))
            .ok_or_else(|| err_kind.clone())?;
        let cts_offset = i32::try_from(sample.cts_offset).map_err(|_| err_kind.clone())?;
        all_video.push(VideoSampleRecord {
            pts_ticks,
            duration: sample.duration,
            cts_offset,
            is_sync: sample.is_sync,
            data: data.to_vec(),
        });
        pts_ticks = pts_ticks.saturating_add(u64::from(sample.duration));
    }
    if all_video.is_empty() {
        return Err(err_kind);
    }

    let total_duration_ms =
        ticks_to_ms(pts_ticks.max(video_track.duration), video_track.timescale).max(1);
    let trimmed = spec.video_trim.is_active(total_duration_ms);
    let (req_start_ms, req_end_ms) = if spec.video_trim != VideoTrimRange::FULL {
        spec.video_trim
            .resolve(total_duration_ms)
            .ok_or(MediaEditError::InvalidVideoTrim)?
    } else {
        (0, total_duration_ms)
    };

    // Pass through untouched when no remuxing, trimming, muting, or recompression is needed.
    if !requires_remux {
        let cover_timestamp_secs = spec
            .video_cover
            .timestamp_ms()
            .map(|ms| (ms.min(total_duration_ms) / 1000) as i32);
        return Ok(ProcessedMedia {
            video: Some(ProcessedVideo {
                duration: Duration::from_millis(u64::from(total_duration_ms)),
                muted_gif: false,
                cover_timestamp_secs,
                cover_image_bytes,
            }),
            bytes: source.to_vec(),
            file_name: file_name.to_owned(),
            mime_type: "video/mp4".to_owned(),
            width: video_track.width as u32,
            height: video_track.height as u32,
        });
    }

    // 1. Keyframe-aligned trim selection.
    let start_ticks = ms_to_ticks(req_start_ms, video_track.timescale);
    let end_ticks = ms_to_ticks(req_end_ms, video_track.timescale);
    let first_idx = if trimmed {
        let raw_idx = all_video
            .iter()
            .position(|s| s.pts_ticks >= start_ticks)
            .unwrap_or(0);
        // Snap backward to the nearest sync keyframe so output is independently decodable.
        (0..=raw_idx)
            .rev()
            .find(|&i| all_video[i].is_sync)
            .unwrap_or(0)
    } else {
        0
    };
    let snapped_start_ticks = all_video[first_idx].pts_ticks;
    let snapped_start_ms = ticks_to_ms(snapped_start_ticks, video_track.timescale);

    let mut selected: Vec<VideoSampleRecord> = Vec::new();
    for sample in &all_video[first_idx..] {
        if trimmed && !selected.is_empty() && sample.pts_ticks >= end_ticks {
            break;
        }
        selected.push(sample.clone());
    }
    if selected.is_empty() {
        selected.push(all_video[first_idx].clone());
    }

    // 2. Pure-Rust H.264 bitstream recompression (NAL SEI/filler stripping + GOP/temporal thinning).
    if spec.quality != MediaQuality::Original
        && let Codec::H264 { config, .. } = &video_track.codec
    {
        let len_size = usize::from(config.nal_length_size.clamp(1, 4));
        for sample in &mut selected {
            sample.data = strip_h264_non_vcl_nals(&sample.data, len_size);
        }
        selected = thin_video_samples(selected, spec.quality);
    }

    // 3. Remux video (+ matching audio slice when not MutedGif) into a fresh MP4 container.
    let mut output = Mp4Writer::new(
        Cursor::new(Vec::new()),
        WriterConfig {
            movie_timescale: input.movie_timescale(),
            ..WriterConfig::default()
        },
    )
    .map_err(|_| err_kind.clone())?;

    let video_out_id = output
        .add_track(TrackConfig {
            kind: TrackKind::Video,
            timescale: video_track.timescale,
            language: video_track.language.clone(),
            handler_name: String::new(),
            codec: video_track.codec.clone(),
            width: video_track.width,
            height: video_track.height,
            edit_list: if trimmed || spec.quality != MediaQuality::Original {
                Vec::new()
            } else {
                video_track.edit_list.clone()
            },
        })
        .map_err(|_| err_kind.clone())?;

    let mut out_video_ticks = 0u64;
    for sample in &selected {
        out_video_ticks = out_video_ticks.saturating_add(u64::from(sample.duration));
        output
            .write_sample(
                video_out_id,
                &SampleInput {
                    data: &sample.data,
                    duration: sample.duration,
                    cts_offset: sample.cts_offset,
                    is_sync: sample.is_sync,
                },
            )
            .map_err(|_| err_kind.clone())?;
    }

    let out_duration_ms = ticks_to_ms(out_video_ticks, video_track.timescale).max(1);
    let out_end_ms = snapped_start_ms.saturating_add(out_duration_ms);

    // Copy synchronized audio samples when keeping sound.
    if !muted_gif
        && let Some(audio_track) = input.tracks().iter().find(|t| {
            t.kind == TrackKind::Audio && t.enabled && t.sample_count > 0 && t.timescale > 0
        })
    {
        let audio_start_ticks = ms_to_ticks(snapped_start_ms, audio_track.timescale);
        let audio_end_ticks = ms_to_ticks(out_end_ms, audio_track.timescale);
        let mut audio_samples = Vec::new();
        let mut audio_pts = 0u64;
        for sample in input
            .samples(audio_track.id)
            .map_err(|_| err_kind.clone())?
        {
            let end_of_sample = audio_pts.saturating_add(u64::from(sample.duration));
            if end_of_sample > audio_start_ticks && audio_pts < audio_end_ticks {
                let start = usize::try_from(sample.offset).map_err(|_| err_kind.clone())?;
                let size = sample.size as usize;
                if let Some(slice) = source.get(start..start.saturating_add(size)) {
                    audio_samples.push((slice, sample.duration, sample.cts_offset, sample.is_sync));
                }
            }
            audio_pts = end_of_sample;
        }
        if !audio_samples.is_empty() {
            let audio_out_id = output
                .add_track(TrackConfig {
                    kind: TrackKind::Audio,
                    timescale: audio_track.timescale,
                    language: audio_track.language.clone(),
                    handler_name: String::new(),
                    codec: audio_track.codec.clone(),
                    width: 0.0,
                    height: 0.0,
                    edit_list: if trimmed {
                        Vec::new()
                    } else {
                        audio_track.edit_list.clone()
                    },
                })
                .map_err(|_| err_kind.clone())?;
            for (data, duration, cts_offset, is_sync) in audio_samples {
                let cts = i32::try_from(cts_offset).map_err(|_| err_kind.clone())?;
                output
                    .write_sample(
                        audio_out_id,
                        &SampleInput {
                            data,
                            duration,
                            cts_offset: cts,
                            is_sync,
                        },
                    )
                    .map_err(|_| err_kind.clone())?;
            }
        }
    }

    let bytes = output.finish().map_err(|_| err_kind)?.into_inner();
    if bytes.len() > MAX_FILE_BYTES {
        return Err(MediaEditError::TooLarge);
    }

    let cover_timestamp_secs = spec.video_cover.timestamp_ms().map(|ms| {
        let relative = ms.saturating_sub(snapped_start_ms).min(out_duration_ms);
        (relative / 1000) as i32
    });
    let base = file_name.rsplit_once('.').map_or(file_name, |(b, _)| b);
    let out_duration = if trimmed || spec.quality != MediaQuality::Original {
        Duration::from_millis(u64::from(out_duration_ms))
    } else {
        input.duration()
    };

    Ok(ProcessedMedia {
        video: Some(ProcessedVideo {
            duration: out_duration,
            muted_gif,
            cover_timestamp_secs,
            cover_image_bytes,
        }),
        bytes,
        file_name: format!("{base}.mp4"),
        mime_type: "video/mp4".to_owned(),
        width: video_track.width as u32,
        height: video_track.height as u32,
    })
}

fn strip_h264_non_vcl_nals(sample: &[u8], len_size: usize) -> Vec<u8> {
    if len_size == 0 || len_size > 4 || sample.len() <= len_size {
        return sample.to_vec();
    }
    let mut out = Vec::with_capacity(sample.len());
    let mut pos = 0usize;
    let mut kept_any = false;
    while pos + len_size <= sample.len() {
        let mut nal_len = 0usize;
        for &b in &sample[pos..pos + len_size] {
            nal_len = (nal_len << 8) | usize::from(b);
        }
        let body_start = pos + len_size;
        let Some(body_end) = body_start.checked_add(nal_len) else {
            return sample.to_vec();
        };
        if body_end > sample.len() {
            return sample.to_vec();
        }
        let body = &sample[body_start..body_end];
        let nal_type = body.first().map_or(0, |b| b & 0x1F);
        // Strip non-VCL SEI (6) and Filler Data (12) while keeping all VCL & parameter set NALs.
        if nal_type != 6 && nal_type != 12 {
            out.extend_from_slice(&sample[pos..body_end]);
            kept_any = true;
        }
        pos = body_end;
    }
    if kept_any && pos == sample.len() {
        out
    } else {
        sample.to_vec()
    }
}

fn thin_video_samples(
    samples: Vec<VideoSampleRecord>,
    quality: MediaQuality,
) -> Vec<VideoSampleRecord> {
    if samples.len() <= 1 || matches!(quality, MediaQuality::Original | MediaQuality::High) {
        return samples;
    }
    let sync_indices: Vec<usize> = samples
        .iter()
        .enumerate()
        .filter_map(|(idx, s)| s.is_sync.then_some(idx))
        .collect();

    if sync_indices.len() >= 2 {
        let stride = if quality == MediaQuality::Compact && sync_indices.len() >= 4 {
            2usize
        } else {
            1usize
        };
        let kept_indices: Vec<usize> = sync_indices.into_iter().step_by(stride).collect();
        let mut out = Vec::with_capacity(kept_indices.len());
        for (pos, &idx) in kept_indices.iter().enumerate() {
            let next_idx = kept_indices.get(pos + 1).copied().unwrap_or(samples.len());
            let span_dur: u32 = samples[idx..next_idx]
                .iter()
                .fold(0u32, |acc, s| acc.saturating_add(s.duration));
            let mut rec = samples[idx].clone();
            rec.duration = span_dur.max(1);
            rec.cts_offset = 0;
            out.push(rec);
        }
        return out;
    }

    // Single GOP with no B-frame reordering (`cts_offset == 0`): safely truncate trailing P-frames.
    let no_b_frames = samples.iter().all(|s| s.cts_offset == 0);
    if !no_b_frames {
        return samples;
    }
    let keep_count = match quality {
        MediaQuality::Compact => 1usize,
        MediaQuality::Standard => (samples.len() / 2).max(1),
        MediaQuality::Original | MediaQuality::High => samples.len(),
    };
    if keep_count >= samples.len() {
        return samples;
    }
    let dropped_dur: u32 = samples[keep_count..]
        .iter()
        .fold(0u32, |acc, s| acc.saturating_add(s.duration));
    let mut out = samples[..keep_count].to_vec();
    if let Some(last) = out.last_mut() {
        last.duration = last.duration.saturating_add(dropped_dur);
    }
    out
}

fn ticks_to_ms(ticks: u64, timescale: u32) -> u32 {
    if timescale == 0 {
        return 0;
    }
    let ms = ticks.saturating_mul(1000) / u64::from(timescale);
    u32::try_from(ms).unwrap_or(u32::MAX)
}

fn ms_to_ticks(ms: u32, timescale: u32) -> u64 {
    u64::from(ms).saturating_mul(u64::from(timescale)) / 1000
}

fn align16(v: u32) -> u32 {
    ((v.max(16) + 8) / 16 * 16).clamp(16, 1920)
}
