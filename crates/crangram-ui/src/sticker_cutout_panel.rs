//! Sticker photo subject cutout and white outline controls inside the Sticker Pack Creator
//! (`README.md:513`).

use std::{cell::RefCell, sync::Arc};

use crangram_client::{StickerCutoutOptions, StickerCutoutResult, cutout_sticker_png};
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, ImageBitmap,
        LinearArrangement, Modifier, MutableState, Point, Rect, Row, RowSpec, Size, Text,
        VerticalAlignment, composable, mutableStateOf, remember,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};

use crate::{
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, PillButtonEnabled},
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct StickerCutoutControls {
    pub(crate) enabled: MutableState<bool>,
    pub(crate) tolerance: MutableState<u8>,
    pub(crate) outline_px: MutableState<u8>,
}

impl StickerCutoutControls {
    pub(crate) fn new() -> Self {
        Self {
            enabled: mutableStateOf(false),
            tolerance: mutableStateOf(36),
            outline_px: mutableStateOf(10),
        }
    }

    pub(crate) fn apply_if_active(
        self,
        file_name: String,
        bytes: Vec<u8>,
    ) -> Result<(String, Vec<u8>), String> {
        if !self.enabled.get_non_reactive() {
            return Ok((file_name, bytes));
        }
        let opts = StickerCutoutOptions {
            remove_background: true,
            tolerance: self.tolerance.get_non_reactive(),
            outline_px: self.outline_px.get_non_reactive(),
            ..StickerCutoutOptions::default()
        };
        let res = cutout_sticker_png(&bytes, opts).map_err(|err| err.to_string())?;
        let stem = file_name
            .rsplit_once('.')
            .map_or(file_name.as_str(), |(base, _)| base);
        Ok((format!("{stem}.png"), res.png_bytes))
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

#[derive(Clone)]
struct CachedCutoutPreview {
    key: (usize, usize, u8, u8),
    bitmap: Option<ImageBitmap>,
    summary: Option<String>,
}

#[composable]
pub(crate) fn StickerCutoutPanel(
    picked_file: Option<(String, Arc<[u8]>)>,
    controls: StickerCutoutControls,
    palette: CrangramPalette,
) {
    let preview_cache = remember(|| RefCell::new(None::<CachedCutoutPreview>));
    let Some((_, bytes)) = picked_file else {
        return;
    };
    let active = controls.enabled.get();
    let tol = controls.tolerance.get();
    let outline = controls.outline_px.get();

    let (preview_bmp, summary_text) = if active {
        let key = (
            Arc::as_ptr(&bytes) as *const u8 as usize,
            bytes.len(),
            tol,
            outline,
        );
        preview_cache.with(|slot| {
            let mut cache = slot.borrow_mut();
            let hit = cache.as_ref().is_some_and(|c| c.key == key);
            if !hit {
                let res = cutout_sticker_png(
                    &bytes,
                    StickerCutoutOptions {
                        remove_background: true,
                        tolerance: tol,
                        outline_px: outline,
                        ..StickerCutoutOptions::default()
                    },
                )
                .ok();
                let bitmap = res.as_ref().and_then(preview_bitmap);
                let summary = res.as_ref().map(|r| {
                    format!(
                        "{}×{} PNG · {}px border · {} B",
                        r.image.width,
                        r.image.height,
                        outline,
                        r.png_bytes.len()
                    )
                });
                *cache = Some(CachedCutoutPreview {
                    key,
                    bitmap,
                    summary,
                });
            }
            cache
                .as_ref()
                .map_or((None, None), |c| (c.bitmap.clone(), c.summary.clone()))
        })
    } else {
        (None, None)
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
            } else {
                Text(
                    "Pick a PNG photo to preview automatic subject cutout.",
                    Modifier::empty(),
                    text_style(11.5, FontWeight::NORMAL, palette.text_muted),
                );
            }

            if let Some(summary) = summary_text.clone() {
                Text(
                    summary,
                    Modifier::empty().test_tag("sticker-cutout-summary"),
                    text_style(11.0, FontWeight::MEDIUM, palette.text_secondary),
                );
            }

            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    Text(
                        "Edge:",
                        Modifier::empty(),
                        text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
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
                                palette.text_primary
                            },
                            true,
                            Modifier::empty().test_tag(tag),
                            move || controls.tolerance.set(value),
                        );
                    }
                },
            );

            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    Text(
                        "Outline:",
                        Modifier::empty(),
                        text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                    for (label, px, tag) in [
                        ("None", 0u8, "sticker-cutout-outline-0"),
                        ("Thin", 6u8, "sticker-cutout-outline-6"),
                        ("Med", 12u8, "sticker-cutout-outline-12"),
                        ("Bold", 18u8, "sticker-cutout-outline-18"),
                    ] {
                        let selected = outline == px;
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
                                palette.text_primary
                            },
                            true,
                            Modifier::empty().test_tag(tag),
                            move || controls.outline_px.set(px),
                        );
                    }
                },
            );
        },
    );
}
