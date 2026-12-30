//! Pure-Rust photo subject cutout and white sticker outline pipeline (`README.md:513`).
//!
//! Performs border-seeded foreground extraction (preserving enclosed subject highlights),
//! exact `O(W * H)` Euclidean distance transform anti-aliased sticker outlines, and Telegram
//! 512px sticker canvas sizing with zero external dependencies or `unsafe` code.

use std::collections::VecDeque;

use crate::{
    MediaEditError, RgbaImage, decode_png, encode_png,
    media_editor::{MAX_EDITOR_DIMENSION, MAX_EDITOR_PIXELS},
};

/// Maximum Telegram static sticker edge length in pixels.
pub const MAX_STICKER_DIMENSION: u32 = 512;

/// Maximum configurable sticker outline radius in pixels.
pub const MAX_STICKER_OUTLINE_PX: u8 = 24;

/// Configuration for cutting a subject out of a photo and adding a sticker outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StickerCutoutOptions {
    /// Whether to flood-fill and remove the exterior photo background from image borders.
    pub remove_background: bool,
    /// Perceptual RGB color distance threshold (`10..=90`) for exterior background removal.
    pub tolerance: u8,
    /// Anti-aliased outline thickness around the foreground silhouette (`0..=24` pixels).
    pub outline_px: u8,
    /// RGBA8 color for the sticker outline (defaults to opaque white).
    pub outline_color: [u8; 4],
    /// Maximum output canvas width/height (`64..=512`, defaults to `512`).
    pub max_dimension: u32,
}

impl Default for StickerCutoutOptions {
    fn default() -> Self {
        Self {
            remove_background: true,
            tolerance: 36,
            outline_px: 10,
            outline_color: [255, 255, 255, 255],
            max_dimension: MAX_STICKER_DIMENSION,
        }
    }
}

/// Processed transparent sticker output from [`cutout_sticker_rgba`] or [`cutout_sticker_png`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StickerCutoutResult {
    /// Processed transparent RGBA8 sticker image (`<= 512x512`).
    pub image: RgbaImage,
    /// Encoded RGBA PNG payload ready for `stickers.createStickerSet`.
    pub png_bytes: Vec<u8>,
    /// Number of exterior background pixels cleared to transparent.
    pub removed_pixels: usize,
    /// Number of foreground subject pixels retained.
    pub foreground_pixels: usize,
    /// Number of border outline pixels painted around the silhouette.
    pub outline_pixels: usize,
}

/// Decodes a PNG image and runs [`cutout_sticker_rgba`].
pub fn cutout_sticker_png(
    bytes: &[u8],
    options: StickerCutoutOptions,
) -> Result<StickerCutoutResult, MediaEditError> {
    if bytes.is_empty() {
        return Err(MediaEditError::EmptyInput);
    }
    let rgba = decode_png(bytes)?;
    cutout_sticker_rgba(&rgba, options)
}

/// Extracts the foreground subject from an RGBA8 photo, fits it to Telegram's 512px sticker
/// bounds, paints an optional anti-aliased sticker outline, and encodes transparent PNG bytes.
pub fn cutout_sticker_rgba(
    source: &RgbaImage,
    options: StickerCutoutOptions,
) -> Result<StickerCutoutResult, MediaEditError> {
    let sw = source.width as usize;
    let sh = source.height as usize;
    if source.width == 0
        || source.height == 0
        || source.width > MAX_EDITOR_DIMENSION
        || source.height > MAX_EDITOR_DIMENSION
        || sw.saturating_mul(sh) > MAX_EDITOR_PIXELS
        || source.pixels.len() != sw.saturating_mul(sh).saturating_mul(4)
    {
        return Err(MediaEditError::InvalidDimensions);
    }

    let max_dim = options.max_dimension.clamp(64, MAX_STICKER_DIMENSION);
    let max_pad = ((max_dim - 2) / 2).min(u32::from(MAX_STICKER_OUTLINE_PX));
    let outline_px = u32::from(options.outline_px).min(max_pad) as u8;
    let pad = usize::from(outline_px);
    let inner_target = max_dim - (pad as u32) * 2;

    let scaled = fit_exact_longest_edge(source, inner_target);
    let inner_w = scaled.width as usize;
    let inner_h = scaled.height as usize;
    let out_w = inner_w + pad * 2;
    let out_h = inner_h + pad * 2;

    let mut pixels = vec![0u8; out_w * out_h * 4];
    for y in 0..inner_h {
        let src_row = y * inner_w * 4;
        let dst_row = ((y + pad) * out_w + pad) * 4;
        pixels[dst_row..dst_row + inner_w * 4]
            .copy_from_slice(&scaled.pixels[src_row..src_row + inner_w * 4]);
    }

    let removed_pixels = if options.remove_background {
        remove_exterior_background(
            &mut pixels,
            out_w,
            out_h,
            pad,
            inner_w,
            inner_h,
            options.tolerance.clamp(10, 90),
        )
    } else {
        0
    };

    let foreground_pixels = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] >= 128)
        .count();

    let outline_pixels = if outline_px > 0 && foreground_pixels > 0 {
        paint_outline(&mut pixels, out_w, out_h, outline_px, options.outline_color)
    } else {
        0
    };

    let image = RgbaImage {
        width: out_w as u32,
        height: out_h as u32,
        pixels,
    };
    let png_bytes = encode_png(&image, 6)?;
    Ok(StickerCutoutResult {
        image,
        png_bytes,
        removed_pixels,
        foreground_pixels,
        outline_pixels,
    })
}

fn fit_exact_longest_edge(source: &RgbaImage, target_edge: u32) -> RgbaImage {
    let longest = source.width.max(source.height);
    if longest == target_edge {
        return source.clone();
    }
    let scale = f64::from(target_edge) / f64::from(longest);
    let (dst_w, dst_h) = if source.width >= source.height {
        (
            target_edge,
            ((f64::from(source.height) * scale).round() as u32).clamp(1, target_edge),
        )
    } else {
        (
            ((f64::from(source.width) * scale).round() as u32).clamp(1, target_edge),
            target_edge,
        )
    };
    let sw = source.width as usize;
    let sh = source.height as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let mut out = vec![0u8; dw * dh * 4];
    for dy in 0..dh {
        let sy = ((dy * sh) + sh / 2) / dh;
        let sy = sy.min(sh - 1);
        for dx in 0..dw {
            let sx = ((dx * sw) + sw / 2) / dw;
            let sx = sx.min(sw - 1);
            let s_idx = (sy * sw + sx) * 4;
            let d_idx = (dy * dw + dx) * 4;
            out[d_idx..d_idx + 4].copy_from_slice(&source.pixels[s_idx..s_idx + 4]);
        }
    }
    RgbaImage {
        width: dst_w,
        height: dst_h,
        pixels: out,
    }
}

fn weighted_rgb_dist_sq(a: [u8; 3], b: [u8; 3]) -> i32 {
    let dr = i32::from(a[0]) - i32::from(b[0]);
    let dg = i32::from(a[1]) - i32::from(b[1]);
    let db = i32::from(a[2]) - i32::from(b[2]);
    2 * dr * dr + 4 * dg * dg + 3 * db * db
}

fn sample_border_background(
    pixels: &[u8],
    out_w: usize,
    pad: usize,
    inner_w: usize,
    inner_h: usize,
) -> Option<[u8; 3]> {
    let mut rs = Vec::with_capacity((inner_w + inner_h) * 2);
    let mut gs = Vec::with_capacity((inner_w + inner_h) * 2);
    let mut bs = Vec::with_capacity((inner_w + inner_h) * 2);
    let mut push = |x: usize, y: usize| {
        let i = (y * out_w + x) * 4;
        if pixels[i + 3] >= 128 {
            rs.push(pixels[i]);
            gs.push(pixels[i + 1]);
            bs.push(pixels[i + 2]);
        }
    };
    let x0 = pad;
    let x1 = pad + inner_w - 1;
    let y0 = pad;
    let y1 = pad + inner_h - 1;
    for x in x0..=x1 {
        push(x, y0);
        if y1 > y0 {
            push(x, y1);
        }
    }
    for y in (y0 + 1)..y1 {
        push(x0, y);
        if x1 > x0 {
            push(x1, y);
        }
    }
    if rs.is_empty() {
        return None;
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    Some([rs[mid], gs[mid], bs[mid]])
}

fn remove_exterior_background(
    pixels: &mut [u8],
    out_w: usize,
    out_h: usize,
    pad: usize,
    inner_w: usize,
    inner_h: usize,
    tolerance: u8,
) -> usize {
    let Some(bg) = sample_border_background(pixels, out_w, pad, inner_w, inner_h) else {
        return 0;
    };
    let tol = i32::from(tolerance);
    let bg_thresh = 9 * tol * tol;
    let step_tol = tol / 2 + 10;
    let step_thresh = 9 * step_tol * step_tol;

    let total = out_w * out_h;
    let mut visited = vec![false; total];
    let mut queue = VecDeque::with_capacity((inner_w + inner_h) * 2);

    let x0 = pad;
    let x1 = pad + inner_w - 1;
    let y0 = pad;
    let y1 = pad + inner_h - 1;
    let mut try_seed = |x: usize, y: usize| {
        let idx = y * out_w + x;
        if visited[idx] {
            return;
        }
        let i = idx * 4;
        let px = [pixels[i], pixels[i + 1], pixels[i + 2]];
        if pixels[i + 3] < 16 || weighted_rgb_dist_sq(px, bg) <= bg_thresh {
            visited[idx] = true;
            queue.push_back((x, y));
        }
    };
    for x in x0..=x1 {
        try_seed(x, y0);
        try_seed(x, y1);
    }
    for y in y0..=y1 {
        try_seed(x0, y);
        try_seed(x1, y);
    }

    let mut removed_indices = Vec::new();
    while let Some((x, y)) = queue.pop_front() {
        let idx = y * out_w + x;
        let i = idx * 4;
        let cur_rgb = [pixels[i], pixels[i + 1], pixels[i + 2]];
        let cur_opaque = pixels[i + 3] >= 16;
        if cur_opaque {
            removed_indices.push(idx);
        }
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx < x0 || nx > x1 || ny < y0 || ny > y1 {
                continue;
            }
            let n_idx = ny * out_w + nx;
            if visited[n_idx] {
                continue;
            }
            let ni = n_idx * 4;
            let n_rgb = [pixels[ni], pixels[ni + 1], pixels[ni + 2]];
            let is_transparent = pixels[ni + 3] < 16;
            let matches_bg = weighted_rgb_dist_sq(n_rgb, bg) <= bg_thresh;
            let matches_neighbor =
                !cur_opaque || weighted_rgb_dist_sq(n_rgb, cur_rgb) <= step_thresh;
            if is_transparent || (matches_bg && matches_neighbor) {
                visited[n_idx] = true;
                queue.push_back((nx, ny));
            }
        }
    }

    // Never erase an entire uniform image to blank transparency.
    let opaque_total = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] >= 16)
        .count();
    if removed_indices.len() >= opaque_total {
        return 0;
    }

    for &idx in &removed_indices {
        let i = idx * 4;
        pixels[i] = 0;
        pixels[i + 1] = 0;
        pixels[i + 2] = 0;
        pixels[i + 3] = 0;
    }

    // 1px soft edge feather along pixels immediately touching the cut-out backdrop.
    let feather_hi = 9 * (tol + 18) * (tol + 18);
    let span = (feather_hi - bg_thresh).max(1) as f32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let idx = y * out_w + x;
            if visited[idx] {
                continue;
            }
            let touches_bg = (x > x0 && visited[idx - 1])
                || (x < x1 && visited[idx + 1])
                || (y > y0 && visited[idx - out_w])
                || (y < y1 && visited[idx + out_w]);
            if !touches_bg {
                continue;
            }
            let i = idx * 4;
            let d = weighted_rgb_dist_sq([pixels[i], pixels[i + 1], pixels[i + 2]], bg);
            if d < feather_hi {
                let frac = ((d - bg_thresh).max(0) as f32 / span).clamp(0.15, 1.0);
                pixels[i + 3] = (f32::from(pixels[i + 3]) * frac).round() as u8;
            }
        }
    }

    removed_indices.len()
}

fn edt_1d(f: &[f32], out: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    for q in 1..n {
        let qf = q as f32;
        let fq = f[q];
        loop {
            let vk = v[k];
            let vkf = vk as f32;
            let s = ((fq + qf * qf) - (f[vk] + vkf * vkf)) / (2.0 * (qf - vkf));
            if s <= z[k] {
                if k == 0 {
                    v[0] = q;
                    z[0] = f32::NEG_INFINITY;
                    z[1] = f32::INFINITY;
                    break;
                }
                k -= 1;
            } else {
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f32::INFINITY;
                break;
            }
        }
    }
    k = 0;
    for (q, slot) in out.iter_mut().enumerate() {
        let qf = q as f32;
        while z[k + 1] < qf {
            k += 1;
        }
        let d = qf - v[k] as f32;
        *slot = d * d + f[v[k]];
    }
}

fn paint_outline(
    pixels: &mut [u8],
    w: usize,
    h: usize,
    outline_px: u8,
    outline_color: [u8; 4],
) -> usize {
    const INF: f32 = 1e12;
    let mut dist = vec![INF; w * h];
    for (idx, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if px[3] >= 128 {
            dist[idx] = 0.0;
        }
    }

    let max_side = w.max(h);
    let mut buf_in = vec![0.0f32; max_side];
    let mut buf_out = vec![0.0f32; max_side];
    let mut v = vec![0usize; max_side];
    let mut z = vec![0.0f32; max_side + 1];

    // Row pass.
    for y in 0..h {
        let row = y * w;
        buf_in[..w].copy_from_slice(&dist[row..row + w]);
        edt_1d(&buf_in[..w], &mut buf_out[..w], &mut v[..w], &mut z[..=w]);
        dist[row..row + w].copy_from_slice(&buf_out[..w]);
    }
    // Column pass.
    for x in 0..w {
        for y in 0..h {
            buf_in[y] = dist[y * w + x];
        }
        edt_1d(&buf_in[..h], &mut buf_out[..h], &mut v[..h], &mut z[..=h]);
        for y in 0..h {
            dist[y * w + x] = buf_out[y];
        }
    }

    let radius = f32::from(outline_px);
    let limit_sq = (radius + 0.5) * (radius + 0.5);
    let [or, og, ob, oa_max] = outline_color;
    let mut outline_pixels = 0usize;

    for (idx, &d_sq) in dist.iter().enumerate() {
        if d_sq <= 0.0 || d_sq > limit_sq {
            continue;
        }
        let d = d_sq.sqrt();
        let coverage = (radius + 0.5 - d).clamp(0.0, 1.0);
        let oa = (coverage * f32::from(oa_max)).round() as u8;
        if oa == 0 {
            continue;
        }
        let i = idx * 4;
        let sa = f32::from(pixels[i + 3]) / 255.0;
        let da = f32::from(oa) / 255.0;
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 0.0 {
            continue;
        }
        let blend = |src: u8, dst: u8| -> u8 {
            ((f32::from(src) * sa + f32::from(dst) * da * (1.0 - sa)) / out_a)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        pixels[i] = blend(pixels[i], or);
        pixels[i + 1] = blend(pixels[i + 1], og);
        pixels[i + 2] = blend(pixels[i + 2], ob);
        pixels[i + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        outline_pixels += 1;
    }

    outline_pixels
}
