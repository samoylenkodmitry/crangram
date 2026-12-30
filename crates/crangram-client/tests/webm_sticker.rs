//! Integration tests for transparent WebM (`VP9` + alpha) video sticker decoding (`README.md:523`).

use crangram_client::{WebmStickerError, decode_webm_sticker, is_webm_payload};

const TRANSPARENT_STICKER_WEBM: &[u8] = include_bytes!("fixtures/transparent_sticker.webm");

#[test]
fn decodes_multiframe_vp9_webm_sticker_with_real_alpha_transparency() {
    assert!(is_webm_payload(TRANSPARENT_STICKER_WEBM));

    let decoded = decode_webm_sticker(TRANSPARENT_STICKER_WEBM)
        .expect("real VP9+alpha WebM sticker must decode cleanly");
    assert_eq!(decoded.width, 16);
    assert_eq!(decoded.height, 16);
    assert!(decoded.has_alpha, "alpha track must be detected");
    assert_eq!(decoded.frames.len(), 2);
    assert_eq!(decoded.total_duration_ms, 200);

    let pixel = |frame_idx: usize, x: usize, y: usize| -> [u8; 4] {
        let base = (y * decoded.width as usize + x) * 4;
        let buf = &decoded.frames[frame_idx].rgba;
        [buf[base], buf[base + 1], buf[base + 2], buf[base + 3]]
    };

    // Frame 0: left half is transparent (alpha ~0), right half is opaque red.
    let f0_left = pixel(0, 2, 8);
    let f0_right = pixel(0, 13, 8);
    assert!(
        f0_left[3] < 16,
        "frame 0 left must be transparent, got {f0_left:?}"
    );
    assert!(
        f0_right[3] > 240,
        "frame 0 right must be opaque, got {f0_right:?}"
    );
    assert!(
        f0_right[0] > 180 && f0_right[1] < 90 && f0_right[2] < 90,
        "frame 0 right must be red, got {f0_right:?}"
    );

    // Frame 1: left half is opaque green, right half is transparent (alpha ~0).
    let f1_left = pixel(1, 2, 8);
    let f1_right = pixel(1, 13, 8);
    assert!(
        f1_left[3] > 240,
        "frame 1 left must be opaque, got {f1_left:?}"
    );
    assert!(
        f1_left[1] > 160 && f1_left[0] < 100,
        "frame 1 left must be green, got {f1_left:?}"
    );
    assert!(
        f1_right[3] < 16,
        "frame 1 right must be transparent, got {f1_right:?}"
    );
}

#[test]
fn rejects_non_webm_or_truncated_containers() {
    assert!(!is_webm_payload(b"RIFF....WEBP"));
    assert!(matches!(
        decode_webm_sticker(b"not a webm file"),
        Err(WebmStickerError::InvalidContainer(_))
    ));
    assert!(matches!(
        decode_webm_sticker(&[0x1A, 0x45, 0xDF, 0xA3, 0x9F]),
        Err(WebmStickerError::InvalidContainer(_))
    ));
}
