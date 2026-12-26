// Secret Chat E2E verification modal with 12×12 identicon, fingerprint, PFS rotation, and TTL.

use std::rc::Rc;

use crangram_client::model::SecretChatInfo;
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, HorizontalAlignment,
        LinearArrangement, Modifier, Point, Rect, RoundedCornerShape, Row, RowSpec, ScrollState,
        Size, Text, TextWithOptions, VerticalAlignment, composable, remember,
    },
    text::FontWeight,
    widgets::{Dialog, DialogSpec},
};
use cranpose_coroflow::{Handle, StateFlowCollect, viewModel};

use crate::{
    data::AppServices,
    icons::{IconButtonSpec, IconKind, VectorIcon, VectorIconButton},
    presentation::SecretSheetViewModel,
    theme::{CrangramPalette, identicon_shade, mono_style, text_style},
    widgets::{
        Callback, ConfirmActionRow, PillButton, format_fingerprint_blocks, format_ttl,
        single_line_options,
    },
};

const TTL_PRESETS: [i32; 7] = [0, 5, 30, 60, 3600, 86_400, 604_800];

#[composable]
pub(crate) fn SecretChatSheet(
    services: Handle<AppServices>,
    palette: CrangramPalette,
    on_dismiss: Callback,
) {
    let vm = viewModel((), move |scope| {
        SecretSheetViewModel::new(scope, services.get().telegram.clone())
    });
    let Some(info) = vm.get().info().collectAsStateWithLifecycle().get() else {
        return;
    };
    let copied = vm.get().copied().collectAsStateWithLifecycle().get();
    let confirm_discard = vm
        .get()
        .confirm_discard()
        .collectAsStateWithLifecycle()
        .get();
    let scroll = remember(|| ScrollState::new(0.0)).with(|s| *s);

    let dismiss_outer = on_dismiss.clone();
    Dialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_outer.call(),
        move || {
            let info_inner = info.clone();
            let close = on_dismiss.clone();
            Column(
                Modifier::empty()
                    .width_in(300.0, 420.0)
                    .height_in(0.0, 680.0)
                    .vertical_scroll(scroll, false)
                    .background(palette.sidebar_bg)
                    .rounded_corners(18.0)
                    .border(
                        1.0,
                        Brush::solid(palette.divider),
                        RoundedCornerShape::uniform(18.0),
                    )
                    .padding_symmetric(18.0, 14.0),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(8.0))
                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                move || {
                    SecretSheetHeader(info_inner.peer_name.clone(), palette, close.clone());
                    match info_inner.identicon {
                        Some(grid) => IdenticonCanvas(grid, 140.0, palette),
                        None => {
                            Box(
                                Modifier::empty()
                                    .size_points(140.0, 140.0)
                                    .background(palette.surface)
                                    .rounded_corners(12.0)
                                    .border(
                                        1.0,
                                        Brush::solid(palette.divider),
                                        RoundedCornerShape::uniform(12.0),
                                    ),
                                BoxSpec::new().content_alignment(Alignment::CENTER),
                                move || {
                                    Text(
                                        "Awaiting DH key…",
                                        Modifier::empty(),
                                        text_style(13.0, FontWeight::MEDIUM, palette.text_muted),
                                    );
                                },
                            );
                        }
                    }
                    FingerprintBlock(info_inner.hex_fingerprint.clone(), copied, palette, vm);
                    SecretMetaCard(info_inner.clone(), palette, vm);
                    TtlChipsSection(info_inner.chat_id, info_inner.ttl_seconds, palette, vm);
                    if confirm_discard {
                        let close_discard = close.clone();
                        let chat_id = info_inner.chat_id;
                        ConfirmActionRow(
                            "Permanently discard and zeroize keys?",
                            "Confirm Discard",
                            palette,
                            move || {
                                vm.get().on_confirm_discard(chat_id);
                                close_discard.call();
                            },
                            move || vm.get().on_cancel_discard(),
                        );
                    } else {
                        PillButton(
                            "Discard Secret Chat".to_string(),
                            palette.danger_red,
                            palette.text_on_accent,
                            Modifier::empty().fill_max_width(),
                            move || vm.get().on_request_discard(),
                        );
                    }
                },
            );
        },
    );
}

#[composable]
fn SecretSheetHeader(peer_name: String, palette: CrangramPalette, on_close: Callback) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new()
            .horizontal_arrangement(LinearArrangement::SpaceBetween)
            .vertical_alignment(VerticalAlignment::CenterVertically),
        move || {
            let title_row = peer_name.clone();
            Row(
                Modifier::empty().weight(1.0),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(7.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Shield, palette.secret_text, 18.0);
                    Text(
                        format!("Encryption Key · {title_row}"),
                        Modifier::empty().weight(1.0),
                        text_style(15.5, FontWeight::BOLD, palette.text_primary),
                    );
                },
            );
            let close = on_close.clone();
            VectorIconButton(
                IconKind::Close,
                IconButtonSpec::round(palette.surface, palette.text_secondary, 34.0),
                move || close.call(),
            );
        },
    );
}

#[composable]
fn IdenticonCanvas(grid: [[u8; 12]; 12], side_dp: f32, palette: CrangramPalette) {
    Box(
        Modifier::empty()
            .size_points(side_dp, side_dp)
            .rounded_corners(12.0)
            .border(
                1.5,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(12.0),
            )
            .clip_to_bounds(),
        BoxSpec::new(),
        move || {
            Canvas(
                Modifier::empty().size_points(side_dp, side_dp),
                move |scope| {
                    let size = scope.size();
                    let cell_w = size.width / 12.0;
                    let cell_h = size.height / 12.0;
                    for (y, row) in grid.iter().enumerate() {
                        for (x, &level) in row.iter().enumerate() {
                            let rect = Rect::from_origin_size(
                                Point {
                                    x: x as f32 * cell_w,
                                    y: y as f32 * cell_h,
                                },
                                Size {
                                    width: cell_w + 0.25,
                                    height: cell_h + 0.25,
                                },
                            );
                            scope.draw_rect_at(rect, Brush::solid(identicon_shade(level)));
                        }
                    }
                },
            );
        },
    );
}

#[composable]
fn FingerprintBlock(
    fingerprint: String,
    copied: bool,
    palette: CrangramPalette,
    vm: Handle<SecretSheetViewModel>,
) {
    let grouped = format_fingerprint_blocks(&fingerprint);
    let fp_copy = grouped.clone();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.code_bg)
            .rounded_corners(10.0)
            .border(
                1.0,
                Brush::solid(palette.divider),
                RoundedCornerShape::uniform(10.0),
            )
            .padding_symmetric(12.0, 8.0),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(6.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            Text(
                grouped.clone(),
                Modifier::empty(),
                mono_style(11.5, palette.text_primary),
            );
            let fp = fp_copy.clone();
            CompactButton(
                if copied {
                    "Copied Fingerprint".to_string()
                } else {
                    "Copy Fingerprint".to_string()
                },
                if copied {
                    palette.secret_soft
                } else {
                    palette.surface_elevated
                },
                if copied {
                    palette.secret_text
                } else {
                    palette.accent_text
                },
                move || {
                    clipboard_write_text(&fp);
                    vm.get().on_mark_copied();
                },
            );
        },
    );
}

#[composable]
fn CompactButton(label: String, bg: Color, fg: Color, on_click: impl Fn() + 'static) {
    let click = Rc::new(on_click);
    Box(
        Modifier::empty()
            .height_in(32.0, f32::INFINITY)
            .background(bg)
            .rounded_corners(9.0)
            .clickable(move |_: Point| click())
            .padding_symmetric(12.0, 6.0),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            TextWithOptions(
                label.clone(),
                Modifier::empty(),
                text_style(12.5, FontWeight::SEMI_BOLD, fg),
                single_line_options(),
            );
        },
    );
}

#[composable]
fn SecretMetaCard(
    info: SecretChatInfo,
    palette: CrangramPalette,
    vm: Handle<SecretSheetViewModel>,
) {
    let chat_id = info.chat_id;
    let rekey_ratio = (info.messages_since_rekey as f32 / 100.0).clamp(0.0, 1.0);
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding_symmetric(12.0, 9.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            let state_label = info.state_label.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpaceBetween),
                move || {
                    Text(
                        "State",
                        Modifier::empty(),
                        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                    Text(
                        state_label.clone(),
                        Modifier::empty(),
                        text_style(
                            12.5,
                            FontWeight::SEMI_BOLD,
                            if info.is_active {
                                palette.secret_text
                            } else {
                                palette.warning_amber
                            },
                        ),
                    );
                },
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpaceBetween),
                move || {
                    Text(
                        "Protocol Layer",
                        Modifier::empty(),
                        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                    Text(
                        format!("{} / peer {}", info.layer, info.peer_layer),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::NORMAL, palette.text_primary),
                    );
                },
            );
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        format!("PFS Rekey ({} / 100)", info.messages_since_rekey),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                    CompactButton(
                        "Rotate Key Now".to_string(),
                        palette.secret_soft,
                        palette.secret_text,
                        move || vm.get().on_rotate_key(chat_id),
                    );
                },
            );
            ProgressBar(rekey_ratio, palette.secret_green, palette.divider);
        },
    );
}

#[composable]
fn ProgressBar(ratio: f32, fill: Color, track: Color) {
    Canvas(
        Modifier::empty().fill_max_width().height(6.0),
        move |scope| {
            let size = scope.size();
            let radii = cranpose::prelude::CornerRadii::uniform(size.height * 0.5);
            scope.draw_round_rect(Brush::solid(track), radii);
            let w = (size.width * ratio.clamp(0.0, 1.0)).max(0.0);
            if w > 0.0 {
                scope.draw_round_rect_at(
                    Rect::from_origin_size(
                        Point { x: 0.0, y: 0.0 },
                        Size {
                            width: w,
                            height: size.height,
                        },
                    ),
                    Brush::solid(fill),
                    radii,
                );
            }
        },
    );
}

#[composable]
fn TtlChipsSection(
    chat_id: i32,
    active_ttl: i32,
    palette: CrangramPalette,
    vm: Handle<SecretSheetViewModel>,
) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Row(
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    VectorIcon(IconKind::Flame, palette.warning_amber, 14.0);
                    Text(
                        format!("Self-destruct timer: {}", format_ttl(active_ttl)),
                        Modifier::empty(),
                        text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
                    );
                },
            );
            TtlChipRow(chat_id, active_ttl, &TTL_PRESETS, palette, vm);
        },
    );
}

#[composable]
fn TtlChipRow(
    chat_id: i32,
    active_ttl: i32,
    presets: &'static [i32],
    palette: CrangramPalette,
    vm: Handle<SecretSheetViewModel>,
) {
    Row(
        Modifier::empty().fill_max_width(),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            for &secs in presets {
                let selected = active_ttl == secs;
                Box(
                    Modifier::empty()
                        .weight(1.0)
                        .height_in(34.0, f32::INFINITY)
                        .background(if selected {
                            palette.accent
                        } else {
                            palette.surface
                        })
                        .rounded_corners(9.0)
                        .clickable(move |_: Point| {
                            vm.get().on_set_ttl(chat_id, secs);
                        })
                        .padding_symmetric(2.0, 6.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            format_ttl(secs),
                            Modifier::empty(),
                            text_style(
                                11.5,
                                FontWeight::SEMI_BOLD,
                                if selected {
                                    palette.text_on_accent
                                } else {
                                    palette.text_primary
                                },
                            ),
                        );
                    },
                );
            }
        },
    );
}
