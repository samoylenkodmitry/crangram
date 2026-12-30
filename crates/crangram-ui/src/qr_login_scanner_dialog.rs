//! Cross-platform QR code login approval modal (`README.md:113`) backed by Cranpose's
//! `rememberCameraQrCodes` / `rememberCameraFrames` services with manual `tg://login?token=`
//! fallback for camera-free environments.

use crangram_client::parse_login_qr_token;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, CollectEvents, Color, Column, ColumnSpec,
        DisposableEffect, DisposableEffectResult, LinearArrangement, Modifier, Point, Rect,
        RoundedCornerShape, Row, RowSpec, ScrollState, Stroke, Text, TextFieldState,
        TextWithOptions, VerticalAlignment, composable, remember, rememberMutableStateOf,
    },
    text::FontWeight,
    widgets::DialogSpec,
};
use cranpose_coroflow::Handle;
use cranpose_services::{
    CameraState, camera_state, latest_camera_frame, rememberCameraFrames, rememberCameraQrCodes,
    rememberCameraState, start_camera, stop_camera,
};

use crate::{
    call_view::{PreviewMirror, crop_src_rect, downscale_camera_frame},
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButtonWithModifier},
    presentation::SettingsViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{
        Callback, GlassHairline, InputFieldSpec, PillButton, PillButtonEnabled, StyledTextField,
        glass_modal_modifier, single_line_options,
    },
};

#[composable]
pub(crate) fn QrLoginScannerDialog(
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
    on_close: Callback,
) {
    let cam_state = rememberCameraState().get();
    let detected_uri = rememberMutableStateOf(|| None::<String>);
    let scan_error = rememberMutableStateOf(|| None::<String>);
    let manual_field = remember(|| TextFieldState::new("")).with(|s| *s);
    let preview = rememberMutableStateOf(|| {
        latest_camera_frame().and_then(|frame| {
            downscale_camera_frame(&frame, PreviewMirror::Normal).map(|bmp| (frame.sequence, bmp))
        })
    });

    DisposableEffect((), move |_| {
        let started_here = !camera_state().is_active() && start_camera().is_ok();
        DisposableEffectResult::new(move || {
            if started_here {
                stop_camera();
            }
        })
    });

    CollectEvents(rememberCameraFrames(), (), move |frame| {
        if preview.get_non_reactive().map(|(seq, _)| seq) == Some(frame.sequence) {
            return;
        }
        if let Some(bmp) = downscale_camera_frame(&frame, PreviewMirror::Normal) {
            preview.set(Some((frame.sequence, bmp)));
        }
    });

    CollectEvents(rememberCameraQrCodes(), (), move |code| {
        if detected_uri.get_non_reactive().is_some() {
            return;
        }
        if parse_login_qr_token(&code.payload).is_some() {
            scan_error.set(None);
            detected_uri.set(Some(code.payload));
        } else {
            scan_error.set(Some(
                "Scanned QR code is not a Telegram login code.".to_owned(),
            ));
        }
    });

    let detected = detected_uri.get();
    let err_text = scan_error.get();
    let current_bitmap = preview.get().map(|(_, bmp)| bmp);
    let manual_text = manual_field.text();
    let manual_valid = parse_login_qr_token(&manual_text).is_some();

    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);
    let close_for_dialog = on_close.clone();

    crate::glass::GlassDialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| close_for_dialog.call(),
        move || {
            let close_hdr = on_close.clone();
            let close_confirm = on_close.clone();
            let close_manual = on_close.clone();
            let detected_card = detected.clone();
            let err_card = err_text.clone();
            let bmp_view = current_bitmap.clone();
            let cam_view = cam_state.clone();

            Column(
                glass_modal_modifier(
                    Modifier::empty()
                        .test_tag("qr-login-scanner-dialog")
                        .width_in(300.0, 440.0)
                        .height_in(260.0, 620.0),
                    22.0,
                    palette,
                )
                .clip_to_bounds()
                .vertical_scroll(scroll, false)
                .padding(16.0),
                ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(10.0)),
                move || {
                    let close_btn = close_hdr.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpaceBetween)
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Row(
                                Modifier::empty(),
                                RowSpec::new()
                                    .horizontal_arrangement(LinearArrangement::SpacedBy(8.0))
                                    .vertical_alignment(VerticalAlignment::CenterVertically),
                                move || {
                                    VectorIcon(IconKind::SwitchCamera, palette.accent_text, 18.0);
                                    TextWithOptions(
                                        "Link Desktop Device".to_owned(),
                                        Modifier::empty(),
                                        text_style(16.0, FontWeight::BOLD, palette.text_primary),
                                        single_line_options(),
                                    );
                                },
                            );
                            let c = close_btn.clone();
                            VectorIconButtonWithModifier(
                                IconKind::Close,
                                IconButtonSpec::round(
                                    palette.surface,
                                    palette.text_secondary,
                                    30.0,
                                ),
                                Modifier::empty().test_tag("qr-scanner-close"),
                                move || c.call(),
                            );
                        },
                    );

                    Text(
                        "Point your camera at the login QR code shown on another Telegram app, or paste a tg://login link below.",
                        Modifier::empty(),
                        text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
                    );

                    let bmp_inner = bmp_view.clone();
                    let cam_inner = cam_view.clone();
                    Box(
                        Modifier::empty()
                            .fill_max_width()
                            .height(190.0)
                            .rounded_corners(16.0)
                            .background(Color::from_rgb_u8(0x10, 0x1A, 0x29))
                            .clip_to_bounds()
                            .border(
                                1.5,
                                Brush::solid(Color::from_rgba_u8(255, 255, 255, 64)),
                                RoundedCornerShape::uniform(16.0),
                            )
                            .test_tag("qr-scanner-viewfinder"),
                        BoxSpec::new().content_alignment(Alignment::CENTER),
                        move || {
                            if let Some(bitmap) = bmp_inner.clone() {
                                Canvas(Modifier::empty().fill_max_size(), move |scope| {
                                    let size = scope.size();
                                    let src = crop_src_rect(
                                        bitmap.width() as f32,
                                        bitmap.height() as f32,
                                        size.width,
                                        size.height,
                                    );
                                    let dst = Rect::from_origin_size(Point::ZERO, size);
                                    scope.draw_image_src(bitmap.clone(), src, dst, 1.0, None);
                                });
                            } else {
                                let hint = match &cam_inner {
                                    CameraState::Starting => "Starting camera…",
                                    CameraState::Running { .. } => {
                                        "Aim at a Telegram login QR code…"
                                    }
                                    CameraState::Failed(_) => {
                                        "Camera unavailable — paste tg://login?token=… below"
                                    }
                                    CameraState::Idle | CameraState::Stopped => {
                                        "Waiting for camera frames — or paste link below"
                                    }
                                };
                                Text(
                                    hint,
                                    Modifier::empty().padding(16.0),
                                    text_style(12.0, FontWeight::MEDIUM, Color::WHITE),
                                );
                            }
                            let reticle_color = palette.accent;
                            Canvas(Modifier::empty().fill_max_size(), move |scope| {
                                let sz = scope.size();
                                let side = sz.width.min(sz.height) * 0.62;
                                let left = (sz.width - side) * 0.5;
                                let top = (sz.height - side) * 0.5;
                                let right = left + side;
                                let bottom = top + side;
                                let arm = 18.0f32.min(side * 0.25);
                                let stroke = Stroke::new(2.5);
                                let brush = Brush::solid(reticle_color);
                                for (x0, y0, dx, dy) in [
                                    (left, top, arm, arm),
                                    (right, top, -arm, arm),
                                    (left, bottom, arm, -arm),
                                    (right, bottom, -arm, -arm),
                                ] {
                                    scope.draw_line(
                                        brush.clone(),
                                        Point::new(x0, y0),
                                        Point::new(x0 + dx, y0),
                                        stroke,
                                    );
                                    scope.draw_line(
                                        brush.clone(),
                                        Point::new(x0, y0),
                                        Point::new(x0, y0 + dy),
                                        stroke,
                                    );
                                }
                            });
                        },
                    );

                    if let Some(err) = err_card.clone() {
                        Text(
                            err,
                            Modifier::empty().test_tag("qr-scanner-error"),
                            text_style(12.0, FontWeight::MEDIUM, palette.danger_red),
                        );
                    }

                    if let Some(uri) = detected_card.clone() {
                        let c_confirm = close_confirm.clone();
                        Column(
                            crate::glass::panel(
                                Modifier::empty()
                                    .fill_max_width()
                                    .test_tag("qr-scanner-detected-card"),
                                14.0,
                                palette.surface,
                            )
                            .padding(12.0),
                            ColumnSpec::new()
                                .vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                            move || {
                                Text(
                                    "Telegram login QR code detected",
                                    Modifier::empty(),
                                    text_style(13.0, FontWeight::BOLD, palette.accent_text),
                                );
                                Text(
                                    "Confirm only if you are signing in on a trusted device right now.",
                                    Modifier::empty(),
                                    text_style(11.5, FontWeight::NORMAL, palette.text_secondary),
                                );
                                let uri_ok = uri.clone();
                                let close_ok = c_confirm.clone();
                                Row(
                                    Modifier::empty().fill_max_width(),
                                    RowSpec::new()
                                        .horizontal_arrangement(LinearArrangement::SpacedBy(8.0)),
                                    move || {
                                        let u = uri_ok.clone();
                                        let c = close_ok.clone();
                                        PillButton(
                                            "Approve Device Login".to_owned(),
                                            palette.accent,
                                            palette.text_on_accent,
                                            Modifier::empty()
                                                .weight(1.0)
                                                .test_tag("qr-scanner-confirm-btn"),
                                            move || {
                                                vm.get().on_accept_login_token(u.clone());
                                                c.call();
                                            },
                                        );
                                        PillButton(
                                            "Scan Again".to_owned(),
                                            palette.surface_elevated,
                                            palette.text_primary,
                                            Modifier::empty().test_tag("qr-scanner-rescan-btn"),
                                            move || {
                                                detected_uri.set(None);
                                                scan_error.set(None);
                                            },
                                        );
                                    },
                                );
                            },
                        );
                    }

                    GlassHairline(palette, 0.0, 0.0);

                    let c_man = close_manual.clone();
                    Row(
                        Modifier::empty().fill_max_width(),
                        RowSpec::new()
                            .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                            .vertical_alignment(VerticalAlignment::CenterVertically),
                        move || {
                            Box(Modifier::empty().weight(1.0), BoxSpec::new(), move || {
                                StyledTextField(
                                    manual_field,
                                    InputFieldSpec::single_line("tg://login?token=…"),
                                    Modifier::empty()
                                        .fill_max_width()
                                        .test_tag("qr-scanner-manual-input"),
                                    palette,
                                );
                            });
                            let c = c_man.clone();
                            PillButtonEnabled(
                                "Approve".to_owned(),
                                palette.accent,
                                palette.text_on_accent,
                                manual_valid,
                                Modifier::empty().test_tag("qr-scanner-approve-btn"),
                                move || {
                                    let uri = manual_field.text();
                                    if parse_login_qr_token(&uri).is_some() {
                                        vm.get().on_accept_login_token(uri);
                                        manual_field.set_text("");
                                        c.call();
                                    }
                                },
                            );
                        },
                    );
                },
            );
        },
    );
}
