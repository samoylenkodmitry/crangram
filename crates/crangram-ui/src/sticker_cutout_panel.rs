//! Sticker photo subject cutout and white outline controls inside the Sticker Pack Creator
//! (`README.md:513`).

use std::sync::Arc;

use coroflow::{Dispatchers, with_context};
use crangram_client::{
    RgbaImage, StickerCutoutOptions, StickerCutoutResult, cutout_sticker_png, cutout_sticker_rgba,
};
use cranpose::{
    LaunchedEffect,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, ImageBitmap,
        LinearArrangement, Modifier, MutableState, Point, Rect, Row, RowSpec, Size, Text,
        VerticalAlignment, composable, mutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_services::{ImageLoadState, ImageRequest, rememberAsyncImage};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};

#[derive(Clone)]
pub(crate) struct PickedStickerFile {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) bytes: Arc<[u8]>,
}

impl PartialEq for PickedStickerFile {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.name == other.name && Arc::ptr_eq(&self.bytes, &other.bytes)
    }
}

pub(crate) type CutoutKey = (u64, u8, u8);

#[derive(Clone, Default)]
pub(crate) enum CutoutJobState {
    #[default]
    Idle,
    Running {
        key: CutoutKey,
    },
    Ready {
        key: CutoutKey,
        png_bytes: Arc<[u8]>,
        bitmap: Option<ImageBitmap>,
        width: u32,
        height: u32,
        outline_px: u8,
    },
    Failed {
        key: CutoutKey,
        error: String,
    },
}

impl PartialEq for CutoutJobState {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Idle, Self::Idle) => true,
            (Self::Running { key: a }, Self::Running { key: b }) => a == b,
            (
                Self::Ready {
                    key: ka,
                    png_bytes: pa,
                    width: wa,
                    height: ha,
                    outline_px: oa,
                    ..
                },
                Self::Ready {
                    key: kb,
                    png_bytes: pb,
                    width: wb,
                    height: hb,
                    outline_px: ob,
                    ..
                },
            ) => ka == kb && wa == wb && ha == hb && oa == ob && Arc::ptr_eq(pa, pb),
            (Self::Failed { key: ka, error: ea }, Self::Failed { key: kb, error: eb }) => {
                ka == kb && ea == eb
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct StickerCutoutControls {
    pub(crate) enabled: MutableState<bool>,
    pub(crate) tolerance: MutableState<u8>,
    pub(crate) outline_px: MutableState<u8>,
    pub(crate) job: MutableState<CutoutJobState>,
}

impl StickerCutoutControls {
    pub(crate) fn new() -> Self {
        Self {
            enabled: mutableStateOf(false),
            tolerance: mutableStateOf(36),
            outline_px: mutableStateOf(10),
            job: mutableStateOf(CutoutJobState::Idle),
        }
    }

    pub(crate) fn active_key(self, file_id: u64) -> Option<CutoutKey> {
        self.enabled
            .get()
            .then_some((file_id, self.tolerance.get(), self.outline_px.get()))
    }

    pub(crate) fn is_busy_for(self, file: Option<&PickedStickerFile>) -> bool {
        let Some(file) = file else {
            return false;
        };
        let Some(expected) = self.active_key(file.id) else {
            return false;
        };
        !matches!(
            self.job.get(),
            CutoutJobState::Ready { key, .. } | CutoutJobState::Failed { key, .. } if key == expected
        )
    }

    pub(crate) fn resolve_upload(
        self,
        picked: Option<PickedStickerFile>,
    ) -> Result<(String, Vec<u8>), String> {
        let Some(file) = picked else {
            return Ok((String::new(), Vec::new()));
        };
        if !self.enabled.get_non_reactive() {
            return Ok((file.name, file.bytes.to_vec()));
        }
        let expected = (
            file.id,
            self.tolerance.get_non_reactive(),
            self.outline_px.get_non_reactive(),
        );
        match self.job.get_non_reactive() {
            CutoutJobState::Ready { key, png_bytes, .. } if key == expected => {
                let stem = file
                    .name
                    .rsplit_once('.')
                    .map_or(file.name.as_str(), |(base, _)| base);
                Ok((format!("{stem}.png"), png_bytes.to_vec()))
            }
            CutoutJobState::Failed { key, error } if key == expected => Err(error),
            _ => Err("Preparing sticker cutout…".to_owned()),
        }
    }
}

fn preview_bitmap(result: &StickerCutoutResult) -> Option<ImageBitmap> {
    ImageBitmap::from_rgba8(
        result.image.width,
        result.image.height,
        result.image.pixels.clone(),
    )
    .ok()
}

#[composable]
pub(crate) fn StickerCutoutPanel(
    picked_file: Option<PickedStickerFile>,
    controls: StickerCutoutControls,
    palette: CrangramPalette,
) {
    let active = controls.enabled.get();
    let tol = controls.tolerance.get();
    let outline = controls.outline_px.get();
    // Decode any picked photo format (PNG, JPEG, WebP, BMP, GIF, platform HEIC) via Cranpose's
    // unified image loader so cutout works uniformly across all formats without platform crutches.
    let (decoded_rgba, decode_err): (Option<Arc<RgbaImage>>, Option<String>) = picked_file
        .as_ref()
        .filter(|_| active)
        .map(|file| {
            let state = rememberAsyncImage(ImageRequest::bytes(
                format!("sticker-cutout-src-{}", file.id),
                Arc::clone(&file.bytes),
            ))
            .value();
            match state {
                ImageLoadState::Ready(bitmap) => match RgbaImage::new(
                    bitmap.width(),
                    bitmap.height(),
                    bitmap.rgba8_pixels().into_owned(),
                ) {
                    Ok(img) => (Some(Arc::new(img)), None),
                    Err(err) => (None, Some(err.to_string())),
                },
                ImageLoadState::Failed(err) => (None, Some(err.to_string())),
                ImageLoadState::Loading => (None, None),
            }
        })
        .unwrap_or((None, None));
    let decode_phase = if decoded_rgba.is_some() {
        1u8
    } else if decode_err.is_some() {
        2u8
    } else {
        0u8
    };
    let effect_key = picked_file
        .as_ref()
        .filter(|_| active)
        .map(|f| (f.id, tol, outline, decode_phase));
    let effect_bytes = picked_file.as_ref().map(|f| Arc::clone(&f.bytes));

    LaunchedEffect(effect_key, move |_| async move {
        let Some((file_id, tol, outline, _)) = effect_key else {
            if controls.job.get_non_reactive() != CutoutJobState::Idle {
                controls.job.set(CutoutJobState::Idle);
            }
            return;
        };
        let key = (file_id, tol, outline);
        if matches!(
            controls.job.get_non_reactive(),
            CutoutJobState::Ready { key: k, .. } if k == key
        ) {
            return;
        }
        let Some(bytes) = effect_bytes else {
            controls.job.set(CutoutJobState::Idle);
            return;
        };
        let is_png = bytes.len() >= 8 && bytes[..8] == [137, 80, 78, 71, 13, 10, 26, 10];
        if decoded_rgba.is_none() && !is_png {
            if let Some(error) = decode_err {
                controls.job.set(CutoutJobState::Failed { key, error });
            } else {
                // Wait for Cranpose's async image decoder to finish decoding JPEG/WebP/HEIC.
                controls.job.set(CutoutJobState::Running { key });
            }
            return;
        }
        controls.job.set(CutoutJobState::Running { key });
        let opts = StickerCutoutOptions {
            remove_background: true,
            tolerance: tol,
            outline_px: outline,
            ..StickerCutoutOptions::default()
        };
        let outcome = with_context(&Dispatchers::default_pool(), async move {
            if let Some(rgba) = decoded_rgba {
                cutout_sticker_rgba(&rgba, opts)
            } else {
                cutout_sticker_png(&bytes, opts)
            }
        })
        .await;
        match outcome {
            Ok(Ok(res)) => {
                let bitmap = preview_bitmap(&res);
                controls.job.set(CutoutJobState::Ready {
                    key,
                    png_bytes: Arc::from(res.png_bytes),
                    bitmap,
                    width: res.image.width,
                    height: res.image.height,
                    outline_px: outline,
                });
            }
            Ok(Err(err)) => {
                controls.job.set(CutoutJobState::Failed {
                    key,
                    error: err.to_string(),
                });
            }
            Err(_) => {}
        }
    });

    let Some(file) = picked_file else {
        return;
    };
    let expected_key = (file.id, tol, outline);
    let job_state = controls.job.get();
    let (preview_bmp, summary_text, error_text, processing) = if active {
        match job_state {
            CutoutJobState::Ready {
                key,
                png_bytes,
                bitmap,
                width,
                height,
                outline_px,
            } if key == expected_key => (
                bitmap,
                Some(format!(
                    "{width}×{height} PNG · {outline_px}px border · {} B",
                    png_bytes.len()
                )),
                None,
                false,
            ),
            CutoutJobState::Failed { key, error } if key == expected_key => {
                (None, None, Some(error), false)
            }
            _ => (None, None, None, true),
        }
    } else {
        (None, None, None, false)
    };

    Column(
        crate::glass::panel(
            Modifier::empty()
                .fill_max_width()
                .test_tag("sticker-cutout-panel"),
            14.0,
            palette.surface,
        )
        .padding(10.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Photo Cutout & Outline",
                        Modifier::empty(),
                        text_style(12.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    PillButton(
                        if active {
                            "Cutout On"
                        } else {
                            "Cut Out Subject"
                        }
                        .to_owned(),
                        if active {
                            palette.accent
                        } else {
                            palette.surface_elevated
                        },
                        if active {
                            palette.text_on_accent
                        } else {
                            palette.accent_text
                        },
                        Modifier::empty().test_tag("sticker-cutout-toggle"),
                        move || controls.enabled.set(!controls.enabled.get_non_reactive()),
                    );
                },
            );

            if !active {
                return;
            }

            if let Some(bmp_draw) = preview_bmp.clone() {
                Box(
                    Modifier::empty()
                        .fill_max_width()
                        .height(104.0)
                        .rounded_corners(12.0)
                        .clip_to_bounds()
                        .test_tag("sticker-cutout-preview"),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        let bmp_canvas = bmp_draw.clone();
                        Canvas(Modifier::empty().fill_max_size(), move |scope| {
                            let sz = scope.size();
                            let tile = 10.0f32;
                            let cols = (sz.width / tile).ceil() as usize;
                            let rows = (sz.height / tile).ceil() as usize;
                            let c_a = Brush::solid(Color::from_rgba_u8(205, 212, 222, 255));
                            let c_b = Brush::solid(Color::from_rgba_u8(168, 178, 192, 255));
                            for r in 0..rows {
                                for c in 0..cols {
                                    scope.draw_rect_at(
                                        Rect::from_origin_size(
                                            Point::new(c as f32 * tile, r as f32 * tile),
                                            Size::new(tile, tile),
                                        ),
                                        if (r + c) % 2 == 0 {
                                            c_a.clone()
                                        } else {
                                            c_b.clone()
                                        },
                                    );
                                }
                            }
                            let bw = bmp_canvas.width() as f32;
                            let bh = bmp_canvas.height() as f32;
                            if bw > 0.0 && bh > 0.0 {
                                let scale = (sz.width / bw).min(sz.height / bh);
                                let dw = bw * scale;
                                let dh = bh * scale;
                                let dst = Rect::from_origin_size(
                                    Point::new((sz.width - dw) * 0.5, (sz.height - dh) * 0.5),
                                    Size::new(dw, dh),
                                );
                                let src = Rect::from_origin_size(Point::ZERO, Size::new(bw, bh));
                                scope.draw_image_src(bmp_canvas.clone(), src, dst, 1.0, None);
                            }
                        });
                    },
                );
            } else if processing {
                Text(
                    "Cutting out subject…",
                    Modifier::empty().test_tag("sticker-cutout-processing"),
                    text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                );
            } else {
                Text(
                    error_text.clone().map_or_else(
                        || "Select a PNG photo to cut out the subject.".to_owned(),
                        |msg| format!("Cutout requires a PNG image: {msg}"),
                    ),
                    Modifier::empty().test_tag("sticker-cutout-error"),
                    text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                );
            }

            if let Some(summary) = summary_text.clone() {
                Text(
                    summary,
                    Modifier::empty().test_tag("sticker-cutout-summary"),
                    text_style(11.0, FontWeight::NORMAL, palette.text_secondary),
                );
            }

            Column(
                Modifier::empty().fill_max_width(),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    Text(
                        "Edge Sensitivity",
                        Modifier::empty(),
                        text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(6.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            for (label, value, tag) in [
                                ("Tight", 22u8, "sticker-cutout-tol-low"),
                                ("Auto", 36u8, "sticker-cutout-tol-med"),
                                ("Wide", 58u8, "sticker-cutout-tol-high"),
                            ] {
                                let selected = tol == value;
                                PillButtonEnabled(
                                    label.to_owned(),
                                    if selected {
                                        palette.accent
                                    } else {
                                        palette.surface_elevated
                                    },
                                    if selected {
                                        palette.text_on_accent
                                    } else {
                                        palette.text_secondary
                                    },
                                    true,
                                    Modifier::empty().test_tag(tag),
                                    move || controls.tolerance.set(value),
                                );
                            }
                        },
                    );
                    Text(
                        "White Sticker Outline",
                        Modifier::empty(),
                        text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                    FlowRow(
                        Modifier::empty().fill_max_width(),
                        FlowSpec::new()
                            .main_axis_spacing(6.0)
                            .cross_axis_spacing(6.0),
                        move || {
                            for (label, value) in [
                                ("None", 0u8),
                                ("Thin", 6u8),
                                ("Medium", 12u8),
                                ("Bold", 18u8),
                            ] {
                                let selected = outline == value;
                                PillButtonEnabled(
                                    label.to_owned(),
                                    if selected {
                                        palette.accent
                                    } else {
                                        palette.surface_elevated
                                    },
                                    if selected {
                                        palette.text_on_accent
                                    } else {
                                        palette.text_secondary
                                    },
                                    true,
                                    Modifier::empty()
                                        .test_tag(format!("sticker-cutout-outline-{value}")),
                                    move || controls.outline_px.set(value),
                                );
                            }
                        },
                    );
                },
            );
        },
    );
}
