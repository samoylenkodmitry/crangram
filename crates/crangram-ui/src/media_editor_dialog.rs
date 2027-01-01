// Liquid Glass pre-send media editor dialog: crop, rotate, draw, spoiler, caption placement, quality (M02).

use std::rc::Rc;

use crangram_client::{
    CaptionPlacement, CropPreset, DrawPoint, DrawStrokeColor, LivePhotoMode, MediaDeliveryFormat,
    MediaQuality, MediaSpoilerMode, RgbaImage,
};
use cranpose::{
    AsyncImage,
    liquid::LiquidTheme,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, ContentScale,
        CornerRadii, DrawStyle, LinearArrangement, Modifier, MutableState, Path, Point, Rect, Row,
        RowSpec, ScrollState, Size, Stroke, StrokeCap, StrokeJoin, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};
use cranpose_services::{ImageLoadState, ImageRequest, rememberAsyncImage};

use crate::{
    icons::{IconButtonSpec, IconKind, VectorIconButtonWithModifier},
    media_editor_tools::{AdjustmentsTool, FreeformCropControls, OverlaysTool, VideoEditTool},
    presentation::{
        MediaEditorSession, MediaEditorViewModel, MotionChoice, media_editor_summary_badge,
    },
    quiet_tap::QuietTap as _,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, CrangramVerticalScrollbar, GlassHairline, InputFieldSpec, PillButton,
        PillButtonEnabled, StyledTextField, content_image_key, glass_modal_modifier,
        single_line_options,
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum EditorToolTab {
    #[default]
    CropRotate,
    Video,
    Adjust,
    Draw,
    Overlays,
    Options,
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorMediaKind {
    Photo,
    Video,
}

#[composable]
pub(crate) fn MediaEditorSlot(editor_vm: Handle<MediaEditorViewModel>, palette: CrangramPalette) {
    let open = editor_vm
        .get()
        .session()
        .collectAsStateWithLifecycle()
        .read(Option::is_some);
    if !open {
        return;
    }
    MediaEditorDialog(editor_vm, palette);
}

#[composable]
fn MediaEditorDialog(editor_vm: Handle<MediaEditorViewModel>, palette: CrangramPalette) {
    let on_close = Callback::new(move || editor_vm.get().on_close());

    crate::list_actions::ActionDialog(on_close, move |place| {
        let Some(session) = editor_vm
            .get()
            .session()
            .collectAsStateWithLifecycle()
            .get()
        else {
            return;
        };
        if session.decoded_rgba.is_none()
            && let Some(original) = session.original()
        {
            let decode_req = ImageRequest::bytes(
                content_image_key("media-editor-src", original),
                original.to_arc(),
            );
            let state = rememberAsyncImage(decode_req).value();
            if let ImageLoadState::Ready(bitmap) = state
                && let Ok(rgba) = RgbaImage::new(
                    bitmap.width(),
                    bitmap.height(),
                    bitmap.rgba8_pixels().into_owned(),
                )
            {
                editor_vm.get().on_decoded_rgba(rgba);
            }
        }

        let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
        let caption_state = remember(|| TextFieldState::new("")).with(|s| *s);
        let media_kind = if session.is_video() {
            EditorMediaKind::Video
        } else {
            EditorMediaKind::Photo
        };
        let active_tab = rememberMutableStateOf(move || match media_kind {
            EditorMediaKind::Video => EditorToolTab::Video,
            EditorMediaKind::Photo => EditorToolTab::CropRotate,
        });
        let badge = media_editor_summary_badge(&session);
        let photo_quality = (!session.is_gif()
            && media_kind == EditorMediaKind::Photo
            && session.spec.delivery == MediaDeliveryFormat::CompressedPhoto)
            .then_some(session.spec.quality);

        LiquidTheme(palette.liquid_theme(), move || {
            let session_inner = session.clone();
            let badge_inner = badge.clone();
            Column(
                glass_modal_modifier(
                    place.padding(10.0).width_in(296.0, 560.0).fill_max_width(),
                    22.0,
                    palette,
                )
                .keep_taps()
                .height_in(320.0, 660.0)
                .padding(14.0)
                .test_tag("media-editor-dialog"),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                move || {
                    MediaEditorHeader(editor_vm, badge_inner.clone(), photo_quality, palette);
                    GlassHairline(palette, 0.0, 0.0);
                    let session_body = session_inner.clone();
                    let session_footer = session_inner.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .weight(1.0)
                            .clip_to_bounds(),
                        BoxSpec::new(),
                        move || {
                            let session_col = session_body.clone();
                            Column(
                                Modifier::empty()
                                    .fill_max_width()
                                    .vertical_scroll(scroll, false)
                                    .padding_each(0.0, 2.0, 10.0, 6.0),
                                ColumnSpec::new()
                                    .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                                move || {
                                    if let Some(reply) = &session_col.target.reply {
                                        crate::widgets::MediaReplyBanner(
                                            reply,
                                            "media-editor-reply",
                                            true,
                                            palette,
                                            Callback::new(move || editor_vm.get().on_clear_reply()),
                                        );
                                    }
                                    if let Some(reason) = &session_col.send_error {
                                        Text(
                                            reason.clone(),
                                            Modifier::empty().test_tag("media-editor-send-error"),
                                            text_style(
                                                13.0,
                                                FontWeight::MEDIUM,
                                                palette.danger_red,
                                            ),
                                        );
                                    }
                                    MediaEditorPreview(
                                        editor_vm,
                                        session_col.clone(),
                                        active_tab.get(),
                                        caption_state,
                                        palette,
                                    );
                                    if session_col.is_gif() {
                                        OptionsTool(editor_vm, session_col.clone(), palette);
                                        return;
                                    }
                                    MediaEditorToolTabs(
                                        active_tab,
                                        media_kind,
                                        session_col.supports_motion(),
                                        palette,
                                    );
                                    MediaEditorToolBody(
                                        editor_vm,
                                        active_tab.get(),
                                        session_col.clone(),
                                        palette,
                                    );
                                },
                            );
                            CrangramVerticalScrollbar(
                                scroll,
                                palette,
                                Modifier::empty()
                                    .align(Alignment::CENTER_END)
                                    .fill_max_height(),
                            );
                        },
                    );
                    GlassHairline(palette, 0.0, 0.0);
                    MediaEditorFooter(editor_vm, session_footer, caption_state, palette);
                },
            );
        });
    });
}

#[composable]
fn MediaEditorHeader(
    editor_vm: Handle<MediaEditorViewModel>,
    badge: String,
    photo_quality: Option<MediaQuality>,
    palette: CrangramPalette,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let badge_col = badge.clone();
            Column(
                Modifier::empty().weight(1.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(2.0)),
                move || {
                    TextWithOptions(
                        "Edit Media",
                        Modifier::empty().test_tag("media-editor-title"),
                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                        single_line_options(),
                    );
                    TextWithOptions(
                        badge_col.clone(),
                        Modifier::empty().test_tag("media-editor-summary"),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                        single_line_options(),
                    );
                },
            );
            if let Some(quality) = photo_quality {
                let hd = quality == MediaQuality::High;
                let next = if hd {
                    MediaQuality::Standard
                } else {
                    MediaQuality::High
                };
                PillButton(
                    if hd { "HD" } else { "Use HD" }.to_owned(),
                    if hd {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    if hd {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    },
                    Modifier::empty()
                        .test_tag("media-editor-hd")
                        .content_description(if hd {
                            "Use standard photo quality"
                        } else {
                            "Use high photo quality"
                        }),
                    move || editor_vm.get().on_set_quality(next),
                );
            }
            VectorIconButtonWithModifier(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 32.0),
                Modifier::empty().test_tag("media-editor-close-btn"),
                move || editor_vm.get().on_close(),
            );
        },
    );
}

#[composable]
fn GifPreviewUnavailable(palette: CrangramPalette) {
    Text(
        "No preview available. Send the original GIF.".to_owned(),
        Modifier::empty()
            .padding(12.0)
            .test_tag("media-editor-gif-no-preview"),
        text_style(13.0, FontWeight::MEDIUM, palette.text_secondary),
    );
}

#[composable]
fn MediaEditorPreview(
    editor_vm: Handle<MediaEditorViewModel>,
    session: MediaEditorSession,
    active_tab: EditorToolTab,
    caption_state: TextFieldState,
    palette: CrangramPalette,
) {
    let caption_preview = caption_state.text().trim().to_owned();
    let caption_above = session.spec.caption_placement == CaptionPlacement::Above;
    let is_spoiler = session.spec.spoiler == MediaSpoilerMode::Spoiler;
    let crop = session.spec.crop.normalized();
    let strokes = Rc::new(session.spec.strokes.clone());
    let overlays = Rc::new(session.spec.overlays.clone());
    let selected_overlay = session.selected_overlay;
    let gif_preview = session.is_gif();
    let preview_size = rememberMutableStateOf(|| Size {
        width: 260.0,
        height: 112.0,
    });

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            if caption_above && !caption_preview.is_empty() {
                Text(
                    caption_preview.clone(),
                    Modifier::empty()
                        .fill_max_width()
                        .rounded_corners(10.0)
                        .background(palette.surface)
                        .padding_symmetric(10.0, 6.0)
                        .test_tag("media-editor-caption-preview-above"),
                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
            let preview_req = session.preview_bytes.as_ref().map(|bytes| {
                ImageRequest::bytes(
                    content_image_key("media-editor-preview", bytes),
                    bytes.to_arc(),
                )
            });
            let strokes_draw = Rc::clone(&strokes);
            let overlays_click = Rc::clone(&overlays);
            let overlays_draw = Rc::clone(&overlays);
            Box(
                Modifier::empty()
                    .fill_max_width()
                    .height(112.0)
                    .rounded_corners(14.0)
                    .background(palette.surface)
                    .report_size_state(preview_size)
                    .test_tag("media-editor-preview-box")
                    .clickable(move |pt| {
                        let sz = preview_size.get_non_reactive();
                        let w = sz.width.max(1.0);
                        let h = sz.height.max(1.0);
                        let x = ((pt.x / w).clamp(0.0, 1.0) * 1000.0).round() as u16;
                        let y = ((pt.y / h).clamp(0.0, 1.0) * 1000.0).round() as u16;
                        if active_tab == EditorToolTab::Overlays
                            && let Some(sel) = selected_overlay
                            && let Some(item) = overlays_click.get(sel)
                        {
                            let (cx, cy) = item.center_permille();
                            let dx = (i32::from(x) - i32::from(cx)).clamp(-1000, 1000) as i16;
                            let dy = (i32::from(y) - i32::from(cy)).clamp(-1000, 1000) as i16;
                            editor_vm.get().on_move_selected_overlay(dx, dy);
                        } else {
                            editor_vm.get().on_add_stroke(vec![DrawPoint {
                                x_permille: x,
                                y_permille: y,
                            }]);
                        }
                    }),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    if let Some(request) = preview_req.clone() {
                        let gif = gif_preview;
                        AsyncImage(
                            request,
                            Some(
                                if gif {
                                    "GIF thumbnail"
                                } else {
                                    "Edited media preview"
                                }
                                .into(),
                            ),
                            Modifier::empty().fill_max_size(),
                            ContentScale::Fit,
                            || {},
                            move |_| {
                                if gif {
                                    GifPreviewUnavailable(palette);
                                }
                            },
                        );
                    } else {
                        GifPreviewUnavailable(palette);
                    }
                    let strokes_canvas = Rc::clone(&strokes_draw);
                    let overlays_canvas = Rc::clone(&overlays_draw);
                    Canvas(Modifier::empty().fill_max_size(), move |scope| {
                        let size = scope.size();
                        if active_tab == EditorToolTab::CropRotate && !crop.is_full() {
                            let rx = (f32::from(crop.left_permille) / 1000.0) * size.width;
                            let ry = (f32::from(crop.top_permille) / 1000.0) * size.height;
                            let rw = (f32::from(crop.width_permille) / 1000.0) * size.width;
                            let rh = (f32::from(crop.height_permille) / 1000.0) * size.height;
                            scope.draw_rect_at_stroked(
                                Rect::from_origin_size(Point::new(rx, ry), Size::new(rw, rh)),
                                Brush::solid(palette.accent),
                                Stroke::new(2.0),
                            );
                            for (hx, hy) in
                                [(rx, ry), (rx + rw, ry), (rx, ry + rh), (rx + rw, ry + rh)]
                            {
                                scope.draw_circle(
                                    Brush::solid(palette.accent),
                                    Point::new(hx, hy),
                                    4.0,
                                );
                            }
                        }
                        if active_tab == EditorToolTab::Overlays {
                            for (idx, item) in overlays_canvas.iter().enumerate() {
                                let (cx, cy) = item.center_permille();
                                let px = (f32::from(cx) / 1000.0) * size.width;
                                let py = (f32::from(cy) / 1000.0) * size.height;
                                let ring = if selected_overlay == Some(idx) {
                                    palette.accent
                                } else {
                                    Color::rgba(1.0, 1.0, 1.0, 0.7)
                                };
                                scope.draw_circle_stroked(
                                    Brush::solid(ring),
                                    Point::new(px, py),
                                    7.0,
                                    Stroke::new(2.0),
                                );
                            }
                        }
                        for stroke in strokes_canvas.iter() {
                            if stroke.points.is_empty() {
                                continue;
                            }
                            let c = stroke.color.rgba();
                            let color = Color::rgba(
                                f32::from(c[0]) / 255.0,
                                f32::from(c[1]) / 255.0,
                                f32::from(c[2]) / 255.0,
                                0.85,
                            );
                            if stroke.points.len() == 1 {
                                let p = stroke.points[0];
                                let cx = (f32::from(p.x_permille) / 1000.0) * size.width;
                                let cy = (f32::from(p.y_permille) / 1000.0) * size.height;
                                scope.draw_circle(Brush::solid(color), Point::new(cx, cy), 5.0);
                            } else {
                                let mut path = Path::new();
                                for (idx, p) in stroke.points.iter().enumerate() {
                                    let x = (f32::from(p.x_permille) / 1000.0) * size.width;
                                    let y = (f32::from(p.y_permille) / 1000.0) * size.height;
                                    if idx == 0 {
                                        path.move_to(Point::new(x, y));
                                    } else {
                                        path.line_to(Point::new(x, y));
                                    }
                                }
                                scope.draw_path(
                                    &path,
                                    Brush::solid(color),
                                    DrawStyle::Stroke(Stroke {
                                        width: 4.0,
                                        cap: StrokeCap::Round,
                                        join: StrokeJoin::Round,
                                    }),
                                );
                            }
                        }
                        if is_spoiler {
                            scope.draw_round_rect_at(
                                Rect::from_origin_size(Point::new(0.0, 0.0), size),
                                Brush::solid(Color::rgba(0.05, 0.08, 0.14, 0.62)),
                                CornerRadii::uniform(14.0),
                            );
                        }
                    });
                    if is_spoiler {
                        TextWithOptions(
                            "Spoiler Cover Enabled",
                            Modifier::empty()
                                .rounded_corners(12.0)
                                .background(palette.surface_elevated)
                                .padding_symmetric(10.0, 5.0)
                                .test_tag("media-editor-spoiler-badge"),
                            text_style(12.0, FontWeight::SEMI_BOLD, palette.text_primary),
                            single_line_options(),
                        );
                    }
                },
            );
            if !caption_above && !caption_preview.is_empty() {
                Text(
                    caption_preview.clone(),
                    Modifier::empty()
                        .fill_max_width()
                        .rounded_corners(10.0)
                        .background(palette.surface)
                        .padding_symmetric(10.0, 6.0)
                        .test_tag("media-editor-caption-preview-below"),
                    text_style(13.0, FontWeight::NORMAL, palette.text_primary),
                );
            }
            if let Some(err) = session.error.as_deref() {
                Text(
                    err.to_owned(),
                    Modifier::empty().test_tag("media-editor-error"),
                    text_style(12.0, FontWeight::NORMAL, palette.danger_red),
                );
            }
        },
    );
}

#[composable]
fn MediaEditorToolTabs(
    active_tab: MutableState<EditorToolTab>,
    media_kind: EditorMediaKind,
    supports_motion: bool,
    palette: CrangramPalette,
) {
    let current = active_tab.get();
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            let tabs: &[(EditorToolTab, &str, &str)] = match media_kind {
                EditorMediaKind::Video => &[
                    (EditorToolTab::Video, "Video", "media-editor-tab-video"),
                    (
                        EditorToolTab::Options,
                        "Options",
                        "media-editor-tab-options",
                    ),
                    (EditorToolTab::CropRotate, "Crop", "media-editor-tab-crop"),
                ],
                EditorMediaKind::Photo => &[
                    (EditorToolTab::CropRotate, "Crop", "media-editor-tab-crop"),
                    (EditorToolTab::Adjust, "Adjust", "media-editor-tab-adjust"),
                    (EditorToolTab::Draw, "Draw", "media-editor-tab-draw"),
                    (
                        EditorToolTab::Overlays,
                        "Overlays",
                        "media-editor-tab-overlays",
                    ),
                    (
                        EditorToolTab::Options,
                        "Options",
                        "media-editor-tab-options",
                    ),
                ],
            };
            let motion = supports_motion.then_some((
                EditorToolTab::Motion,
                "Live Photo",
                "media-editor-tab-motion",
            ));
            for &(tab, label, tag) in tabs.iter().chain(motion.iter()) {
                let selected = tab == current;
                PillButton(
                    label.to_owned(),
                    if selected {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    if selected {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    },
                    Modifier::empty().test_tag(tag),
                    move || active_tab.set(tab),
                );
            }
        },
    );
}

#[composable]
fn MediaEditorToolBody(
    editor_vm: Handle<MediaEditorViewModel>,
    tab: EditorToolTab,
    session: MediaEditorSession,
    palette: CrangramPalette,
) {
    let picker = crate::media_editor_tools::motion_clip_picker(editor_vm);
    match tab {
        EditorToolTab::CropRotate => CropRotateTool(editor_vm, session, palette),
        EditorToolTab::Video => VideoEditTool(editor_vm, session, palette),
        EditorToolTab::Adjust => AdjustmentsTool(editor_vm, session, palette),
        EditorToolTab::Draw => DrawTool(editor_vm, session, palette),
        EditorToolTab::Overlays => OverlaysTool(editor_vm, session, palette),
        EditorToolTab::Options => OptionsTool(editor_vm, session, palette),
        EditorToolTab::Motion => MotionTool(editor_vm, session, palette, picker),
    }
}

#[composable]
fn CropRotateTool(
    editor_vm: Handle<MediaEditorViewModel>,
    session: MediaEditorSession,
    palette: CrangramPalette,
) {
    let rotation_degrees = session.spec.rotation.degrees();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for (preset, label, tag) in [
                        (CropPreset::Full, "Full", "media-editor-crop-full"),
                        (CropPreset::Square, "1:1", "media-editor-crop-square"),
                        (CropPreset::Landscape4x3, "4:3", "media-editor-crop-4x3"),
                        (CropPreset::Widescreen16x9, "16:9", "media-editor-crop-16x9"),
                        (CropPreset::Center80, "80%", "media-editor-crop-80"),
                    ] {
                        PillButton(
                            label.to_owned(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty().test_tag(tag),
                            move || editor_vm.get().on_crop_preset(preset),
                        );
                    }
                    PillButton(
                        format!("Rotate {rotation_degrees} deg"),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag("media-editor-rotate-btn"),
                        move || editor_vm.get().on_rotate_cw(),
                    );
                },
            );
            FreeformCropControls(editor_vm, session.clone(), palette);
        },
    );
}

#[composable]
fn DrawTool(
    editor_vm: Handle<MediaEditorViewModel>,
    session: MediaEditorSession,
    palette: CrangramPalette,
) {
    let active_color = session.active_color;
    let has_strokes = !session.spec.strokes.is_empty();
    FlowRow(
        Modifier::empty().fill_max_width(),
        FlowSpec::new()
            .main_axis_spacing(6.0)
            .cross_axis_spacing(6.0),
        move || {
            for color in DrawStrokeColor::ALL {
                let selected = color == active_color;
                let tag = format!("media-editor-color-{}", color.label().to_lowercase());
                PillButton(
                    color.label().to_owned(),
                    if selected {
                        palette.accent_soft
                    } else {
                        palette.surface
                    },
                    if selected {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    },
                    Modifier::empty().test_tag(&tag),
                    move || editor_vm.get().on_set_color(color),
                );
            }
            PillButton(
                "Draw Mark".to_owned(),
                palette.surface,
                palette.text_primary,
                Modifier::empty().test_tag("media-editor-draw-mark-btn"),
                move || editor_vm.get().on_add_highlight_mark(),
            );
            if has_strokes {
                PillButton(
                    "Undo".to_owned(),
                    palette.surface,
                    palette.text_primary,
                    Modifier::empty().test_tag("media-editor-undo-stroke"),
                    move || editor_vm.get().on_undo_stroke(),
                );
                PillButton(
                    "Clear".to_owned(),
                    palette.danger_soft,
                    palette.danger_red,
                    Modifier::empty().test_tag("media-editor-clear-strokes"),
                    move || editor_vm.get().on_clear_strokes(),
                );
            }
        },
    );
}

#[composable]
fn MotionTool(
    editor_vm: Handle<MediaEditorViewModel>,
    session: MediaEditorSession,
    palette: CrangramPalette,
    choose_motion: Callback,
) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            if session.supports_motion() {
                let active_live = session.spec.live_photo;
                let has_clip = session.spec.live_video_bytes.is_some();
                if let Some(message) = session.motion_error.as_ref() {
                    Text(
                        message.clone(),
                        Modifier::empty().test_tag("media-editor-motion-error"),
                        text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                    );
                }
                Text(
                    if session.picking_motion.is_some() {
                        "Choosing a motion clip…".to_owned()
                    } else if active_live.is_live() && has_clip {
                        format!("Motion clip attached · {}", active_live.label())
                    } else {
                        "Live or Motion Photo".to_owned()
                    },
                    Modifier::empty().test_tag("media-editor-live-photo-label"),
                    text_style(11.5, FontWeight::MEDIUM, palette.text_secondary),
                );
                let picker = choose_motion.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        for mode in LivePhotoMode::ALL {
                            let selected = mode == active_live;
                            let tag = format!("media-editor-live-{}", mode.label().to_lowercase());
                            let pick = picker.clone();
                            PillButton(
                                mode.label().to_owned(),
                                if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty().test_tag(&tag),
                                move || {
                                    if editor_vm.get().on_choose_motion(MotionChoice::Mode(mode)) {
                                        pick.call();
                                    }
                                },
                            );
                        }
                        if has_clip {
                            let pick = picker.clone();
                            PillButton(
                                "Replace clip".to_owned(),
                                palette.surface,
                                palette.accent_text,
                                Modifier::empty().test_tag("media-editor-motion-replace"),
                                move || {
                                    if editor_vm.get().on_choose_motion(MotionChoice::Replace) {
                                        pick.call();
                                    }
                                },
                            );
                        }
                    },
                );
            }
        },
    );
}

#[composable]
fn OptionsTool(
    editor_vm: Handle<MediaEditorViewModel>,
    session: MediaEditorSession,
    palette: CrangramPalette,
) {
    let spoiler_on = session.spec.spoiler == MediaSpoilerMode::Spoiler;
    let caption_above = session.spec.caption_placement == CaptionPlacement::Above;
    let as_file = session.spec.delivery == MediaDeliveryFormat::OriginalFile;
    let muted_gif = session.spec.delivery == MediaDeliveryFormat::MutedGif;
    let is_video = session.is_video();
    let gif = session.is_gif();
    let active_quality = session.spec.quality;

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    PillButton(
                        if spoiler_on {
                            "Spoiler: On".to_owned()
                        } else {
                            "Spoiler: Off".to_owned()
                        },
                        if spoiler_on {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        if spoiler_on {
                            palette.accent_text
                        } else {
                            palette.text_primary
                        },
                        Modifier::empty().test_tag("media-editor-spoiler-toggle"),
                        move || editor_vm.get().on_toggle_spoiler(),
                    );
                    PillButton(
                        if caption_above {
                            "Caption: Above".to_owned()
                        } else {
                            "Caption: Below".to_owned()
                        },
                        if caption_above {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        if caption_above {
                            palette.accent_text
                        } else {
                            palette.text_primary
                        },
                        Modifier::empty().test_tag("media-editor-caption-placement-toggle"),
                        move || editor_vm.get().on_toggle_caption_placement(),
                    );
                    if gif {
                        return;
                    }
                    PillButton(
                        if as_file {
                            "Send: File".to_owned()
                        } else if muted_gif {
                            "Send: GIF".to_owned()
                        } else if is_video {
                            "Send: Video".to_owned()
                        } else {
                            "Send: Photo".to_owned()
                        },
                        if as_file {
                            palette.accent_soft
                        } else {
                            palette.surface
                        },
                        if as_file {
                            palette.accent_text
                        } else {
                            palette.text_primary
                        },
                        Modifier::empty().test_tag("media-editor-delivery-toggle"),
                        move || editor_vm.get().on_toggle_delivery(),
                    );
                    if is_video {
                        PillButton(
                            if muted_gif {
                                "Mute as GIF: On".to_owned()
                            } else {
                                "Mute as GIF: Off".to_owned()
                            },
                            if muted_gif {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            if muted_gif {
                                palette.accent_text
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().test_tag("media-editor-mute-gif-toggle"),
                            move || editor_vm.get().on_toggle_muted_gif(),
                        );
                    }
                },
            );
            if gif {
                return;
            }
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for quality in MediaQuality::ALL {
                        let selected = quality == active_quality;
                        let tag =
                            format!("media-editor-quality-{}", quality.label().to_lowercase());
                        PillButton(
                            quality.label().to_owned(),
                            if selected {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            if selected {
                                palette.accent_text
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().test_tag(&tag),
                            move || editor_vm.get().on_set_quality(quality),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn MediaEditorFooter(
    editor_vm: Handle<MediaEditorViewModel>,
    session: MediaEditorSession,
    caption_state: TextFieldState,
    palette: CrangramPalette,
) {
    let can_send = session.can_send();
    let action = match session.target.delivery {
        crangram_client::SendDeliveryMode::Silent => "Send silently",
        crangram_client::SendDeliveryMode::Normal if session.is_gif() => "Send GIF",
        crangram_client::SendDeliveryMode::Normal => "Send Media",
        crangram_client::SendDeliveryMode::WhenOnline => "When online",
        crangram_client::SendDeliveryMode::Recurring { .. }
        | crangram_client::SendDeliveryMode::Scheduled(_) => "Schedule",
    };
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let chat = session.target.draft.chat;
            let owner = editor_vm
                .get()
                .profile()
                .collectAsStateWithLifecycle()
                .read(|profile| profile.as_ref().map(|me| me.user_id));
            let private = chat.is_other_user(owner);
            let open = rememberMutableStateOf(|| false);
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledTextField(
                        caption_state,
                        InputFieldSpec::single_line("Add a caption"),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("media-editor-caption-input"),
                        palette,
                    );
                    if private {
                        let picker = viewModel(("editor-effects", chat), move |scope| {
                            editor_vm.get().effect_picker(scope)
                        });
                        let selected = editor_vm
                            .get()
                            .effect_id()
                            .collectAsStateWithLifecycle()
                            .get();
                        crate::effects_dice_emoji_ui::MediaEffectAction(
                            chat,
                            selected,
                            picker,
                            open,
                            crate::effects_dice_emoji_ui::MediaEffectPlacement::Caption,
                            palette,
                        );
                    }
                },
            );
            let mut send = Modifier::empty().test_tag("media-editor-send-btn");
            if private && can_send {
                send = send.on_long_press("Choose a message effect", move || open.set(true));
            }
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let send = send.clone();
                    PillButton(
                        "Reset".to_owned(),
                        palette.surface,
                        palette.text_secondary,
                        Modifier::empty().test_tag("media-editor-reset-btn"),
                        move || editor_vm.get().on_reset(),
                    );
                    Row(
                        Modifier::empty(),
                        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                        move || {
                            PillButton(
                                "Cancel".to_owned(),
                                palette.surface,
                                palette.text_primary,
                                Modifier::empty().test_tag("media-editor-cancel-btn"),
                                move || editor_vm.get().on_close(),
                            );
                            PillButtonEnabled(
                                action.to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                can_send,
                                send.clone(),
                                move || {
                                    editor_vm.get().on_set_caption(caption_state.text());
                                    editor_vm.get().on_send();
                                },
                            );
                        },
                    );
                },
            );
        },
    );
}
