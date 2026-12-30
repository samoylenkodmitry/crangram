// Embedded cover art extraction (MP3 ID3v2 APIC/PIC, MP4/M4A covr, FLAC PICTURE)
// and neutral fallback PNG artwork for Cranpose system media controls (Now Playing / MPRIS / SMTC).

use std::sync::OnceLock;

use cranpose_services::MediaArtwork;

const MAX_TAG_BYTES: usize = 2 * 1024 * 1024;
const MAX_COVER_BYTES: usize = 4 * 1024 * 1024;
const FALLBACK_COVER_DIM: u32 = 64;

/// Maximum header bytes read from an audio stream when probing for embedded cover art.
pub(crate) const ARTWORK_PROBE_BYTES: usize = 512 * 1024;

pub(crate) fn extract_embedded_artwork(bytes: &[u8]) -> Option<MediaArtwork> {
    extract_id3v2_artwork(bytes)
        .or_else(|| extract_mp4_artwork(bytes))
        .or_else(|| extract_flac_artwork(bytes))
}

pub(crate) fn default_audio_artwork() -> MediaArtwork {
    static FALLBACK: OnceLock<MediaArtwork> = OnceLock::new();
    FALLBACK
        .get_or_init(|| MediaArtwork::new(build_neutral_cover_png(), "image/png"))
        .clone()
}

fn validated_artwork(payload: &[u8], declared_mime: Option<&str>) -> Option<MediaArtwork> {
    if payload.len() < 12 || payload.len() > MAX_COVER_BYTES {
        return None;
    }
    let sniffed = sniff_image_mime(payload)?;
    let mime = match declared_mime {
        Some(raw) if raw.eq_ignore_ascii_case(sniffed) => sniffed,
        _ => sniffed,
    };
    Some(MediaArtwork::new(payload.to_vec(), mime))
}

fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn syncsafe_u32(b: &[u8]) -> Option<usize> {
    if b.len() < 4 || (b[0] | b[1] | b[2] | b[3]) & 0x80 != 0 {
        return None;
    }
    let val = (usize::from(b[0]) << 21)
        | (usize::from(b[1]) << 14)
        | (usize::from(b[2]) << 7)
        | usize::from(b[3]);
    Some(val)
}

fn be_u32(b: &[u8]) -> Option<usize> {
    let arr: [u8; 4] = b.get(..4)?.try_into().ok()?;
    usize::try_from(u32::from_be_bytes(arr)).ok()
}

fn be_u64(b: &[u8]) -> Option<usize> {
    let arr: [u8; 8] = b.get(..8)?.try_into().ok()?;
    usize::try_from(u64::from_be_bytes(arr)).ok()
}

fn extract_id3v2_artwork(bytes: &[u8]) -> Option<MediaArtwork> {
    if bytes.len() < 10 || &bytes[..3] != b"ID3" {
        return None;
    }
    let version = bytes[3];
    if !matches!(version, 2..=4) {
        return None;
    }
    let flags = bytes[5];
    let tag_size = syncsafe_u32(&bytes[6..10])?.min(MAX_TAG_BYTES);
    let end = (10usize.saturating_add(tag_size)).min(bytes.len());
    let mut pos = 10usize;

    // Skip optional extended header in ID3v2.3 / ID3v2.4.
    if version >= 3 && (flags & 0x40) != 0 && pos + 4 <= end {
        let ext_len = if version == 4 {
            syncsafe_u32(&bytes[pos..pos + 4])?
        } else {
            be_u32(&bytes[pos..pos + 4])?.saturating_add(4)
        };
        pos = pos.saturating_add(ext_len).min(end);
    }

    if version == 2 {
        parse_id3v22_frames(&bytes[pos..end])
    } else {
        parse_id3v23_v24_frames(&bytes[pos..end], version)
    }
}

fn parse_id3v22_frames(mut slice: &[u8]) -> Option<MediaArtwork> {
    while slice.len() >= 6 {
        let id = &slice[..3];
        if id == [0, 0, 0] {
            break;
        }
        let size =
            (usize::from(slice[3]) << 16) | (usize::from(slice[4]) << 8) | usize::from(slice[5]);
        if size == 0 || 6 + size > slice.len() {
            break;
        }
        let body = &slice[6..6 + size];
        if id == b"PIC"
            && let Some(art) = parse_id3_pic_body(body)
        {
            return Some(art);
        }
        slice = &slice[6 + size..];
    }
    None
}

fn parse_id3v23_v24_frames(mut slice: &[u8], version: u8) -> Option<MediaArtwork> {
    while slice.len() >= 10 {
        let id = &slice[..4];
        if id == [0, 0, 0, 0] {
            break;
        }
        let size = if version == 4 {
            syncsafe_u32(&slice[4..8])?
        } else {
            be_u32(&slice[4..8])?
        };
        if size == 0 || 10 + size > slice.len() {
            break;
        }
        let body = &slice[10..10 + size];
        if id == b"APIC"
            && let Some(art) = parse_id3_apic_body(body)
        {
            return Some(art);
        }
        slice = &slice[10 + size..];
    }
    None
}

fn parse_id3_pic_body(body: &[u8]) -> Option<MediaArtwork> {
    if body.len() < 6 {
        return None;
    }
    let encoding = body[0];
    let fmt = &body[1..4];
    let declared = if fmt.eq_ignore_ascii_case(b"PNG") {
        Some("image/png")
    } else if fmt.eq_ignore_ascii_case(b"JPG") {
        Some("image/jpeg")
    } else {
        None
    };
    let rest = skip_encoded_cstr(&body[5..], encoding)?;
    validated_artwork(rest, declared)
}

fn parse_id3_apic_body(body: &[u8]) -> Option<MediaArtwork> {
    if body.len() < 5 {
        return None;
    }
    let encoding = body[0];
    let after_enc = &body[1..];
    let mime_end = after_enc.iter().position(|&b| b == 0)?;
    let declared = std::str::from_utf8(&after_enc[..mime_end]).ok();
    // Skip NUL + picture type byte, then NUL-terminated description.
    let after_pic_type = after_enc.get(mime_end + 2..)?;
    let payload = skip_encoded_cstr(after_pic_type, encoding)?;
    validated_artwork(payload, declared)
}

fn skip_encoded_cstr(data: &[u8], encoding: u8) -> Option<&[u8]> {
    match encoding {
        1 | 2 => {
            let mut idx = 0usize;
            while idx + 1 < data.len() {
                if data[idx] == 0 && data[idx + 1] == 0 {
                    return data.get(idx + 2..);
                }
                idx += 2;
            }
            None
        }
        _ => {
            let end = data.iter().position(|&b| b == 0)?;
            data.get(end + 1..)
        }
    }
}

fn extract_mp4_artwork(bytes: &[u8]) -> Option<MediaArtwork> {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return None;
    }
    find_mp4_covr(bytes, 0)
}

fn find_mp4_covr(mut data: &[u8], depth: u8) -> Option<MediaArtwork> {
    if depth > 8 {
        return None;
    }
    while data.len() >= 8 {
        let raw_size = be_u32(&data[..4])?;
        let kind = &data[4..8];
        let (header_len, total_size) = match raw_size {
            0 => (8usize, data.len()),
            1 => (16usize, be_u64(data.get(8..16)?)?),
            n if n >= 8 => (8usize, n),
            _ => return None,
        };
        let box_end = total_size.min(data.len());
        if box_end < header_len {
            return None;
        }
        let body = &data[header_len..box_end];
        if kind == b"covr"
            && let Some(art) = extract_mp4_covr_data(body)
        {
            return Some(art);
        }
        if matches!(kind, b"moov" | b"udta" | b"ilst") {
            if let Some(art) = find_mp4_covr(body, depth + 1) {
                return Some(art);
            }
        } else if kind == b"meta"
            && body.len() > 4
            && let Some(art) = find_mp4_covr(&body[4..], depth + 1)
        {
            return Some(art);
        }
        if total_size > data.len() {
            break;
        }
        data = &data[total_size..];
    }
    None
}

fn extract_mp4_covr_data(mut data: &[u8]) -> Option<MediaArtwork> {
    while data.len() >= 16 {
        let size = be_u32(&data[..4])?;
        if size < 16 || size > data.len() {
            return None;
        }
        if &data[4..8] == b"data" {
            let type_indicator = be_u32(&data[8..12])?;
            let declared = match type_indicator {
                13 => Some("image/jpeg"),
                14 => Some("image/png"),
                _ => None,
            };
            if let Some(art) = validated_artwork(&data[16..size], declared) {
                return Some(art);
            }
        }
        data = &data[size..];
    }
    None
}

fn extract_flac_artwork(bytes: &[u8]) -> Option<MediaArtwork> {
    if bytes.len() < 8 || &bytes[..4] != b"fLaC" {
        return None;
    }
    let mut pos = 4usize;
    while pos + 4 <= bytes.len() {
        let header = bytes[pos];
        let is_last = (header & 0x80) != 0;
        let block_type = header & 0x7F;
        let block_len = (usize::from(bytes[pos + 1]) << 16)
            | (usize::from(bytes[pos + 2]) << 8)
            | usize::from(bytes[pos + 3]);
        pos += 4;
        let end = pos.saturating_add(block_len);
        if end > bytes.len() {
            break;
        }
        if block_type == 6
            && let Some(art) = parse_flac_picture(&bytes[pos..end])
        {
            return Some(art);
        }
        pos = end;
        if is_last {
            break;
        }
    }
    None
}

fn parse_flac_picture(body: &[u8]) -> Option<MediaArtwork> {
    let mut pos = 4usize; // skip picture type
    let mime_len = be_u32(body.get(pos..pos + 4)?)?;
    pos = pos.checked_add(4)?;
    let mime_bytes = body.get(pos..pos.checked_add(mime_len)?)?;
    let declared = std::str::from_utf8(mime_bytes).ok();
    pos = pos.checked_add(mime_len)?;

    let desc_len = be_u32(body.get(pos..pos + 4)?)?;
    pos = pos.checked_add(4)?.checked_add(desc_len)?;
    // Skip width, height, color depth, indexed colors (4 x u32).
    pos = pos.checked_add(16)?;
    let data_len = be_u32(body.get(pos..pos + 4)?)?;
    pos = pos.checked_add(4)?;
    let payload = body.get(pos..pos.checked_add(data_len)?)?;
    validated_artwork(payload, declared)
}

// Encodes a neutral 64x64 Liquid-Glass music-note cover PNG with zero external dependencies.
fn build_neutral_cover_png() -> Vec<u8> {
    let dim = FALLBACK_COVER_DIM as usize;
    let mut raw = Vec::with_capacity(dim * (1 + dim * 4));
    for y in 0..dim {
        raw.push(0); // PNG filter: None
        for x in 0..dim {
            let [r, g, b, a] = neutral_cover_pixel(x, y, dim);
            raw.extend_from_slice(&[r, g, b, a]);
        }
    }

    let mut png = Vec::with_capacity(raw.len() + 128);
    png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&FALLBACK_COVER_DIM.to_be_bytes());
    ihdr[4..8].copy_from_slice(&FALLBACK_COVER_DIM.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    write_png_chunk(&mut png, *b"IHDR", &ihdr);
    let idat = zlib_stored(&raw);
    write_png_chunk(&mut png, *b"IDAT", &idat);
    write_png_chunk(&mut png, *b"IEND", &[]);
    png
}

fn neutral_cover_pixel(x: usize, y: usize, dim: usize) -> [u8; 4] {
    let fx = x as f32 / dim as f32;
    let fy = y as f32 / dim as f32;
    let mut r = (24.0 + fx * 18.0 + fy * 10.0) as u8;
    let mut g = (62.0 + fx * 28.0 + (1.0 - fy) * 26.0) as u8;
    let mut b = (112.0 + (1.0 - fy) * 58.0 + fx * 24.0) as u8;

    // Draw a crisp centered music note glyph in bright frosted white.
    let in_stem = (34..=37).contains(&x) && (17..=43).contains(&y);
    let in_flag = (36..=48).contains(&x)
        && (17..=22).contains(&y)
        && (y as i32) <= 18 + (x as i32 - 36) / 3 + 4;
    let dx = x as f32 - 29.0;
    let dy = y as f32 - 43.0;
    let in_note_head = (dx * dx) / 49.0 + (dy * dy) / 28.0 <= 1.0;
    if in_stem || in_flag || in_note_head {
        r = 242;
        g = 248;
        b = 255;
    }
    [r, g, b, 255]
}

fn write_png_chunk(out: &mut Vec<u8>, tag: [u8; 4], data: &[u8]) {
    let len = u32::try_from(data.len()).unwrap_or(0);
    out.extend_from_slice(&len.to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(&tag);
    out.extend_from_slice(data);
    let crc = crc32_ieee(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 32);
    // Zlib header: CMF=0x78 (deflate, 32K window), FLG=0x01 (no dict, FCHECK).
    out.extend_from_slice(&[0x78, 0x01]);
    let mut offset = 0usize;
    while offset < data.len() {
        let chunk_len = (data.len() - offset).min(65_535);
        let is_final = offset + chunk_len == data.len();
        out.push(if is_final { 0x01 } else { 0x00 });
        let len_u16 = chunk_len as u16;
        out.extend_from_slice(&len_u16.to_le_bytes());
        out.extend_from_slice(&(!len_u16).to_le_bytes());
        out.extend_from_slice(&data[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % MOD_ADLER;
        s2 = (s2 + s1) % MOD_ADLER;
    }
    (s2 << 16) | s1
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}
