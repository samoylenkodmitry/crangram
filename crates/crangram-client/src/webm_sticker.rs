//! Pure-Rust transparent WebM (`VP9` + Matroska `BlockAdditions` alpha) video
//! sticker demuxer and decoder (`README.md:523`).
//!
//! Runs identically across desktop, iOS, Android, Web, watchOS, and CranOS
//! (`zkvm`) with zero platform FFI or `unsafe` code.

use std::sync::Arc;

use filmcraft_vp9::{Decoder as Vp9Decoder, Picture};
use thiserror::Error;

const EBML_MAGIC: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];
const MAX_WEBM_STICKER_BYTES: usize = 2 * 1024 * 1024;
const MAX_WEBM_STICKER_DIM: u32 = 1024;
const MAX_WEBM_STICKER_FRAMES: usize = 240;
const DEFAULT_TIMECODE_SCALE_NS: u64 = 1_000_000;
const DEFAULT_FRAME_DURATION_MS: u32 = 33;
const MIN_FRAME_DURATION_MS: u32 = 16;
const MAX_FRAME_DURATION_MS: u32 = 5_000;

// Matroska / WebM EBML element IDs.
const ID_EBML: u32 = 0x1A45_DFA3;
const ID_SEGMENT: u32 = 0x1853_8067;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMECODE_SCALE: u32 = 0x002A_D7B1;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_DEFAULT_DURATION: u32 = 0x0023_E383;
const ID_CODEC_ID: u32 = 0x86;
const ID_VIDEO: u32 = 0xE0;
const ID_ALPHA_MODE: u32 = 0x53C0;
const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_CLUSTER_TIMESTAMP: u32 = 0xE7;
const ID_SIMPLE_BLOCK: u32 = 0xA3;
const ID_BLOCK_GROUP: u32 = 0xA0;
const ID_BLOCK: u32 = 0xA1;
const ID_BLOCK_DURATION: u32 = 0x9B;
const ID_BLOCK_ADDITIONS: u32 = 0x75A1;
const ID_BLOCK_MORE: u32 = 0xA6;
const ID_BLOCK_ADD_ID: u32 = 0xEE;
const ID_BLOCK_ADDITIONAL: u32 = 0xA5;

/// Error returned when a WebM video sticker payload cannot be demuxed or decoded.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WebmStickerError {
    /// Payload does not start with a valid EBML/WebM header or exceeds size limits.
    #[error("invalid WebM sticker container: {0}")]
    InvalidContainer(String),
    /// WebM container does not contain a supported VP9 video track.
    #[error("WebM sticker has no supported VP9 video track")]
    UnsupportedCodec,
    /// VP9 bitstream decoding failed.
    #[error("VP9 sticker decode failed: {0}")]
    DecodeFailed(String),
    /// Decoded dimensions exceed safe sticker bounds.
    #[error("WebM sticker dimensions {width}x{height} exceed limit")]
    DimensionsExceeded {
        /// Frame width in pixels.
        width: u32,
        /// Frame height in pixels.
        height: u32,
    },
    /// Container produced zero decodable video frames.
    #[error("WebM sticker contains no decodable frames")]
    Empty,
}

/// One decoded RGBA8 animation frame of a WebM video sticker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebmStickerFrame {
    /// Frame display duration in milliseconds.
    pub duration_ms: u32,
    /// Straight RGBA8 pixel buffer (`width * height * 4` bytes).
    pub rgba: Arc<[u8]>,
}

/// Complete decoded frame sequence of a transparent WebM video sticker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedWebmSticker {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Whether an alpha channel (`BlockAdditions` `AddID=1`) was decoded.
    pub has_alpha: bool,
    /// Ordered animation frames in presentation order.
    pub frames: Vec<WebmStickerFrame>,
    /// Total animation loop duration in milliseconds.
    pub total_duration_ms: u32,
}

/// Returns `true` when `bytes` begins with the Matroska/WebM EBML header magic.
#[must_use]
pub fn is_webm_payload(bytes: &[u8]) -> bool {
    bytes.len() >= EBML_MAGIC.len() && bytes[..EBML_MAGIC.len()] == EBML_MAGIC
}

/// Demuxes a WebM video sticker and decodes its VP9 color + optional alpha
/// streams into RGBA8 frames ready for GPU display.
pub fn decode_webm_sticker(bytes: &[u8]) -> Result<DecodedWebmSticker, WebmStickerError> {
    if !is_webm_payload(bytes) {
        return Err(WebmStickerError::InvalidContainer(
            "missing EBML magic header".to_owned(),
        ));
    }
    if bytes.len() > MAX_WEBM_STICKER_BYTES {
        return Err(WebmStickerError::InvalidContainer(
            "payload exceeds 2 MiB sticker limit".to_owned(),
        ));
    }

    let container = demux_webm(bytes)?;
    let default_dur_ms = container
        .default_duration_ns
        .and_then(|ns| u32::try_from((ns / 1_000_000).max(1)).ok())
        .unwrap_or(DEFAULT_FRAME_DURATION_MS)
        .clamp(MIN_FRAME_DURATION_MS, MAX_FRAME_DURATION_MS);

    let mut color_dec = Vp9Decoder::new();
    let mut alpha_dec = Vp9Decoder::new();
    let mut width = 0u32;
    let mut height = 0u32;
    let mut has_alpha = container.alpha_mode;
    let mut decoded: Vec<(i64, Option<u32>, Arc<[u8]>)> = Vec::new();

    for packet in &container.packets {
        if decoded.len() >= MAX_WEBM_STICKER_FRAMES {
            break;
        }
        let color_pics = color_dec
            .decode(&packet.color, packet.pts_ms)
            .map_err(|err| WebmStickerError::DecodeFailed(err.to_string()))?;
        let alpha_pics = match packet.alpha.as_deref() {
            Some(alpha_bytes) => {
                has_alpha = true;
                alpha_dec
                    .decode(alpha_bytes, packet.pts_ms)
                    .map_err(|err| WebmStickerError::DecodeFailed(err.to_string()))?
            }
            None => Vec::new(),
        };

        for (idx, pic) in color_pics.iter().enumerate() {
            if decoded.len() >= MAX_WEBM_STICKER_FRAMES {
                break;
            }
            if pic.width == 0
                || pic.height == 0
                || pic.width > MAX_WEBM_STICKER_DIM
                || pic.height > MAX_WEBM_STICKER_DIM
            {
                return Err(WebmStickerError::DimensionsExceeded {
                    width: pic.width,
                    height: pic.height,
                });
            }
            if width == 0 {
                width = pic.width;
                height = pic.height;
            } else if pic.width != width || pic.height != height {
                continue;
            }
            let alpha_pic = alpha_pics.get(idx).or_else(|| alpha_pics.last());
            let rgba = picture_to_rgba(pic, alpha_pic);
            decoded.push((pic.pts, packet.duration_ms, Arc::from(rgba)));
        }
    }

    if decoded.is_empty() || width == 0 || height == 0 {
        return Err(WebmStickerError::Empty);
    }

    let mut frames = Vec::with_capacity(decoded.len());
    let mut total_duration_ms = 0u32;
    for idx in 0..decoded.len() {
        let (pts, explicit_dur, ref rgba) = decoded[idx];
        let duration_ms = explicit_dur
            .or_else(|| {
                decoded.get(idx + 1).and_then(|(next_pts, _, _)| {
                    let delta = next_pts.saturating_sub(pts);
                    (delta > 0).then(|| u32::try_from(delta).unwrap_or(MAX_FRAME_DURATION_MS))
                })
            })
            .unwrap_or(default_dur_ms)
            .clamp(MIN_FRAME_DURATION_MS, MAX_FRAME_DURATION_MS);
        total_duration_ms = total_duration_ms.saturating_add(duration_ms);
        frames.push(WebmStickerFrame {
            duration_ms,
            rgba: Arc::clone(rgba),
        });
    }

    Ok(DecodedWebmSticker {
        width,
        height,
        has_alpha,
        frames,
        total_duration_ms,
    })
}

struct DemuxedPacket {
    pts_ms: i64,
    duration_ms: Option<u32>,
    color: Vec<u8>,
    alpha: Option<Vec<u8>>,
}

struct DemuxedWebm {
    default_duration_ns: Option<u64>,
    alpha_mode: bool,
    packets: Vec<DemuxedPacket>,
}

struct TrackMeta {
    number: u64,
    track_type: u64,
    codec_id: String,
    default_duration_ns: Option<u64>,
    alpha_mode: bool,
}

fn demux_webm(bytes: &[u8]) -> Result<DemuxedWebm, WebmStickerError> {
    let mut pos = 0usize;
    let mut timecode_scale_ns = DEFAULT_TIMECODE_SCALE_NS;
    let mut selected_track: Option<TrackMeta> = None;
    let mut packets = Vec::new();

    while pos < bytes.len() {
        let (id, payload, next_pos) = read_element(bytes, pos)?;
        pos = next_pos;
        match id {
            ID_EBML => {}
            ID_SEGMENT => {
                parse_segment(
                    payload,
                    &mut timecode_scale_ns,
                    &mut selected_track,
                    &mut packets,
                )?;
                break;
            }
            _ => {}
        }
    }

    let Some(track) = selected_track else {
        return Err(WebmStickerError::UnsupportedCodec);
    };
    Ok(DemuxedWebm {
        default_duration_ns: track.default_duration_ns,
        alpha_mode: track.alpha_mode,
        packets,
    })
}

fn parse_segment(
    segment: &[u8],
    timecode_scale_ns: &mut u64,
    selected_track: &mut Option<TrackMeta>,
    packets: &mut Vec<DemuxedPacket>,
) -> Result<(), WebmStickerError> {
    let mut pos = 0usize;
    while pos < segment.len() {
        let (id, payload, next_pos) = read_element(segment, pos)?;
        pos = next_pos;
        match id {
            ID_INFO => parse_info(payload, timecode_scale_ns)?,
            ID_TRACKS => parse_tracks(payload, selected_track)?,
            ID_CLUSTER => {
                let Some(track) = selected_track.as_ref() else {
                    continue;
                };
                parse_cluster(payload, track.number, *timecode_scale_ns, packets)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_info(info: &[u8], timecode_scale_ns: &mut u64) -> Result<(), WebmStickerError> {
    let mut pos = 0usize;
    while pos < info.len() {
        let (id, payload, next_pos) = read_element(info, pos)?;
        pos = next_pos;
        if id == ID_TIMECODE_SCALE {
            let scale = read_be_u64(payload);
            if scale > 0 {
                *timecode_scale_ns = scale;
            }
        }
    }
    Ok(())
}

fn parse_tracks(
    tracks: &[u8],
    selected_track: &mut Option<TrackMeta>,
) -> Result<(), WebmStickerError> {
    let mut pos = 0usize;
    while pos < tracks.len() {
        let (id, payload, next_pos) = read_element(tracks, pos)?;
        pos = next_pos;
        if id != ID_TRACK_ENTRY {
            continue;
        }
        let meta = parse_track_entry(payload)?;
        if meta.track_type == 1 && meta.codec_id == "V_VP9" && selected_track.is_none() {
            *selected_track = Some(meta);
        }
    }
    Ok(())
}

fn parse_track_entry(entry: &[u8]) -> Result<TrackMeta, WebmStickerError> {
    let mut meta = TrackMeta {
        number: 0,
        track_type: 0,
        codec_id: String::new(),
        default_duration_ns: None,
        alpha_mode: false,
    };
    let mut pos = 0usize;
    while pos < entry.len() {
        let (id, payload, next_pos) = read_element(entry, pos)?;
        pos = next_pos;
        match id {
            ID_TRACK_NUMBER => meta.number = read_be_u64(payload),
            ID_TRACK_TYPE => meta.track_type = read_be_u64(payload),
            ID_DEFAULT_DURATION => {
                let ns = read_be_u64(payload);
                if ns > 0 {
                    meta.default_duration_ns = Some(ns);
                }
            }
            ID_CODEC_ID => {
                if let Ok(text) = core::str::from_utf8(payload) {
                    text.trim_end_matches('\0').clone_into(&mut meta.codec_id);
                }
            }
            ID_VIDEO => parse_video_settings(payload, &mut meta.alpha_mode)?,
            _ => {}
        }
    }
    Ok(meta)
}

fn parse_video_settings(video: &[u8], alpha_mode: &mut bool) -> Result<(), WebmStickerError> {
    let mut pos = 0usize;
    while pos < video.len() {
        let (id, payload, next_pos) = read_element(video, pos)?;
        pos = next_pos;
        if id == ID_ALPHA_MODE && read_be_u64(payload) == 1 {
            *alpha_mode = true;
        }
    }
    Ok(())
}

fn parse_cluster(
    cluster: &[u8],
    video_track: u64,
    timecode_scale_ns: u64,
    packets: &mut Vec<DemuxedPacket>,
) -> Result<(), WebmStickerError> {
    let mut pos = 0usize;
    let mut cluster_ts: u64 = 0;
    while pos < cluster.len() {
        if packets.len() >= MAX_WEBM_STICKER_FRAMES {
            break;
        }
        let (id, payload, next_pos) = read_element(cluster, pos)?;
        pos = next_pos;
        match id {
            ID_CLUSTER_TIMESTAMP => cluster_ts = read_be_u64(payload),
            ID_SIMPLE_BLOCK => {
                push_block_frames(
                    payload,
                    video_track,
                    cluster_ts,
                    timecode_scale_ns,
                    None,
                    None,
                    packets,
                );
            }
            ID_BLOCK_GROUP => {
                parse_block_group(payload, video_track, cluster_ts, timecode_scale_ns, packets)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_block_group(
    group: &[u8],
    video_track: u64,
    cluster_ts: u64,
    timecode_scale_ns: u64,
    packets: &mut Vec<DemuxedPacket>,
) -> Result<(), WebmStickerError> {
    let mut pos = 0usize;
    let mut block_bytes: Option<&[u8]> = None;
    let mut block_duration_ticks: Option<u64> = None;
    let mut alpha_bytes: Option<&[u8]> = None;

    while pos < group.len() {
        let (id, payload, next_pos) = read_element(group, pos)?;
        pos = next_pos;
        match id {
            ID_BLOCK => block_bytes = Some(payload),
            ID_BLOCK_DURATION => block_duration_ticks = Some(read_be_u64(payload)),
            ID_BLOCK_ADDITIONS => alpha_bytes = parse_block_additions(payload)?,
            _ => {}
        }
    }

    if let Some(block) = block_bytes {
        let dur_ms = block_duration_ticks.and_then(|ticks| {
            let ns = u128::from(ticks).saturating_mul(u128::from(timecode_scale_ns));
            let ms = ns / 1_000_000;
            u32::try_from(ms.max(1)).ok()
        });
        push_block_frames(
            block,
            video_track,
            cluster_ts,
            timecode_scale_ns,
            dur_ms,
            alpha_bytes,
            packets,
        );
    }
    Ok(())
}

fn parse_block_additions<'a>(additions: &'a [u8]) -> Result<Option<&'a [u8]>, WebmStickerError> {
    let mut pos = 0usize;
    while pos < additions.len() {
        let (id, payload, next_pos) = read_element(additions, pos)?;
        pos = next_pos;
        if id != ID_BLOCK_MORE {
            continue;
        }
        let mut inner = 0usize;
        let mut add_id = 1u64;
        let mut data: Option<&'a [u8]> = None;
        while inner < payload.len() {
            let (mid, mpayload, mnext) = read_element(payload, inner)?;
            inner = mnext;
            match mid {
                ID_BLOCK_ADD_ID => add_id = read_be_u64(mpayload),
                ID_BLOCK_ADDITIONAL => data = Some(mpayload),
                _ => {}
            }
        }
        if add_id == 1 && data.is_some() {
            return Ok(data);
        }
    }
    Ok(None)
}

fn push_block_frames(
    block: &[u8],
    video_track: u64,
    cluster_ts: u64,
    timecode_scale_ns: u64,
    duration_ms: Option<u32>,
    alpha_bytes: Option<&[u8]>,
    packets: &mut Vec<DemuxedPacket>,
) {
    let Some((track_num, header_len)) = read_vint_value(block) else {
        return;
    };
    if track_num != video_track || block.len() < header_len + 3 {
        return;
    }
    let rel_ts = i16::from_be_bytes([block[header_len], block[header_len + 1]]);
    let flags = block[header_len + 2];
    let body = &block[header_len + 3..];
    if body.is_empty() {
        return;
    }
    let ts_ticks = i128::from(cluster_ts) + i128::from(rel_ts);
    let pts_ms = ((ts_ticks.max(0) * i128::from(timecode_scale_ns)) / 1_000_000) as i64;
    let lacing = (flags >> 1) & 0x03;

    if lacing == 0 {
        packets.push(DemuxedPacket {
            pts_ms,
            duration_ms,
            color: body.to_vec(),
            alpha: alpha_bytes.map(ToOwned::to_owned),
        });
        return;
    }

    // Laced blocks carry multiple frames inside one block; alpha applies only to unlaced BlockGroups.
    for slice in split_laced_frames(body, lacing) {
        if !slice.is_empty() && packets.len() < MAX_WEBM_STICKER_FRAMES {
            packets.push(DemuxedPacket {
                pts_ms,
                duration_ms,
                color: slice.to_vec(),
                alpha: None,
            });
        }
    }
}

fn split_laced_frames(body: &[u8], lacing: u8) -> Vec<&[u8]> {
    let Some(&count_minus_one) = body.first() else {
        return Vec::new();
    };
    let count = usize::from(count_minus_one) + 1;
    let rest = &body[1..];
    match lacing {
        1 => split_xiph_lacing(rest, count),
        2 => {
            if !rest.len().is_multiple_of(count) || rest.is_empty() {
                return Vec::new();
            }
            let frame_len = rest.len() / count;
            rest.chunks(frame_len).collect()
        }
        3 => split_ebml_lacing(rest, count),
        _ => Vec::new(),
    }
}

fn split_xiph_lacing(data: &[u8], count: usize) -> Vec<&[u8]> {
    let mut pos = 0usize;
    let mut sizes = Vec::with_capacity(count);
    for _ in 0..count.saturating_sub(1) {
        let mut size = 0usize;
        loop {
            let Some(&b) = data.get(pos) else {
                return Vec::new();
            };
            pos += 1;
            size = size.saturating_add(usize::from(b));
            if b != 255 {
                break;
            }
        }
        sizes.push(size);
    }
    slice_by_sizes(&data[pos..], &sizes)
}

fn split_ebml_lacing(data: &[u8], count: usize) -> Vec<&[u8]> {
    let mut pos = 0usize;
    let mut sizes = Vec::with_capacity(count);
    let Some((first, len)) = read_vint_value(data) else {
        return Vec::new();
    };
    pos += len;
    let mut prev = first as i64;
    if prev < 0 {
        return Vec::new();
    }
    sizes.push(prev as usize);
    for _ in 1..count.saturating_sub(1) {
        let Some((raw, vlen)) = read_vint_value(&data[pos..]) else {
            return Vec::new();
        };
        pos += vlen;
        let bias = (1i64 << (7 * vlen - 1)) - 1;
        prev = prev.saturating_add(raw as i64 - bias);
        if prev < 0 {
            return Vec::new();
        }
        sizes.push(prev as usize);
    }
    slice_by_sizes(&data[pos..], &sizes)
}

fn slice_by_sizes<'a>(mut payload: &'a [u8], sizes: &[usize]) -> Vec<&'a [u8]> {
    let mut out = Vec::with_capacity(sizes.len() + 1);
    for &size in sizes {
        if size > payload.len() {
            return Vec::new();
        }
        let (head, tail) = payload.split_at(size);
        out.push(head);
        payload = tail;
    }
    out.push(payload);
    out
}

fn read_element(bytes: &[u8], offset: usize) -> Result<(u32, &[u8], usize), WebmStickerError> {
    let rest = bytes
        .get(offset..)
        .ok_or_else(|| WebmStickerError::InvalidContainer("unexpected EOF".to_owned()))?;
    let (id, id_len) = read_element_id(rest)
        .ok_or_else(|| WebmStickerError::InvalidContainer("invalid EBML element ID".to_owned()))?;
    let after_id = rest
        .get(id_len..)
        .ok_or_else(|| WebmStickerError::InvalidContainer("truncated EBML size".to_owned()))?;
    let (size_opt, size_len) = read_element_size(after_id).ok_or_else(|| {
        WebmStickerError::InvalidContainer("invalid EBML element size".to_owned())
    })?;
    let data_start = offset + id_len + size_len;
    let data_end = match size_opt {
        Some(len) => data_start
            .checked_add(usize::try_from(len).unwrap_or(usize::MAX))
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| {
                WebmStickerError::InvalidContainer("EBML element extends past EOF".to_owned())
            })?,
        None => bytes.len(),
    };
    Ok((id, &bytes[data_start..data_end], data_end))
}

fn read_element_id(data: &[u8]) -> Option<(u32, usize)> {
    let first = *data.first()?;
    let width = usize::try_from(first.leading_zeros()).ok()? + 1;
    if !(1..=4).contains(&width) || data.len() < width {
        return None;
    }
    let mut id = 0u32;
    for &b in &data[..width] {
        id = (id << 8) | u32::from(b);
    }
    Some((id, width))
}

fn read_element_size(data: &[u8]) -> Option<(Option<u64>, usize)> {
    let first = *data.first()?;
    let width = usize::try_from(first.leading_zeros()).ok()? + 1;
    if !(1..=8).contains(&width) || data.len() < width {
        return None;
    }
    let mask = if width == 8 {
        0u8
    } else {
        (1u8 << (8 - width)) - 1
    };
    let mut value = u64::from(first & mask);
    let mut all_ones = (first & mask) == mask;
    for &b in &data[1..width] {
        value = (value << 8) | u64::from(b);
        all_ones &= b == 0xFF;
    }
    if all_ones {
        Some((None, width))
    } else {
        Some((Some(value), width))
    }
}

fn read_vint_value(data: &[u8]) -> Option<(u64, usize)> {
    let (size_opt, width) = read_element_size(data)?;
    Some((size_opt?, width))
}

fn read_be_u64(bytes: &[u8]) -> u64 {
    let mut out = 0u64;
    for &b in bytes.iter().take(8) {
        out = (out << 8) | u64::from(b);
    }
    out
}

fn sample_u8(plane: &filmcraft_vp9::Plane, idx: usize, shift: u32) -> u8 {
    match plane {
        filmcraft_vp9::Plane::U8(buf) => buf.get(idx).copied().unwrap_or(0),
        filmcraft_vp9::Plane::U16(buf) => {
            let s = buf.get(idx).copied().unwrap_or(0);
            u8::try_from((s >> shift).min(255)).unwrap_or(255)
        }
    }
}

fn picture_to_rgba(pic: &Picture, alpha_pic: Option<&Picture>) -> Vec<u8> {
    let w = pic.width as usize;
    let h = pic.height as usize;
    let shift = pic.bit_depth.saturating_sub(8);
    let alpha_shift = alpha_pic.map_or(0, |a| a.bit_depth.saturating_sub(8));
    let sub_x = usize::from(pic.subsampling_x);
    let sub_y = usize::from(pic.subsampling_y);
    let max_cx = pic.chroma_width.saturating_sub(1) as usize;
    let max_cy = pic.chroma_height.saturating_sub(1) as usize;

    let mut rgba = vec![0u8; w * h * 4];
    let is_srgb = pic.color.color_space == 7;
    let color = pic.color;

    for row in 0..h {
        let y_row = row * pic.y_stride;
        let uv_row = (row >> sub_y).min(max_cy) * pic.uv_stride;
        let alpha_row = alpha_pic.map(|a| {
            let ay = if a.height as usize == h {
                row
            } else {
                (row * a.height as usize) / h.max(1)
            };
            ay * a.y_stride
        });
        for col in 0..w {
            let y_val = sample_u8(&pic.y, y_row + col, shift);
            let uv_idx = uv_row + (col >> sub_x).min(max_cx);
            let u_val = sample_u8(&pic.u, uv_idx, shift);
            let v_val = sample_u8(&pic.v, uv_idx, shift);

            let (r, g, b) = if is_srgb {
                // VP9 sRGB stores G in Y, B in U, R in V.
                (v_val, y_val, u_val)
            } else {
                yuv_to_rgb(y_val, u_val, v_val, color)
            };

            let a_val = match (alpha_pic, alpha_row) {
                (Some(a), Some(arow)) => {
                    let ax = if a.width as usize == w {
                        col
                    } else {
                        (col * a.width as usize) / w.max(1)
                    };
                    sample_u8(&a.y, arow + ax, alpha_shift)
                }
                _ => 255,
            };

            let dst = (row * w + col) * 4;
            rgba[dst] = r;
            rgba[dst + 1] = g;
            rgba[dst + 2] = b;
            rgba[dst + 3] = a_val;
        }
    }
    rgba
}

fn yuv_to_rgb(y: u8, u: u8, v: u8, color: filmcraft_vp9::ColorInfo) -> (u8, u8, u8) {
    let bt709 = matches!(color.color_space, 2 | 5);
    let full_range = color.full_range;
    let yf = if full_range {
        f32::from(y)
    } else {
        (f32::from(y) - 16.0) * (255.0 / 219.0)
    };
    let cb_scale = if full_range { 1.0 } else { 255.0 / 224.0 };
    let cb = (f32::from(u) - 128.0) * cb_scale;
    let cr = (f32::from(v) - 128.0) * cb_scale;

    let (r, g, b) = if bt709 {
        (
            yf + 1.5748 * cr,
            yf - 0.1873 * cb - 0.4681 * cr,
            yf + 1.8556 * cb,
        )
    } else {
        (
            yf + 1.402 * cr,
            yf - 0.344_136 * cb - 0.714_136 * cr,
            yf + 1.772 * cb,
        )
    };

    (
        r.round().clamp(0.0, 255.0) as u8,
        g.round().clamp(0.0, 255.0) as u8,
        b.round().clamp(0.0, 255.0) as u8,
    )
}
