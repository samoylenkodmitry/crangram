// Secret Chat E2E verification modal with 12×12 identicon, fingerprint, PFS rotation, and TTL.

use crangram_client::model::{ClientCommand, SecretChatInfo};
use cranpose::{
    clipboard_session::clipboard_write_text,
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Column, ColumnSpec, HorizontalAlignment,
        LinearArrangement, Modifier, Point, Rect, RoundedCornerShape, Row, RowSpec, Size, Text,
        VerticalAlignment, composable, mutableStateOf, remember,
    },
    text::FontWeight,
    widgets::{Dialog, DialogSpec},
};

use crate::{
    theme::{CrangramPalette, identicon_shade, mono_style, text_style},
    widgets::{Callback, Dispatch, IconChip, PillButton, format_ttl},
};

const TTL_PRESETS: [i32; 7] = [0, 5, 30, 60, 3600, 86_400, 604_800];

#[composable]
pub(crate) fn SecretChatSheet(
    info: SecretChatInfo,
    palette: CrangramPalette,
    on_dismiss: Callback,
    dispatch: Dispatch,
) {
    let copied = remember(|| mutableStateOf(false)).with(|s| *s);
    let dismiss_outer = on_dismiss.clone();
    Dialog(
        DialogSpec::default().with_alignment(Alignment::CENTER),
        move |_| dismiss_outer.call(),
        move || {
            let info_inner = info.clone();
            let d = dispatch.clone();
            let close = on_dismiss.clone();
            Column(
                Modifier::empty()
                    .width_in(300.0, 420.0)
                    .background(palette.sidebar_bg)
                    .rounded_corners(18.0)
                    .border(
                        1.0,
                        Brush::solid(palette.divider),
                        RoundedCornerShape::uniform(18.0),
                    )
                    .padding(20.0),
                ColumnSpec::new()
                    .vertical_arrangement(LinearArrangement::SpacedBy(12.0))
                    .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
                move || {
                    SecretSheetHeader(info_inner.peer_name.clone(), palette, close.clone());
                    match info_inner.identicon {
                        Some(grid) => {
                            IdenticonCanvas(grid, 168.0);
                        }
                        None => {
                            Box(
                                Modifier::empty()
                                    .size_points(168.0, 168.0)
                                    .background(palette.surface)
                                    .rounded_corners(12.0),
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
                    FingerprintBlock(info_inner.hex_fingerprint.clone(), copied, palette);
                    SecretMetaCard(info_inner.clone(), palette, d.clone());
                    TtlChipsSection(
                        info_inner.chat_id,
                        info_inner.ttl_seconds,
                        palette,
                        d.clone(),
                    );
                    let d_discard = d.clone();
                    let close_discard = close.clone();
                    let chat_id = info_inner.chat_id;
                    PillButton(
                        "Discard Secret Chat".to_string(),
                        palette.danger_red,
                        palette.text_on_accent,
                        Modifier::empty().fill_max_width(),
                        move || {
                            d_discard.send(ClientCommand::DiscardSecretChat { chat_id });
                            close_discard.call();
                        },
                    );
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
                Modifier::empty(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(6.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "🛡",
                        Modifier::empty(),
                        text_style(18.0, FontWeight::NORMAL, palette.secret_green),
                    );
                    Text(
                        format!("Encryption Key · {title_row}"),
                        Modifier::empty(),
                        text_style(15.5, FontWeight::BOLD, palette.text_primary),
                    );
                },
            );
            let close = on_close.clone();
            IconChip(
                "×".to_string(),
                palette.surface,
                palette.text_secondary,
                30.0,
                move || close.call(),
            );
        },
    );
}

#[composable]
fn IdenticonCanvas(grid: [[u8; 12]; 12], side_dp: f32) {
    Box(
        Modifier::empty()
            .size_points(side_dp, side_dp)
            .rounded_corners(12.0)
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
    copied: cranpose::MutableState<bool>,
    palette: CrangramPalette,
) {
    let fp_copy = fingerprint.clone();
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.code_bg)
            .rounded_corners(10.0)
            .padding(10.0),
        ColumnSpec::new()
            .vertical_arrangement(LinearArrangement::SpacedBy(6.0))
            .horizontal_alignment(HorizontalAlignment::CenterHorizontally),
        move || {
            Text(
                fingerprint.clone(),
                Modifier::empty(),
                mono_style(11.5, palette.text_primary),
            );
            let fp = fp_copy.clone();
            PillButton(
                if copied.get() {
                    "Copied Fingerprint".to_string()
                } else {
                    "Copy Fingerprint".to_string()
                },
                palette.surface_elevated,
                palette.accent,
                Modifier::empty(),
                move || {
                    clipboard_write_text(&fp);
                    copied.set(true);
                },
            );
        },
    );
}

#[composable]
fn SecretMetaCard(info: SecretChatInfo, palette: CrangramPalette, dispatch: Dispatch) {
    let chat_id = info.chat_id;
    let rekey_ratio = (info.messages_since_rekey as f32 / 100.0).clamp(0.0, 1.0);
    Column(
        Modifier::empty()
            .fill_max_width()
            .background(palette.surface)
            .rounded_corners(12.0)
            .padding(12.0),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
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
                                palette.secret_green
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
            let d_rekey = dispatch.clone();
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
                    let d = d_rekey.clone();
                    PillButton(
                        "Rotate Key Now".to_string(),
                        palette.secret_soft,
                        palette.secret_green,
                        Modifier::empty(),
                        move || d.send(ClientCommand::RekeySecretChat { chat_id }),
                    );
                },
            );
            ProgressBar(rekey_ratio, palette.secret_green, palette.divider);
        },
    );
}

#[composable]
fn ProgressBar(ratio: f32, fill: cranpose::prelude::Color, track: cranpose::prelude::Color) {
    Canvas(
        Modifier::empty().fill_max_width().height(5.0),
        move |scope| {
            let size = scope.size();
            scope.draw_rect(Brush::solid(track));
            let w = (size.width * ratio.clamp(0.0, 1.0)).max(0.0);
            if w > 0.0 {
                scope.draw_rect_at(
                    Rect::from_origin_size(
                        Point { x: 0.0, y: 0.0 },
                        Size {
                            width: w,
                            height: size.height,
                        },
                    ),
                    Brush::solid(fill),
                );
            }
        },
    );
}

#[composable]
fn TtlChipsSection(chat_id: i32, active_ttl: i32, palette: CrangramPalette, dispatch: Dispatch) {
    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(6.0)),
        move || {
            Text(
                format!("Self-destruct timer: {}", format_ttl(active_ttl)),
                Modifier::empty(),
                text_style(12.5, FontWeight::MEDIUM, palette.text_secondary),
            );
            let d_row = dispatch.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
                move || {
                    for secs in TTL_PRESETS {
                        let selected = active_ttl == secs;
                        let d = d_row.clone();
                        Box(
                            Modifier::empty()
                                .weight(1.0)
                                .background(if selected {
                                    palette.accent
                                } else {
                                    palette.surface
                                })
                                .rounded_corners(8.0)
                                .clickable(move |_: Point| {
                                    d.send(ClientCommand::SetSecretTtl {
                                        chat_id,
                                        ttl_seconds: secs,
                                    });
                                })
                                .padding_symmetric(2.0, 6.0),
                            BoxSpec::new().content_alignment(Alignment::CENTER),
                            move || {
                                Text(
                                    format_ttl(secs),
                                    Modifier::empty(),
                                    text_style(
                                        11.0,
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
        },
    );
}
