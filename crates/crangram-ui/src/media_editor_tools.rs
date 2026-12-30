//! Freeform crop handle controls, tone/blur adjustments, and movable text/arrow/sticker overlay
//! controls for the pre-send media editor (`README.md:543-545`).

use crangram_client::{CropHandle, DrawStrokeColor, PhotoAdjustments, StickerBadgeKind};
use cranpose::{
    prelude::{
        Column, ColumnSpec, LinearArrangement, Modifier, Row, RowSpec, Text, TextFieldState,
        VerticalAlignment, composable, remember,
    },
    text::FontWeight,
    widgets::{FlowRow, FlowSpec},
};
use cranpose_coroflow::Handle;

use crate::{
    presentation::{AdjustmentKind, MediaEditorSession, MediaEditorViewModel},
    theme::{CrangramPalette, text_style},
    widgets::{InputFieldSpec, PillButton, StyledTextField},
};

#[composable]
pub(crate) fn FreeformCropControls(
    editor_vm: Handle<MediaEditorViewModel>,
    session: MediaEditorSession,
    palette: CrangramPalette,
) {
    let crop = session.spec.crop.normalized();
    let label = format!(
        "Freeform frame: {}%..{}% X · {}%..{}% Y",
        crop.left_permille / 10,
        (crop.left_permille + crop.width_permille) / 10,
        crop.top_permille / 10,
        (crop.top_permille + crop.height_permille) / 10,
    );
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                label.clone(),
                Modifier::empty().test_tag("media-editor-crop-frame-label"),
                text_style(11.5, FontWeight::MEDIUM, palette.text_muted),
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for (text, handle, dx, dy, tag) in [
                        (
                            "TL +",
                            CropHandle::TopLeft,
                            50i16,
                            50i16,
                            "media-editor-crop-tl-in",
                        ),
                        (
                            "TL -",
                            CropHandle::TopLeft,
                            -50,
                            -50,
                            "media-editor-crop-tl-out",
                        ),
                        (
                            "TR +",
                            CropHandle::TopRight,
                            -50,
                            50,
                            "media-editor-crop-tr-in",
                        ),
                        (
                            "BL +",
                            CropHandle::BottomLeft,
                            50,
                            -50,
                            "media-editor-crop-bl-in",
                        ),
                        (
                            "BR +",
                            CropHandle::BottomRight,
                            -50,
                            -50,
                            "media-editor-crop-br-in",
                        ),
                        (
                            "BR -",
                            CropHandle::BottomRight,
                            50,
                            50,
                            "media-editor-crop-br-out",
                        ),
                        (
                            "Pan >",
                            CropHandle::Move,
                            50,
                            0,
                            "media-editor-crop-pan-right",
                        ),
                        (
                            "Pan v",
                            CropHandle::Move,
                            0,
                            50,
                            "media-editor-crop-pan-down",
                        ),
                    ] {
                        PillButton(
                            text.to_owned(),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty().test_tag(tag),
                            move || editor_vm.get().on_adjust_crop_handle(handle, dx, dy),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
pub(crate) fn AdjustmentsTool(
    editor_vm: Handle<MediaEditorViewModel>,
    session: MediaEditorSession,
    palette: CrangramPalette,
) {
    let adj = session.spec.adjustments;
    let is_identity = adj.is_identity();
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            for (kind, label, value, step, slug) in [
                (
                    AdjustmentKind::Exposure,
                    "Exposure",
                    i16::from(adj.exposure),
                    20i16,
                    "exposure",
                ),
                (
                    AdjustmentKind::Contrast,
                    "Contrast",
                    i16::from(adj.contrast),
                    20,
                    "contrast",
                ),
                (
                    AdjustmentKind::Saturation,
                    "Saturation",
                    i16::from(adj.saturation),
                    25,
                    "saturation",
                ),
                (
                    AdjustmentKind::Warmth,
                    "Warmth",
                    i16::from(adj.warmth),
                    25,
                    "warmth",
                ),
                (
                    AdjustmentKind::Blur,
                    "Blur",
                    i16::from(adj.blur_radius),
                    2,
                    "blur",
                ),
            ] {
                AdjustmentRow(editor_vm, kind, label, value, step, slug, palette);
            }
            if !is_identity {
                PillButton(
                    "Reset Adjustments".to_owned(),
                    palette.danger_soft,
                    palette.danger_red,
                    Modifier::empty().test_tag("media-editor-adj-reset"),
                    move || {
                        editor_vm
                            .get()
                            .on_set_adjustments(PhotoAdjustments::default());
                    },
                );
            }
        },
    );
}

#[composable]
fn AdjustmentRow(
    editor_vm: Handle<MediaEditorViewModel>,
    kind: AdjustmentKind,
    label: &'static str,
    value: i16,
    step: i16,
    slug: &'static str,
    palette: CrangramPalette,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            Text(
                format!("{label}: {value}"),
                Modifier::empty().test_tag(format!("media-editor-adj-{slug}-val")),
                text_style(12.0, FontWeight::MEDIUM, palette.text_primary),
            );
            Row(
                Modifier::empty(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(6.0)),
                move || {
                    PillButton(
                        "-".to_owned(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().test_tag(format!("media-editor-adj-{slug}-dec")),
                        move || editor_vm.get().on_step_adjustment(kind, -step),
                    );
                    PillButton(
                        "+".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag(format!("media-editor-adj-{slug}-inc")),
                        move || editor_vm.get().on_step_adjustment(kind, step),
                    );
                },
            );
        },
    );
}

#[composable]
pub(crate) fn OverlaysTool(
    editor_vm: Handle<MediaEditorViewModel>,
    session: MediaEditorSession,
    palette: CrangramPalette,
) {
    let text_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let active_color = session.active_color;
    let overlays = session.spec.overlays.clone();
    let selected = session.selected_overlay;

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    StyledTextField(
                        text_field,
                        InputFieldSpec::single_line("Overlay text..."),
                        Modifier::empty()
                            .weight(1.0)
                            .test_tag("media-editor-overlay-text-input"),
                        palette,
                    );
                    PillButton(
                        "Add Text".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty().test_tag("media-editor-add-text-btn"),
                        move || {
                            let val = text_field.text();
                            if !val.trim().is_empty() {
                                editor_vm.get().on_add_text_overlay(val);
                                text_field.set_text("");
                            }
                        },
                    );
                },
            );
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    PillButton(
                        "+ Arrow".to_owned(),
                        palette.surface,
                        palette.text_primary,
                        Modifier::empty().test_tag("media-editor-add-arrow-btn"),
                        move || editor_vm.get().on_add_arrow_overlay(),
                    );
                    for badge in StickerBadgeKind::ALL {
                        let slug = badge.label().to_lowercase();
                        PillButton(
                            format!("+ {}", badge.label()),
                            palette.surface,
                            palette.text_primary,
                            Modifier::empty().test_tag(format!("media-editor-add-sticker-{slug}")),
                            move || editor_vm.get().on_add_sticker_overlay(badge),
                        );
                    }
                },
            );
            if !overlays.is_empty() {
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        for (label, dx, dy, tag) in [
                            ("<", -80i16, 0i16, "media-editor-overlay-move-left"),
                            (">", 80, 0, "media-editor-overlay-move-right"),
                            ("^", 0, -80, "media-editor-overlay-move-up"),
                            ("v", 0, 80, "media-editor-overlay-move-down"),
                        ] {
                            PillButton(
                                label.to_owned(),
                                palette.surface,
                                palette.text_primary,
                                Modifier::empty().test_tag(tag),
                                move || editor_vm.get().on_move_selected_overlay(dx, dy),
                            );
                        }
                        PillButton(
                            "Remove".to_owned(),
                            palette.danger_soft,
                            palette.danger_red,
                            Modifier::empty().test_tag("media-editor-overlay-remove-btn"),
                            move || editor_vm.get().on_remove_selected_overlay(),
                        );
                    },
                );
                let items = overlays.clone();
                FlowRow(
                    Modifier::empty().fill_max_width(),
                    FlowSpec::new()
                        .main_axis_spacing(6.0)
                        .cross_axis_spacing(6.0),
                    move || {
                        for (idx, item) in items.iter().enumerate() {
                            let active = selected == Some(idx);
                            PillButton(
                                item.summary_label(),
                                if active {
                                    palette.accent
                                } else {
                                    palette.surface
                                },
                                if active {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                                Modifier::empty()
                                    .test_tag(format!("media-editor-overlay-select-{idx}")),
                                move || editor_vm.get().on_select_overlay(Some(idx)),
                            );
                        }
                    },
                );
            }
            FlowRow(
                Modifier::empty().fill_max_width(),
                FlowSpec::new()
                    .main_axis_spacing(6.0)
                    .cross_axis_spacing(6.0),
                move || {
                    for color in DrawStrokeColor::ALL {
                        let is_selected = color == active_color;
                        PillButton(
                            color.label().to_owned(),
                            if is_selected {
                                palette.accent_soft
                            } else {
                                palette.surface
                            },
                            if is_selected {
                                palette.accent_text
                            } else {
                                palette.text_primary
                            },
                            Modifier::empty().test_tag(format!(
                                "media-editor-overlay-color-{}",
                                color.label().to_lowercase()
                            )),
                            move || editor_vm.get().on_set_color(color),
                        );
                    }
                },
            );
        },
    );
}
