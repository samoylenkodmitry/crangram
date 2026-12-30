// Animated interactive Telegram dice roll settling (`README.md:494`) and reaction burst
// animations (`README.md:487`) built on Cranpose Canvas and frame-clock animations.

use core::f32::consts::TAU;

use crangram_client::decode_dice_outcome;
use cranpose::{
    prelude::{
        Alignment, Box, BoxSpec, Brush, Canvas, Color, Column, ColumnSpec, CornerRadii, DrawScope,
        GraphicsLayer, LinearArrangement, Modifier, Point, Rect, RoundedCornerShape, Row, RowSpec,
        Size, Stroke, Text, TextWithOptions, VerticalAlignment, composable, key,
        rememberMutableStateOf,
    },
    text::FontWeight,
};
use cranpose_animation::{Easing, animate_float_as_state_with_initial, tween};
use cranpose_coroflow::Handle;

use crate::{
    effects_dice_emoji_ui::DiceBubbleData,
    motion::is_motion_reduced,
    presentation::ChatViewModel,
    theme::{CrangramPalette, text_style},
    widgets::{PillButton, single_line_options},
};

const SLOT_SYMBOLS: [&str; 4] = ["BAR", "🍇", "🍋", "7"];
const SLOT_LOCK_TIMES: [f32; 3] = [0.50, 0.74, 0.94];
const SETTLE_THRESHOLD: f32 = 0.96;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiceCelebration {
    Plain,
    Win,
}

#[derive(Clone, PartialEq)]
struct DiceSceneSpec {
    emoticon: String,
    value: i32,
    progress: f32,
    celebration: DiceCelebration,
}

#[derive(Clone, Copy)]
struct CanvasSquare {
    ox: f32,
    oy: f32,
    side: f32,
}

#[composable]
pub(crate) fn AnimatedDiceBubbleCard(
    data: DiceBubbleData,
    palette: CrangramPalette,
    vm: Handle<ChatViewModel>,
) {
    let outcome = decode_dice_outcome(&data.emoticon, data.value);
    let chat = data.chat;
    let message_id = data.message_id;
    let emoticon = outcome.emoticon.clone();
    let final_label = outcome.label.clone();
    let is_win = outcome.is_win;
    let slot_reels = outcome.slot_reels;
    let server_value = data.value;

    let replay_epoch = rememberMutableStateOf(|| 0u32);
    let epoch = replay_epoch.get();
    let reduced = is_motion_reduced();
    let duration_ms = if reduced || server_value <= 0 {
        0
    } else if emoticon == "🎰" {
        1_100
    } else {
        860
    };
    let progress = key((message_id, server_value, epoch), || {
        let start = if reduced && server_value > 0 {
            1.0
        } else {
            0.0
        };
        let target = if server_value > 0 { 1.0 } else { 0.35 };
        animate_float_as_state_with_initial(
            start,
            target,
            tween(duration_ms, Easing::FastOutSlowInEasing),
            "dice-roll-settle",
        )
        .get()
    });

    let settled = server_value > 0 && progress >= SETTLE_THRESHOLD;
    let display_label = if settled {
        final_label
    } else if emoticon == "🎰" {
        "Spinning…".to_owned()
    } else {
        "Rolling…".to_owned()
    };

    let card_bg = if settled && is_win {
        palette.accent_soft
    } else if data.outgoing {
        palette.bubble_out_reply_bg
    } else {
        palette.surface.with_alpha(0.55)
    };
    let border_color = if settled && is_win {
        palette.accent.with_alpha(0.65)
    } else {
        palette.divider.with_alpha(0.45)
    };
    let status_tag = if settled {
        format!("dice-settled-{message_id}")
    } else {
        format!("dice-rolling-{message_id}")
    };

    Column(
        Modifier::empty()
            .fill_max_width()
            .rounded_corners(14.0)
            .background(card_bg)
            .border(
                1.0,
                Brush::solid(border_color),
                RoundedCornerShape::uniform(14.0),
            )
            .padding_symmetric(12.0, 10.0)
            .test_tag(format!("dice-card-{message_id}")),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let emoji_row = emoticon.clone();
            let label_row = display_label.clone();
            let status_tag_row = status_tag.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpacedBy(10.0))
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    let emoji_visual = emoji_row.clone();
                    let label_col = label_row.clone();
                    let status_tag_col = status_tag_row.clone();
                    DiceVisualBox(
                        message_id,
                        DiceSceneSpec {
                            emoticon: emoji_visual,
                            value: server_value,
                            progress,
                            celebration: if settled && is_win {
                                DiceCelebration::Win
                            } else {
                                DiceCelebration::Plain
                            },
                        },
                        palette,
                        move || {
                            if server_value > 0 {
                                replay_epoch.set(replay_epoch.get_non_reactive().wrapping_add(1));
                            }
                        },
                    );
                    Column(
                        Modifier::empty().weight(1.0),
                        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(3.0)),
                        move || {
                            TextWithOptions(
                                label_col.clone(),
                                Modifier::empty().test_tag(status_tag_col.clone()),
                                text_style(
                                    14.5,
                                    FontWeight::BOLD,
                                    if settled && is_win {
                                        palette.accent_text
                                    } else {
                                        palette.text_primary
                                    },
                                ),
                                single_line_options(),
                            );
                            if let Some(reels) = slot_reels {
                                AnimatedSlotReels(message_id, reels, progress, palette);
                            }
                        },
                    );
                },
            );

            if !chat.is_secret() {
                let reroll_emoji = emoticon.clone();
                PillButton(
                    "Roll again".to_owned(),
                    palette.surface_elevated,
                    palette.accent_text,
                    Modifier::empty().test_tag(format!("dice-reroll-{message_id}")),
                    move || {
                        vm.get().on_send_dice(chat, reroll_emoji.clone(), None);
                    },
                );
            }
        },
    );
}

#[composable]
fn DiceVisualBox(
    message_id: i64,
    scene: DiceSceneSpec,
    palette: CrangramPalette,
    on_replay: impl Fn() + 'static,
) {
    let progress = scene.progress;
    let bounce = if progress >= SETTLE_THRESHOLD {
        1.0 + 0.08 * ((1.0 - progress) / (1.0 - SETTLE_THRESHOLD)).clamp(0.0, 1.0)
    } else {
        0.92 + 0.10 * (progress * TAU * 3.0).sin().abs()
    };
    let scene_canvas = scene.clone();
    Box(
        Modifier::empty()
            .size_points(52.0, 52.0)
            .rounded_corners(13.0)
            .background(palette.surface_elevated)
            .test_tag(format!("dice-visual-{message_id}"))
            .content_description("Replay dice roll animation")
            .clickable(move |_: Point| on_replay())
            .graphics_layer(move || GraphicsLayer {
                scale_x: bounce,
                scale_y: bounce,
                ..Default::default()
            }),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let draw_spec = scene_canvas.clone();
            Canvas(Modifier::empty().fill_max_size(), move |scope| {
                let sz = scope.size();
                draw_dice_scene(scope, sz, &draw_spec, palette);
            });
            if !matches!(
                scene.emoticon.as_str(),
                "🎲" | "🎯" | "🏀" | "⚽" | "🎳" | "🎰"
            ) {
                Text(
                    scene.emoticon.clone(),
                    Modifier::empty(),
                    text_style(24.0, FontWeight::BOLD, palette.text_primary),
                );
            }
        },
    );
}

#[composable]
fn AnimatedSlotReels(
    message_id: i64,
    final_reels: [&'static str; 3],
    progress: f32,
    palette: CrangramPalette,
) {
    Row(
        Modifier::empty().test_tag(format!("dice-slots-{message_id}")),
        RowSpec::new().horizontal_arrangement(LinearArrangement::SpacedBy(4.0)),
        move || {
            for idx in 0..3 {
                let locked = progress >= SLOT_LOCK_TIMES[idx];
                let symbol = if locked {
                    final_reels[idx]
                } else {
                    let spin_step = ((progress * 18.0) as usize + idx * 2) % SLOT_SYMBOLS.len();
                    SLOT_SYMBOLS[spin_step]
                };
                let bg = if locked {
                    palette.surface_elevated
                } else {
                    palette.surface.with_alpha(0.75)
                };
                Box(
                    Modifier::empty()
                        .rounded_corners(6.0)
                        .background(bg)
                        .padding_symmetric(6.0, 2.0),
                    BoxSpec::new().content_alignment(Alignment::CENTER),
                    move || {
                        Text(
                            symbol,
                            Modifier::empty(),
                            text_style(12.0, FontWeight::BOLD, palette.text_primary),
                        );
                    },
                );
            }
        },
    );
}

#[composable]
pub(crate) fn AnimatedReactionBurstBadge(message_id: i64, emoji: String, palette: CrangramPalette) {
    let reduced = is_motion_reduced();
    let progress = key((message_id, emoji.clone()), || {
        animate_float_as_state_with_initial(
            if reduced { 1.0 } else { 0.0 },
            1.0,
            tween(if reduced { 0 } else { 880 }, Easing::FastOutSlowInEasing),
            "reaction-burst",
        )
        .get()
    });
    let settled = reduced || progress >= SETTLE_THRESHOLD;
    let pop_scale = if reduced {
        1.0
    } else if progress < 0.35 {
        0.55 + (progress / 0.35) * 0.65
    } else {
        1.20 - ((progress - 0.35) / 0.65) * 0.20
    };
    let lift_y = if reduced { -4.0 } else { -10.0 * progress };
    let alpha = if reduced {
        1.0
    } else if progress > 0.78 {
        ((1.0 - progress) / 0.22).clamp(0.15, 1.0)
    } else {
        1.0
    };
    let phase_tag = if settled {
        format!("reaction-burst-settled-{message_id}")
    } else {
        format!("reaction-burst-animating-{message_id}")
    };

    Box(
        Modifier::empty()
            .size_points(52.0, 36.0)
            .test_tag(format!("reaction-burst-{message_id}"))
            .graphics_layer(move || GraphicsLayer {
                scale_x: pop_scale,
                scale_y: pop_scale,
                translation_y: lift_y,
                alpha,
                ..Default::default()
            }),
        BoxSpec::new().content_alignment(Alignment::CENTER),
        move || {
            let accent = palette.accent;
            let accent_text = palette.accent_text;
            let phase_inner = phase_tag.clone();
            Canvas(Modifier::empty().fill_max_size(), move |scope| {
                let sz = scope.size();
                let center = Point::new(sz.width * 0.5, sz.height * 0.5);
                let ring_r = 8.0 + progress * 16.0;
                let ring_alpha = (1.0 - progress).clamp(0.0, 1.0) * 0.75;
                if ring_alpha > 0.02 {
                    scope.draw_circle_stroked(
                        Brush::solid(accent.with_alpha(ring_alpha)),
                        center,
                        ring_r,
                        Stroke::new(2.0),
                    );
                }
                let ray_alpha = (1.0 - (progress - 0.15).max(0.0) / 0.85).clamp(0.0, 1.0);
                if ray_alpha > 0.02 {
                    let dot_brush = Brush::solid(accent_text.with_alpha(ray_alpha));
                    let dist = 10.0 + progress * 15.0;
                    for idx in 0..8 {
                        let angle = (idx as f32) * (TAU / 8.0);
                        let p = Point::new(
                            center.x + angle.cos() * dist,
                            center.y + angle.sin() * dist * 0.75,
                        );
                        scope.draw_circle(dot_brush.clone(), p, 2.2 * (1.0 - 0.4 * progress));
                    }
                }
            });
            let emoji_inner = emoji.clone();
            Box(
                Modifier::empty()
                    .rounded_corners(12.0)
                    .background(palette.accent)
                    .padding_symmetric(8.0, 2.0)
                    .test_tag(phase_inner),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        emoji_inner.clone(),
                        Modifier::empty(),
                        text_style(13.0, FontWeight::BOLD, palette.text_on_accent),
                    );
                },
            );
        },
    );
}

fn draw_dice_scene(
    scope: &mut dyn DrawScope,
    sz: Size,
    scene: &DiceSceneSpec,
    palette: CrangramPalette,
) {
    let side = sz.width.min(sz.height);
    let sq = CanvasSquare {
        ox: (sz.width - side) * 0.5,
        oy: (sz.height - side) * 0.5,
        side,
    };
    match scene.emoticon.as_str() {
        "🎲" => draw_die(scope, sq, scene, palette),
        "🎯" => draw_dartboard(scope, sq, scene, palette),
        "🏀" => draw_basketball(scope, sq, scene, palette),
        "⚽" => draw_football(scope, sq, scene, palette),
        "🎳" => draw_bowling(scope, sq, scene, palette),
        "🎰" => draw_slot_badge(scope, sq, scene.progress, palette),
        _ => {}
    }
    if scene.celebration == DiceCelebration::Win {
        let center = Point::new(sq.ox + sq.side * 0.5, sq.oy + sq.side * 0.5);
        let brush = Brush::solid(palette.accent.with_alpha(0.75));
        for idx in 0..6 {
            let a = (idx as f32) * (TAU / 6.0) + 0.3;
            let p1 = Point::new(
                center.x + a.cos() * sq.side * 0.39,
                center.y + a.sin() * sq.side * 0.39,
            );
            let p2 = Point::new(
                center.x + a.cos() * sq.side * 0.47,
                center.y + a.sin() * sq.side * 0.47,
            );
            scope.draw_line(brush.clone(), p1, p2, Stroke::new(1.8));
        }
    }
}

fn draw_die(
    scope: &mut dyn DrawScope,
    sq: CanvasSquare,
    scene: &DiceSceneSpec,
    palette: CrangramPalette,
) {
    let (ox, oy, s) = (sq.ox, sq.oy, sq.side);
    let pad = s * 0.14;
    let face_rect = Rect::from_origin_size(
        Point::new(ox + pad, oy + pad),
        Size::new(s - pad * 2.0, s - pad * 2.0),
    );
    scope.draw_round_rect_at(
        face_rect,
        Brush::solid(palette.accent_soft),
        CornerRadii::uniform(s * 0.16),
    );
    scope.draw_round_rect_at_stroked(
        face_rect,
        Brush::solid(palette.accent),
        CornerRadii::uniform(s * 0.16),
        Stroke::new(1.8),
    );
    let shown_face = if scene.value > 0 && scene.progress >= SETTLE_THRESHOLD {
        scene.value.clamp(1, 6)
    } else {
        (((scene.progress * 14.0) as i32) % 6) + 1
    };
    let pips: &[(f32, f32)] = match shown_face {
        1 => &[(0.50, 0.50)],
        2 => &[(0.33, 0.33), (0.67, 0.67)],
        3 => &[(0.32, 0.32), (0.50, 0.50), (0.68, 0.68)],
        4 => &[(0.33, 0.33), (0.67, 0.33), (0.33, 0.67), (0.67, 0.67)],
        5 => &[
            (0.32, 0.32),
            (0.68, 0.32),
            (0.50, 0.50),
            (0.32, 0.68),
            (0.68, 0.68),
        ],
        _ => &[
            (0.33, 0.30),
            (0.67, 0.30),
            (0.33, 0.50),
            (0.67, 0.50),
            (0.33, 0.70),
            (0.67, 0.70),
        ],
    };
    let pip_brush = Brush::solid(palette.accent_text);
    for &(px, py) in pips {
        scope.draw_circle(
            pip_brush.clone(),
            Point::new(ox + s * px, oy + s * py),
            s * 0.062,
        );
    }
}

fn draw_dartboard(
    scope: &mut dyn DrawScope,
    sq: CanvasSquare,
    scene: &DiceSceneSpec,
    palette: CrangramPalette,
) {
    let (ox, oy, s) = (sq.ox, sq.oy, sq.side);
    let center = Point::new(ox + s * 0.5, oy + s * 0.5);
    scope.draw_circle_stroked(
        Brush::solid(palette.text_secondary),
        center,
        s * 0.38,
        Stroke::new(2.0),
    );
    scope.draw_circle_stroked(
        Brush::solid(palette.accent),
        center,
        s * 0.24,
        Stroke::new(2.0),
    );
    scope.draw_circle(Brush::solid(palette.danger_red), center, s * 0.10);

    let ring_dist = match scene.value {
        6 => 0.0,
        5 => s * 0.12,
        4 => s * 0.20,
        3 => s * 0.28,
        2 => s * 0.35,
        _ => s * 0.43,
    };
    let target = Point::new(center.x + ring_dist * 0.75, center.y - ring_dist * 0.5);
    let start = Point::new(ox + s * 0.12, oy + s * 0.88);
    let t = scene.progress.clamp(0.0, 1.0);
    let tip = Point::new(
        start.x + (target.x - start.x) * t,
        start.y + (target.y - start.y) * t,
    );
    let tail = Point::new(tip.x - s * 0.14, tip.y + s * 0.14);
    scope.draw_line(
        Brush::solid(palette.text_primary),
        tail,
        tip,
        Stroke::new(2.4),
    );
    scope.draw_circle(Brush::solid(palette.accent_text), tip, s * 0.055);
}

fn draw_basketball(
    scope: &mut dyn DrawScope,
    sq: CanvasSquare,
    scene: &DiceSceneSpec,
    palette: CrangramPalette,
) {
    let (ox, oy, s) = (sq.ox, sq.oy, sq.side);
    scope.draw_line(
        Brush::solid(palette.danger_red),
        Point::new(ox + s * 0.48, oy + s * 0.42),
        Point::new(ox + s * 0.82, oy + s * 0.42),
        Stroke::new(2.6),
    );
    let t = scene.progress.clamp(0.0, 1.0);
    let scored = scene.value >= 4;
    let bx = ox + s * (0.20 + t * if scored { 0.45 } else { 0.24 });
    let arc = (t * core::f32::consts::PI).sin() * 0.36;
    let by = oy
        + s * (0.72 - arc
            + if scored && t > 0.65 {
                (t - 0.65) * 0.38
            } else {
                0.0
            });
    scope.draw_circle(
        Brush::solid(Color::from_rgb_u8(0xE8, 0x7A, 0x24)),
        Point::new(bx, by),
        s * 0.13,
    );
}

fn draw_football(
    scope: &mut dyn DrawScope,
    sq: CanvasSquare,
    scene: &DiceSceneSpec,
    palette: CrangramPalette,
) {
    let (ox, oy, s) = (sq.ox, sq.oy, sq.side);
    scope.draw_round_rect_at_stroked(
        Rect::from_origin_size(
            Point::new(ox + s * 0.18, oy + s * 0.16),
            Size::new(s * 0.64, s * 0.34),
        ),
        Brush::solid(palette.text_secondary),
        CornerRadii::uniform(4.0),
        Stroke::new(2.0),
    );
    let t = scene.progress.clamp(0.0, 1.0);
    let goal = scene.value >= 3;
    let bx = ox + s * (0.50 + if goal { 0.12 * t } else { 0.36 * t });
    let by = oy + s * (0.80 - t * if goal { 0.46 } else { 0.58 });
    scope.draw_circle(
        Brush::solid(palette.text_primary),
        Point::new(bx, by),
        s * 0.12,
    );
    scope.draw_circle_stroked(
        Brush::solid(palette.accent),
        Point::new(bx, by),
        s * 0.12,
        Stroke::new(1.5),
    );
}

fn draw_bowling(
    scope: &mut dyn DrawScope,
    sq: CanvasSquare,
    scene: &DiceSceneSpec,
    palette: CrangramPalette,
) {
    let (ox, oy, s) = (sq.ox, sq.oy, sq.side);
    let knocked = if scene.progress > 0.65 {
        if scene.value <= 1 {
            0
        } else {
            scene.value.clamp(0, 6) as usize
        }
    } else {
        0
    };
    let pin_spots = [
        (0.50, 0.24),
        (0.38, 0.34),
        (0.62, 0.34),
        (0.28, 0.44),
        (0.50, 0.44),
        (0.72, 0.44),
    ];
    for (idx, &(px, py)) in pin_spots.iter().enumerate() {
        let down = idx < knocked;
        let alpha = if down { 0.25 } else { 1.0 };
        let dx = if down {
            (idx as f32 - 2.5) * s * 0.04
        } else {
            0.0
        };
        scope.draw_circle(
            Brush::solid(palette.text_primary.with_alpha(alpha)),
            Point::new(ox + s * px + dx, oy + s * py),
            s * 0.055,
        );
    }
    let t = scene.progress.clamp(0.0, 1.0);
    let lane_x = if scene.value == 1 {
        0.50 + t * 0.28
    } else {
        0.50
    };
    scope.draw_circle(
        Brush::solid(palette.accent),
        Point::new(ox + s * lane_x, oy + s * (0.84 - t * 0.42)),
        s * 0.12,
    );
}

fn draw_slot_badge(
    scope: &mut dyn DrawScope,
    sq: CanvasSquare,
    progress: f32,
    palette: CrangramPalette,
) {
    let (ox, oy, s) = (sq.ox, sq.oy, sq.side);
    scope.draw_round_rect_at_stroked(
        Rect::from_origin_size(
            Point::new(ox + s * 0.12, oy + s * 0.24),
            Size::new(s * 0.76, s * 0.52),
        ),
        Brush::solid(palette.accent),
        CornerRadii::uniform(6.0),
        Stroke::new(2.0),
    );
    let col_w = s * 0.18;
    for (col, &lock_at) in SLOT_LOCK_TIMES.iter().enumerate() {
        let x = ox + s * 0.19 + (col as f32) * (col_w + s * 0.04);
        let shift = if progress >= lock_at {
            0.0
        } else {
            ((progress * 10.0 + col as f32) % 1.0 - 0.5) * s * 0.12
        };
        scope.draw_round_rect_at(
            Rect::from_origin_size(
                Point::new(x, oy + s * 0.34 + shift),
                Size::new(col_w, s * 0.32),
            ),
            Brush::solid(palette.accent_soft),
            CornerRadii::uniform(3.0),
        );
    }
}
