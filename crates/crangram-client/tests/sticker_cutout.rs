//! Tests pure-Rust photo subject cutout, interior highlight preservation, anti-aliased white
//! sticker outline generation, and exact Telegram 512px sticker canvas sizing (`README.md:513`).

use crangram_client::{
    MAX_STICKER_DIMENSION, MediaEditError, RgbaImage, StickerCutoutOptions, cutout_sticker_png,
    cutout_sticker_rgba, decode_png, encode_png,
};

fn studio_portrait(width: u32, height: u32) -> RgbaImage {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let cx = width as i32 / 2;
    let cy = height as i32 / 2;
    let outer_r = (width.min(height) as i32) / 3;
    let eye_r = (outer_r / 4).max(2);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let dx = x - cx;
            let dy = y - cy;
            let d2 = dx * dx + dy * dy;
            // Light gray studio backdrop around a crimson subject with an enclosed backdrop-colored
            // interior highlight (must stay opaque after border flood fill!).
            let rgba = if d2 <= eye_r * eye_r {
                [230, 232, 236, 255]
            } else if d2 <= outer_r * outer_r {
                [210, 35, 50, 255]
            } else {
                [230, 232, 236, 255]
            };
            let idx = ((y as u32 * width + x as u32) * 4) as usize;
            pixels[idx..idx + 4].copy_from_slice(&rgba);
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

#[test]
fn cutout_removes_exterior_backdrop_preserves_interior_and_adds_white_outline() {
    let photo = studio_portrait(120, 120);
    let png = encode_png(&photo, 6).expect("encode studio photo");

    let res = cutout_sticker_png(
        &png,
        StickerCutoutOptions {
            remove_background: true,
            tolerance: 36,
            outline_px: 8,
            outline_color: [255, 255, 255, 255],
            max_dimension: MAX_STICKER_DIMENSION,
        },
    )
    .expect("cutout succeeds");

    assert!(res.removed_pixels > 0);
    assert!(res.foreground_pixels > 0);
    assert!(res.outline_pixels > 0);

    let decoded = decode_png(&res.png_bytes).expect("round-trip decode output PNG");
    assert_eq!(decoded.width, res.image.width);
    assert_eq!(decoded.height, res.image.height);
    assert_eq!(decoded.width.max(decoded.height), MAX_STICKER_DIMENSION);

    let px_at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * decoded.width + x) * 4) as usize;
        [
            decoded.pixels[i],
            decoded.pixels[i + 1],
            decoded.pixels[i + 2],
            decoded.pixels[i + 3],
        ]
    };

    // Corners are completely transparent background.
    assert_eq!(px_at(0, 0)[3], 0);
    assert_eq!(px_at(decoded.width - 1, decoded.height - 1)[3], 0);

    // Center enclosed highlight stayed opaque despite matching the backdrop color.
    let center = px_at(decoded.width / 2, decoded.height / 2);
    assert_eq!(center[3], 255);
    assert_eq!([center[0], center[1], center[2]], [230, 232, 236]);

    // Just outside the crimson subject (radius ~165 on 512px canvas) sits a crisp white outline.
    let subject_edge = (decoded.width / 2..decoded.width)
        .find(|&x| px_at(x, decoded.height / 2) == [255, 255, 255, 255]);
    assert!(
        subject_edge.is_some(),
        "expected white sticker outline ring"
    );
}

#[test]
fn cutout_enforces_exact_max_dimension_for_small_large_and_tight_outline_bounds() {
    assert_eq!(
        cutout_sticker_png(&[], StickerCutoutOptions::default()),
        Err(MediaEditError::EmptyInput)
    );

    // Large photo scales down so longest side == 512.
    let big = studio_portrait(800, 600);
    let res = cutout_sticker_rgba(&big, StickerCutoutOptions::default()).expect("large cutout");
    assert_eq!(res.image.width.max(res.image.height), MAX_STICKER_DIMENSION);
    assert!(res.image.width <= MAX_STICKER_DIMENSION);
    assert!(res.image.height <= MAX_STICKER_DIMENSION);
    assert!(res.removed_pixels > 0);
    assert!(res.outline_pixels > 0);

    // Small rectangular photo upscales so longest side == 512 (Telegram static sticker requirement).
    let small = studio_portrait(40, 20);
    let small_res =
        cutout_sticker_rgba(&small, StickerCutoutOptions::default()).expect("small cutout");
    assert_eq!(
        small_res.image.width.max(small_res.image.height),
        MAX_STICKER_DIMENSION
    );
    assert!(small_res.image.height < MAX_STICKER_DIMENSION);

    // Tight max_dimension (64) with large outline_px (24) never exceeds max_dimension.
    let tight = cutout_sticker_rgba(
        &studio_portrait(100, 100),
        StickerCutoutOptions {
            max_dimension: 64,
            outline_px: 24,
            ..StickerCutoutOptions::default()
        },
    )
    .expect("tight cutout");
    assert_eq!(tight.image.width.max(tight.image.height), 64);

    // Uniform solid image never erases itself to invisible transparency.
    let uniform = RgbaImage {
        width: 32,
        height: 32,
        pixels: [120, 120, 120, 255].repeat(32 * 32),
    };
    let safe = cutout_sticker_rgba(&uniform, StickerCutoutOptions::default()).expect("uniform");
    assert_eq!(safe.removed_pixels, 0);
    assert_eq!(
        safe.image.width.max(safe.image.height),
        MAX_STICKER_DIMENSION
    );
    assert!(safe.foreground_pixels > 0);
}
