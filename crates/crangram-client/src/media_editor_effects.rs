//! Pure-Rust photo adjustments (exposure, contrast, saturation, warmth, blur), freeform crop
//! handle math, and movable text, arrow, and sticker overlay rasterization (`README.md:543-545`).

use crate::media_editor::{
    CropRect, DrawPoint, DrawStrokeColor, MAX_CROP_PERMILLE, MIN_CROP_PERMILLE, RgbaImage,
};

/// Maximum box-blur radius supported by the pre-send photo editor.
pub const MAX_BLUR_RADIUS: u8 = 12;

/// Non-destructive tone, color, and blur adjustments baked into edited photos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhotoAdjustments {
    /// Exposure shift (`-100..=100`, where `0` is neutral).
    pub exposure: i8,
    /// Contrast adjustment (`-100..=100`, where `0` is neutral).
    pub contrast: i8,
    /// Color saturation adjustment (`-100..=100`, where `-100` is grayscale and `0` is neutral).
    pub saturation: i8,
    /// Color temperature warmth (`-100..=100`, negative is cooler, positive is warmer).
    pub warmth: i8,
    /// Separable blur radius in pixels (`0..=12`).
    pub blur_radius: u8,
}

impl PhotoAdjustments {
    /// Returns `true` when all adjustments are neutral (`0`).
    #[must_use]
    pub const fn is_identity(self) -> bool {
        self.exposure == 0
            && self.contrast == 0
            && self.saturation == 0
            && self.warmth == 0
            && self.blur_radius == 0
    }

    /// Clamps every adjustment parameter into its supported range.
    #[must_use]
    pub const fn normalized(self) -> Self {
        Self {
            exposure: clamp_i8(self.exposure, -100, 100),
            contrast: clamp_i8(self.contrast, -100, 100),
            saturation: clamp_i8(self.saturation, -100, 100),
            warmth: clamp_i8(self.warmth, -100, 100),
            blur_radius: if self.blur_radius > MAX_BLUR_RADIUS {
                MAX_BLUR_RADIUS
            } else {
                self.blur_radius
            },
        }
    }
}

/// Interactive handle on the crop overlay rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropHandle {
    /// Top-left corner handle.
    TopLeft,
    /// Top-right corner handle.
    TopRight,
    /// Bottom-left corner handle.
    BottomLeft,
    /// Bottom-right corner handle.
    BottomRight,
    /// Translate the entire crop rectangle without resizing.
    Move,
}

/// Moves or resizes `rect` according to `handle` and normalized delta (`dx_permille`, `dy_permille`).
#[must_use]
pub fn adjust_crop_rect(
    rect: CropRect,
    handle: CropHandle,
    dx_permille: i16,
    dy_permille: i16,
) -> CropRect {
    let n = rect.normalized();
    let mut left = i32::from(n.left_permille);
    let mut top = i32::from(n.top_permille);
    let mut right = i32::from(n.left_permille) + i32::from(n.width_permille);
    let mut bottom = i32::from(n.top_permille) + i32::from(n.height_permille);
    let min_span = i32::from(MIN_CROP_PERMILLE);
    let max_span = i32::from(MAX_CROP_PERMILLE);
    let dx = i32::from(dx_permille);
    let dy = i32::from(dy_permille);

    match handle {
        CropHandle::TopLeft => {
            left = (left + dx).clamp(0, right - min_span);
            top = (top + dy).clamp(0, bottom - min_span);
        }
        CropHandle::TopRight => {
            right = (right + dx).clamp(left + min_span, max_span);
            top = (top + dy).clamp(0, bottom - min_span);
        }
        CropHandle::BottomLeft => {
            left = (left + dx).clamp(0, right - min_span);
            bottom = (bottom + dy).clamp(top + min_span, max_span);
        }
        CropHandle::BottomRight => {
            right = (right + dx).clamp(left + min_span, max_span);
            bottom = (bottom + dy).clamp(top + min_span, max_span);
        }
        CropHandle::Move => {
            let w = right - left;
            let h = bottom - top;
            left = (left + dx).clamp(0, max_span - w);
            top = (top + dy).clamp(0, max_span - h);
            right = left + w;
            bottom = top + h;
        }
    }

    CropRect {
        left_permille: left as u16,
        top_permille: top as u16,
        width_permille: (right - left) as u16,
        height_permille: (bottom - top) as u16,
    }
    .normalized()
}

/// Built-in crisp vector sticker badges available in the photo overlay editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StickerBadgeKind {
    /// Five-point star sticker.
    #[default]
    Star,
    /// Heart sticker.
    Heart,
    /// Checkmark badge sticker.
    Check,
    /// Lightning bolt sticker.
    Bolt,
    /// Four-point sparkle sticker.
    Sparkle,
}

impl StickerBadgeKind {
    /// All built-in sticker badge shapes in display order.
    pub const ALL: [Self; 5] = [
        Self::Star,
        Self::Heart,
        Self::Check,
        Self::Bolt,
        Self::Sparkle,
    ];

    /// Short display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Star => "Star",
            Self::Heart => "Heart",
            Self::Check => "Check",
            Self::Bolt => "Bolt",
            Self::Sparkle => "Sparkle",
        }
    }
}

/// Movable annotation overlay baked into an edited photo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaOverlay {
    /// Crisp bitmap text pill placed at normalized center coordinates (`0..=1000`).
    Text {
        /// Overlay label text.
        text: String,
        /// Foreground text color.
        color: DrawStrokeColor,
        /// Horizontal center in permille (`0..=1000`).
        x_permille: u16,
        /// Vertical center in permille (`0..=1000`).
        y_permille: u16,
        /// Size scale in permille (`40..=240`, default `100`).
        scale_permille: u16,
    },
    /// Directional arrow from `start` to `end` in normalized coordinates.
    Arrow {
        /// Shaft tail point.
        start: DrawPoint,
        /// Arrowhead tip point.
        end: DrawPoint,
        /// Arrow stroke and head color.
        color: DrawStrokeColor,
        /// Shaft half-width in permille of the shorter side (`6..=40`).
        thickness_permille: u16,
    },
    /// Vector sticker badge placed at normalized center coordinates (`0..=1000`).
    Sticker {
        /// Sticker shape.
        badge: StickerBadgeKind,
        /// Sticker accent fill color.
        color: DrawStrokeColor,
        /// Horizontal center in permille (`0..=1000`).
        x_permille: u16,
        /// Vertical center in permille (`0..=1000`).
        y_permille: u16,
        /// Badge diameter in permille of the shorter side (`80..=320`).
        scale_permille: u16,
    },
}

impl MediaOverlay {
    /// Translates this overlay by (`dx_permille`, `dy_permille`), clamping within the image frame.
    pub fn translate(&mut self, dx_permille: i16, dy_permille: i16) {
        let shift = |v: u16, d: i16| -> u16 {
            (i32::from(v) + i32::from(d)).clamp(0, i32::from(MAX_CROP_PERMILLE)) as u16
        };
        match self {
            Self::Text {
                x_permille,
                y_permille,
                ..
            }
            | Self::Sticker {
                x_permille,
                y_permille,
                ..
            } => {
                *x_permille = shift(*x_permille, dx_permille);
                *y_permille = shift(*y_permille, dy_permille);
            }
            Self::Arrow { start, end, .. } => {
                start.x_permille = shift(start.x_permille, dx_permille);
                start.y_permille = shift(start.y_permille, dy_permille);
                end.x_permille = shift(end.x_permille, dx_permille);
                end.y_permille = shift(end.y_permille, dy_permille);
            }
        }
    }

    /// Representative normalized center point `(x_permille, y_permille)` for hit-testing and UI.
    #[must_use]
    pub const fn center_permille(&self) -> (u16, u16) {
        match self {
            Self::Text {
                x_permille,
                y_permille,
                ..
            }
            | Self::Sticker {
                x_permille,
                y_permille,
                ..
            } => (*x_permille, *y_permille),
            Self::Arrow { start, end, .. } => (
                ((start.x_permille as u32 + end.x_permille as u32) / 2) as u16,
                ((start.y_permille as u32 + end.y_permille as u32) / 2) as u16,
            ),
        }
    }

    /// Short human-readable label for the overlay list.
    #[must_use]
    pub fn summary_label(&self) -> String {
        match self {
            Self::Text { text, .. } => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    "Text".to_owned()
                } else {
                    format!("Text: {trimmed}")
                }
            }
            Self::Arrow { .. } => "Arrow".to_owned(),
            Self::Sticker { badge, .. } => format!("Sticker: {}", badge.label()),
        }
    }
}

/// Applies exposure, contrast, saturation, warmth, and separable box blur in place.
pub fn apply_photo_adjustments(image: &mut RgbaImage, adjustments: PhotoAdjustments) {
    let adj = adjustments.normalized();
    if adj.is_identity() || image.width == 0 || image.height == 0 {
        return;
    }

    let has_tone = adj.exposure != 0 || adj.contrast != 0 || adj.saturation != 0 || adj.warmth != 0;
    if has_tone {
        let exposure_gain = 2.0f32.powf(f32::from(adj.exposure) / 50.0);
        let contrast_gain = 1.0 + f32::from(adj.contrast) / 100.0;
        let sat_gain = 1.0 + f32::from(adj.saturation) / 100.0;
        let warmth_shift = f32::from(adj.warmth) / 100.0;
        let r_warm = 1.0 + warmth_shift * 0.22;
        let g_warm = 1.0 + warmth_shift * 0.04;
        let b_warm = 1.0 - warmth_shift * 0.22;

        for px in image.pixels.as_chunks_mut::<4>().0 {
            if px[3] == 0 {
                continue;
            }
            let mut r = (f32::from(px[0]) / 255.0) * exposure_gain;
            let mut g = (f32::from(px[1]) / 255.0) * exposure_gain;
            let mut b = (f32::from(px[2]) / 255.0) * exposure_gain;

            r = (r - 0.5) * contrast_gain + 0.5;
            g = (g - 0.5) * contrast_gain + 0.5;
            b = (b - 0.5) * contrast_gain + 0.5;

            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            r = luma + (r - luma) * sat_gain;
            g = luma + (g - luma) * sat_gain;
            b = luma + (b - luma) * sat_gain;

            r *= r_warm;
            g *= g_warm;
            b *= b_warm;

            px[0] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
            px[1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
            px[2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }

    if adj.blur_radius > 0 {
        separable_box_blur(image, usize::from(adj.blur_radius));
    }
}

fn separable_box_blur(image: &mut RgbaImage, radius: usize) {
    let w = image.width as usize;
    let h = image.height as usize;
    if w == 0 || h == 0 || radius == 0 {
        return;
    }
    let window = (radius * 2 + 1) as u32;
    let mut temp = vec![0u8; image.pixels.len()];

    // Horizontal pass with O(1) sliding window per pixel.
    for y in 0..h {
        let row = y * w;
        let mut sums = [0u32; 4];
        for offset in -(radius as isize)..=(radius as isize) {
            let x = offset.clamp(0, (w - 1) as isize) as usize;
            let idx = (row + x) * 4;
            for c in 0..4 {
                sums[c] += u32::from(image.pixels[idx + c]);
            }
        }
        for x in 0..w {
            let dst = (row + x) * 4;
            for c in 0..4 {
                temp[dst + c] = ((sums[c] + window / 2) / window) as u8;
            }
            let sub_x = (x as isize - radius as isize).clamp(0, (w - 1) as isize) as usize;
            let add_x = (x as isize + radius as isize + 1).clamp(0, (w - 1) as isize) as usize;
            let sub_idx = (row + sub_x) * 4;
            let add_idx = (row + add_x) * 4;
            for c in 0..4 {
                sums[c] = sums[c] + u32::from(image.pixels[add_idx + c])
                    - u32::from(image.pixels[sub_idx + c]);
            }
        }
    }

    // Vertical pass with O(1) sliding window per pixel.
    for x in 0..w {
        let mut sums = [0u32; 4];
        for offset in -(radius as isize)..=(radius as isize) {
            let y = offset.clamp(0, (h - 1) as isize) as usize;
            let idx = (y * w + x) * 4;
            for c in 0..4 {
                sums[c] += u32::from(temp[idx + c]);
            }
        }
        for y in 0..h {
            let dst = (y * w + x) * 4;
            for c in 0..4 {
                image.pixels[dst + c] = ((sums[c] + window / 2) / window) as u8;
            }
            let sub_y = (y as isize - radius as isize).clamp(0, (h - 1) as isize) as usize;
            let add_y = (y as isize + radius as isize + 1).clamp(0, (h - 1) as isize) as usize;
            let sub_idx = (sub_y * w + x) * 4;
            let add_idx = (add_y * w + x) * 4;
            for c in 0..4 {
                sums[c] = sums[c] + u32::from(temp[add_idx + c]) - u32::from(temp[sub_idx + c]);
            }
        }
    }
}

/// Rasterizes one `MediaOverlay` (text pill, directional arrow, or sticker badge) onto `image`.
pub fn rasterize_overlay(image: &mut RgbaImage, overlay: &MediaOverlay) {
    if image.width == 0 || image.height == 0 {
        return;
    }
    match overlay {
        MediaOverlay::Text {
            text,
            color,
            x_permille,
            y_permille,
            scale_permille,
        } => rasterize_text_overlay(
            image,
            text,
            *color,
            *x_permille,
            *y_permille,
            *scale_permille,
        ),
        MediaOverlay::Arrow {
            start,
            end,
            color,
            thickness_permille,
        } => rasterize_arrow_overlay(image, *start, *end, *color, *thickness_permille),
        MediaOverlay::Sticker {
            badge,
            color,
            x_permille,
            y_permille,
            scale_permille,
        } => rasterize_sticker_overlay(
            image,
            *badge,
            *color,
            *x_permille,
            *y_permille,
            *scale_permille,
        ),
    }
}

fn rasterize_text_overlay(
    image: &mut RgbaImage,
    text: &str,
    color: DrawStrokeColor,
    x_permille: u16,
    y_permille: u16,
    scale_permille: u16,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let chars: Vec<char> = trimmed.chars().take(48).collect();
    let min_side = image.width.min(image.height) as f32;
    let scale_factor = f32::from(scale_permille.clamp(40, 240)) / 100.0;
    let cell = ((min_side * 0.009 * scale_factor).round() as i32).clamp(1, 14);
    let glyph_w = 5 * cell;
    let glyph_h = 7 * cell;
    let gap = cell;
    let total_w = (chars.len() as i32) * (glyph_w + gap) - gap;
    let pad_x = cell * 2;
    let pad_y = cell * 2;

    let cx = ((f32::from(x_permille.min(MAX_CROP_PERMILLE)) / 1000.0)
        * image.width.saturating_sub(1) as f32)
        .round() as i32;
    let cy = ((f32::from(y_permille.min(MAX_CROP_PERMILLE)) / 1000.0)
        * image.height.saturating_sub(1) as f32)
        .round() as i32;

    let x0 = cx - total_w / 2;
    let y0 = cy - glyph_h / 2;

    // Translucent dark/light contrast pill behind the glyphs.
    let bg = if color == DrawStrokeColor::Ink {
        [250, 250, 252, 210]
    } else {
        [15, 20, 32, 185]
    };
    fill_rect_blended(
        image,
        x0 - pad_x,
        y0 - pad_y,
        total_w + pad_x * 2,
        glyph_h + pad_y * 2,
        bg,
    );

    let fg = color.rgba();
    for (idx, ch) in chars.iter().enumerate() {
        let bitmap = glyph_5x7(*ch);
        let gx = x0 + (idx as i32) * (glyph_w + gap);
        for (row, &bits) in bitmap.iter().enumerate() {
            for col in 0..5 {
                if (bits >> (4 - col)) & 1 != 0 {
                    fill_rect_blended(
                        image,
                        gx + col * cell,
                        y0 + (row as i32) * cell,
                        cell,
                        cell,
                        fg,
                    );
                }
            }
        }
    }
}

fn rasterize_arrow_overlay(
    image: &mut RgbaImage,
    start: DrawPoint,
    end: DrawPoint,
    color: DrawStrokeColor,
    thickness_permille: u16,
) {
    let max_x = image.width.saturating_sub(1) as f32;
    let max_y = image.height.saturating_sub(1) as f32;
    let sx = (f32::from(start.x_permille.min(MAX_CROP_PERMILLE)) / 1000.0) * max_x;
    let sy = (f32::from(start.y_permille.min(MAX_CROP_PERMILLE)) / 1000.0) * max_y;
    let ex = (f32::from(end.x_permille.min(MAX_CROP_PERMILLE)) / 1000.0) * max_x;
    let ey = (f32::from(end.y_permille.min(MAX_CROP_PERMILLE)) / 1000.0) * max_y;

    let min_side = image.width.min(image.height) as f32;
    let radius = ((min_side * f32::from(thickness_permille.clamp(6, 40))) / 1000.0).max(1.5);
    let rgba = color.rgba();
    draw_thick_segment(image, (sx, sy), (ex, ey), radius, rgba);

    let dx = ex - sx;
    let dy = ey - sy;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let head_len = (radius * 5.0).min(len * 0.45).max(radius * 2.5);
    let wing = head_len * 0.55;
    let base_x = ex - ux * head_len;
    let base_y = ey - uy * head_len;
    let left = (base_x - uy * wing, base_y + ux * wing);
    let right = (base_x + uy * wing, base_y - ux * wing);
    draw_thick_segment(image, (ex, ey), left, radius * 0.9, rgba);
    draw_thick_segment(image, (ex, ey), right, radius * 0.9, rgba);
    fill_triangle(image, (ex, ey), left, right, rgba);
}

fn rasterize_sticker_overlay(
    image: &mut RgbaImage,
    badge: StickerBadgeKind,
    color: DrawStrokeColor,
    x_permille: u16,
    y_permille: u16,
    scale_permille: u16,
) {
    let min_side = image.width.min(image.height) as f32;
    let radius = ((min_side * f32::from(scale_permille.clamp(80, 320))) / 2000.0).max(6.0);
    let cx = (f32::from(x_permille.min(MAX_CROP_PERMILLE)) / 1000.0)
        * image.width.saturating_sub(1) as f32;
    let cy = (f32::from(y_permille.min(MAX_CROP_PERMILLE)) / 1000.0)
        * image.height.saturating_sub(1) as f32;
    let fill = color.rgba();
    let border = [255, 255, 255, 245];
    let x_min = ((cx - radius - 2.0).floor() as i32).max(0);
    let x_max = ((cx + radius + 2.0).ceil() as i32).min(image.width as i32 - 1);
    let y_min = ((cy - radius - 2.0).floor() as i32).max(0);
    let y_max = ((cy + radius + 2.0).ceil() as i32).min(image.height as i32 - 1);

    for py in y_min..=y_max {
        for px in x_min..=x_max {
            let nx = (px as f32 - cx) / radius;
            let ny = (py as f32 - cy) / radius;
            if inside_badge(badge, nx, ny) {
                blend_pixel(image, px as u32, py as u32, fill);
            } else if inside_badge(badge, nx * 0.86, ny * 0.86) {
                blend_pixel(image, px as u32, py as u32, border);
            }
        }
    }
}

fn inside_badge(badge: StickerBadgeKind, nx: f32, ny: f32) -> bool {
    let r2 = nx * nx + ny * ny;
    match badge {
        StickerBadgeKind::Star => {
            if r2 > 1.0 {
                return false;
            }
            let angle = ny.atan2(nx);
            let r = r2.sqrt();
            let lobe = 0.62 + 0.38 * (angle * 5.0 - core::f32::consts::FRAC_PI_2).cos();
            r <= lobe
        }
        StickerBadgeKind::Heart => {
            let x = nx * 1.15;
            let y = -ny * 1.15 + 0.15;
            let v = x * x + y * y - 1.0;
            v * v * v - x * x * y * y * y <= 0.0
        }
        StickerBadgeKind::Check => {
            let in_disc = r2 <= 1.0;
            if !in_disc {
                return false;
            }
            let d1 = point_to_segment_dist((nx, ny), (-0.48, 0.05), (-0.12, 0.42));
            let d2 = point_to_segment_dist((nx, ny), (-0.12, 0.42), (0.50, -0.35));
            d1 > 0.16 && d2 > 0.16
        }
        StickerBadgeKind::Bolt => {
            point_in_triangle((nx, ny), (0.15, -0.95), (-0.48, 0.10), (0.12, 0.05))
                || point_in_triangle((nx, ny), (-0.15, 0.95), (0.48, -0.10), (-0.12, -0.05))
        }
        StickerBadgeKind::Sparkle => {
            let ax = nx.abs().powf(0.65);
            let ay = ny.abs().powf(0.65);
            ax + ay <= 1.0
        }
    }
}

fn point_to_segment_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let abx = b.0 - a.0;
    let aby = b.1 - a.1;
    let denom = (abx * abx + aby * aby).max(1e-6);
    let t = (((p.0 - a.0) * abx + (p.1 - a.1) * aby) / denom).clamp(0.0, 1.0);
    let cx = a.0 + abx * t;
    let cy = a.1 + aby * t;
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

fn point_in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let cross = |u: (f32, f32), v: (f32, f32), w: (f32, f32)| -> f32 {
        (u.0 - w.0) * (v.1 - w.1) - (v.0 - w.0) * (u.1 - w.1)
    };
    let d1 = cross(p, a, b);
    let d2 = cross(p, b, c);
    let d3 = cross(p, c, a);
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}

fn fill_triangle(
    image: &mut RgbaImage,
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
    rgba: [u8; 4],
) {
    let x_min = (a.0.min(b.0).min(c.0).floor() as i32).max(0);
    let x_max = (a.0.max(b.0).max(c.0).ceil() as i32).min(image.width as i32 - 1);
    let y_min = (a.1.min(b.1).min(c.1).floor() as i32).max(0);
    let y_max = (a.1.max(b.1).max(c.1).ceil() as i32).min(image.height as i32 - 1);
    for y in y_min..=y_max {
        for x in x_min..=x_max {
            if point_in_triangle((x as f32 + 0.5, y as f32 + 0.5), a, b, c) {
                blend_pixel(image, x as u32, y as u32, rgba);
            }
        }
    }
}

fn draw_thick_segment(
    image: &mut RgbaImage,
    a: (f32, f32),
    b: (f32, f32),
    radius: f32,
    rgba: [u8; 4],
) {
    let x_min = ((a.0.min(b.0) - radius).floor() as i32).max(0);
    let x_max = ((a.0.max(b.0) + radius).ceil() as i32).min(image.width as i32 - 1);
    let y_min = ((a.1.min(b.1) - radius).floor() as i32).max(0);
    let y_max = ((a.1.max(b.1) + radius).ceil() as i32).min(image.height as i32 - 1);
    for y in y_min..=y_max {
        for x in x_min..=x_max {
            if point_to_segment_dist((x as f32, y as f32), a, b) <= radius {
                blend_pixel(image, x as u32, y as u32, rgba);
            }
        }
    }
}

fn fill_rect_blended(image: &mut RgbaImage, x0: i32, y0: i32, w: i32, h: i32, rgba: [u8; 4]) {
    let x_start = x0.max(0);
    let y_start = y0.max(0);
    let x_end = (x0 + w).min(image.width as i32);
    let y_end = (y0 + h).min(image.height as i32);
    for y in y_start..y_end {
        for x in x_start..x_end {
            blend_pixel(image, x as u32, y as u32, rgba);
        }
    }
}

fn blend_pixel(image: &mut RgbaImage, x: u32, y: u32, src: [u8; 4]) {
    let idx = ((y as usize) * (image.width as usize) + (x as usize)) * 4;
    let sa = u16::from(src[3]);
    if sa == 255 {
        image.pixels[idx..idx + 4].copy_from_slice(&src);
        return;
    }
    let inv = 255 - sa;
    for c in 0..3 {
        let blended = (u16::from(src[c]) * sa + u16::from(image.pixels[idx + c]) * inv + 127) / 255;
        image.pixels[idx + c] = blended as u8;
    }
    let da = u16::from(image.pixels[idx + 3]);
    image.pixels[idx + 3] = (sa + (da * inv + 127) / 255).min(255) as u8;
}

const fn clamp_i8(v: i8, lo: i8, hi: i8) -> i8 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0E, 0x11, 0x02, 0x04, 0x04, 0x00, 0x04],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        ' ' => [0x00; 7],
        _ => [0x0E, 0x11, 0x15, 0x15, 0x15, 0x11, 0x0E],
    }
}
