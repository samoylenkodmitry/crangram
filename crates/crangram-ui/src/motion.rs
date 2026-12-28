// How controls answer a touch and how parts of the UI enter the screen.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use cranpose::{
    liquid::{Glass, GlassDynamics, LiquidModifierExt, LiquidMotion},
    prelude::*,
    text::FontWeight,
};
use cranpose_animation::{
    AnimationSpec, AnimationType, Easing, animate_float_as_state_with_initial, animateColorAsState,
    animateFloatAsState, tween,
};
use cranpose_ui_graphics::{TransformOrigin, accessibility::platform_accessibility_options};

use crate::{theme::text_style, widgets::format_compact_u32};

const OVERSHOOT: Easing = Easing::CubicBezier(0.34, 1.45, 0.64, 1.0);

/// The spring answer of one control to a finger or to a pointer that rests on it.
#[derive(Clone, Copy)]
pub(crate) struct Touch {
    source: MutableInteractionSource,
    press: State<f32>,
    hover: State<f32>,
}

#[composable]
pub(crate) fn rememberTouch() -> Touch {
    let source = rememberMutableInteractionSource();
    let pressed = source.collectIsPressedAsState().get();
    let hovered = source.collectIsHoveredAsState().get();
    let press = animateFloatAsState(
        if pressed { 1.0 } else { 0.0 },
        if pressed {
            LiquidMotion::snappy()
        } else {
            LiquidMotion::bouncy()
        },
        "press",
    );
    let hover = animateFloatAsState(
        if hovered { 1.0 } else { 0.0 },
        LiquidMotion::smooth(),
        "hover",
    );
    Touch {
        source,
        press,
        hover,
    }
}

impl Touch {
    /// Swells the control under the finger. It goes outside the glass, so the lens grows whole.
    pub(crate) fn lift(self, modifier: Modifier, growth: f32) -> Modifier {
        modifier.graphics_layer(move || {
            let scale = 1.0 + growth * (self.press.get() + 0.3 * self.hover.get());
            GraphicsLayer {
                scale_x: scale,
                scale_y: scale,
                ..Default::default()
            }
        })
    }

    /// Glass that turns brighter and richer under the finger. `centre` is where its glow sits.
    pub(crate) fn glass(
        self,
        modifier: Modifier,
        glass: Glass,
        centre: Option<(f32, f32)>,
    ) -> Modifier {
        modifier.glass_effect_with(glass, move || {
            let press = self.press.get().clamp(0.0, 1.0);
            let hover = self.hover.get().clamp(0.0, 1.0);
            let mut dynamics = GlassDynamics {
                highlight_boost: 0.35 * hover,
                saturation_boost: 0.18 * hover,
                ..Default::default()
            };
            if let Some(centre) = centre {
                dynamics = dynamics.touched_up(press, None, centre);
            } else {
                dynamics.highlight_boost += 0.8 * press;
                dynamics.saturation_boost += 0.4 * press;
            }
            dynamics
        })
    }

    /// Washes a row with light while a pointer rests on it or presses it.
    pub(crate) fn wash(self, modifier: Modifier, radius: f32, light: Color) -> Modifier {
        modifier.draw_behind(move |scope| {
            let strength = (0.45 * self.hover.get() + self.press.get()).clamp(0.0, 1.0);
            if strength > 0.004 {
                scope.draw_round_rect(
                    Brush::solid(Color(light.0, light.1, light.2, light.3 * strength)),
                    CornerRadii::uniform(radius),
                );
            }
        })
    }

    /// Clicks and reports the touch. The control shows its own press.
    pub(crate) fn clickable(
        self,
        modifier: Modifier,
        on_click: impl Fn(Point) + 'static,
    ) -> Modifier {
        modifier
            .press_interaction_source(self.source)
            .hoverable(self.source, true)
            .clickable_with_indication(Indication::NONE, on_click)
    }
}

/// How a part of the UI enters the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Entrance {
    /// A dialog in the middle of the window.
    Panel,
    /// A page that covers the window.
    Page,
    /// One of the pieces of a menu, in their order.
    Piece(u8),
    /// A badge, a reaction or a floating button.
    Pop,
    /// A row of a list on the first screen, in its order.
    Row(u8),
    /// A screen that opens over the last one.
    Forward,
    /// The screen under the one that closed.
    Back,
    SentMessage,
    ReceivedMessage,
}

impl Entrance {
    fn animation(self) -> AnimationType {
        match self {
            Self::Panel | Self::Page => LiquidMotion::snappy(),
            Self::Forward | Self::Back => LiquidMotion::smooth(),
            Self::Pop | Self::SentMessage | Self::ReceivedMessage => LiquidMotion::bouncy(),
            Self::Piece(order) => AnimationType::Tween(
                AnimationSpec::tween(300, OVERSHOOT).with_delay(u64::from(order) * 45),
            ),
            Self::Row(order) => AnimationType::Tween(
                AnimationSpec::tween(340, Easing::FastOutSlowInEasing)
                    .with_delay(u64::from(order) * 28),
            ),
        }
    }

    fn layer(self, progress: f32) -> GraphicsLayer {
        let away = 1.0 - progress;
        let start = GraphicsLayer {
            alpha: (progress * 1.4).clamp(0.0, 1.0),
            ..Default::default()
        };
        let scaled = |loss: f32, origin: TransformOrigin| GraphicsLayer {
            scale_x: 1.0 - loss * away,
            scale_y: 1.0 - loss * away,
            transform_origin: origin,
            ..start.clone()
        };
        let slide = |x: f32, y: f32, layer: GraphicsLayer| GraphicsLayer {
            translation_x: x * away,
            translation_y: y * away,
            ..layer
        };
        match self {
            Self::Panel => slide(0.0, 18.0, scaled(0.10, TransformOrigin::CENTER)),
            Self::Page => slide(0.0, 46.0, scaled(0.04, TransformOrigin::CENTER)),
            Self::Piece(_) => slide(0.0, 12.0, scaled(0.16, TransformOrigin::new(0.5, 0.0))),
            Self::Pop => scaled(1.0, TransformOrigin::CENTER),
            Self::Row(_) => slide(0.0, 26.0, start),
            // The screens of the navigation host fade by themselves.
            Self::Forward => slide(72.0, 0.0, GraphicsLayer::default()),
            Self::Back => slide(-40.0, 0.0, GraphicsLayer::default()),
            Self::SentMessage => slide(0.0, 30.0, scaled(0.34, TransformOrigin::new(1.0, 1.0))),
            Self::ReceivedMessage => slide(0.0, 30.0, scaled(0.34, TransformOrigin::new(0.0, 1.0))),
        }
    }
}

/// What a new order of rows does to the rows on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowOrder {
    Moves,
    Held,
}

/// Plays `entrance` once, when this part first enters the composition.
#[composable]
pub(crate) fn entering(modifier: Modifier, entrance: Entrance) -> Modifier {
    let progress = animate_float_as_state_with_initial(0.0, 1.0, entrance.animation(), "entrance");
    modifier.graphics_layer(move || entrance.layer(progress.get()))
}

/// Plays the entrance of a message. The room for it opens at the same time, so the messages above
/// make way instead of jumping.
#[composable]
pub(crate) fn arriving(modifier: Modifier, entrance: Option<Entrance>) -> Modifier {
    let Some(entrance) = entrance else {
        return modifier;
    };
    let room = animate_float_as_state_with_initial(0.0, 1.0, LiquidMotion::smooth(), "room");
    let modifier = modifier.layout(move |_, content, constraints| {
        let placed = content.measure(constraints);
        let height = placed.height() * room.get().clamp(0.0, 1.0);
        LayoutModifierMeasureResult::new(Size::new(placed.width(), height), 0.0, 0.0)
    });
    entering(modifier, entrance)
}

/// Lets a row of a list glide to its new place when its `index` changes. A list that holds its
/// scroll position keeps the rows where they are: it is `Held`.
#[composable]
pub(crate) fn gliding(modifier: Modifier, index: usize, order: RowOrder) -> Modifier {
    // A row that comes from further away starts this many rows from its new place.
    const FURTHEST: f32 = 6.0;
    let last = remember(|| Rc::new(Cell::new(index))).with(Rc::clone);
    key(index, move || {
        let rows = remember(|| {
            let rows = last.replace(index) as f32 - index as f32;
            match order {
                RowOrder::Moves => rows.clamp(-FURTHEST, FURTHEST),
                RowOrder::Held => 0.0,
            }
        })
        .with(|rows| *rows);
        let away = animate_float_as_state_with_initial(rows, 0.0, LiquidMotion::smooth(), "glide");
        modifier.layout(move |_, row, constraints| {
            let placed = row.measure(constraints);
            LayoutModifierMeasureResult::new(
                Size::new(placed.width(), placed.height()),
                0.0,
                away.get() * placed.height(),
            )
        })
    })
}

/// Pops a value that changes in place, such as a counter.
#[composable]
pub(crate) fn popping<K: PartialEq + Clone + 'static>(modifier: Modifier, value: K) -> Modifier {
    let seen = rememberMutableStateOf(|| value.clone());
    let kick = rememberMutableStateOf(|| 0.0_f32);
    let scale = animateFloatAsState(kick.get(), LiquidMotion::bouncy(), "pop");
    LaunchedEffect(value.clone(), async move |_| {
        if seen.get_non_reactive() == value {
            return;
        }
        seen.set(value);
        kick.set(1.0);
        delay(Duration::from_millis(90)).await;
        kick.set(0.0);
    });
    modifier.graphics_layer(move || {
        let scale = 1.0 + 0.26 * scale.get();
        GraphicsLayer {
            scale_x: scale,
            scale_y: scale,
            ..Default::default()
        }
    })
}

/// A value that runs from 0 to 1 again and again. It ticks on a timer, so a small pulse never
/// makes the app draw at the full rate of the display.
#[composable]
pub(crate) fn rememberBeat(period: Duration) -> State<f32> {
    const TICK: Duration = Duration::from_millis(33);
    let beat = rememberMutableStateOf(|| 0.0_f32);
    let running = local_lifecycle_state().current() == LifecycleState::Resumed
        && !platform_accessibility_options().reduce_motion;
    LaunchedEffect((period, running), async move |_| {
        while running {
            delay(TICK).await;
            let next = beat.get_non_reactive() + TICK.as_secs_f32() / period.as_secs_f32();
            beat.set(next % 1.0);
        }
    });
    beat.as_state()
}

/// The time a colour takes to change with the theme or a selection.
pub(crate) fn colour_shift() -> AnimationType {
    tween(220, Easing::FastOutSlowInEasing)
}

/// How long one screen takes to turn into the next.
pub(crate) fn screen_fade() -> AnimationType {
    tween(260, Easing::FastOutSlowInEasing)
}

/// Opens and closes the room for `content` with it.
#[composable]
pub(crate) fn Unfolding(visible: bool, content: impl Fn() + 'static) {
    AnimatedVisibility(
        visible,
        (fade_in() + expand_vertically()).with_animation(LiquidMotion::snappy()),
        (fade_out() + shrink_vertically()).with_animation(colour_shift()),
        content,
    );
}

/// The newest value that was present, so a part that leaves keeps its content until it is gone.
#[composable]
pub(crate) fn rememberLatest<T: Clone + PartialEq + 'static>(value: Option<T>) -> Option<T> {
    let latest = remember(|| Rc::new(RefCell::new(None::<T>))).with(Rc::clone);
    if value.is_some() {
        latest.borrow_mut().clone_from(&value);
    }
    let kept = latest.borrow().clone();
    kept
}

/// Lets an emblem drift up and down while its screen waits.
#[composable]
pub(crate) fn floating(modifier: Modifier) -> Modifier {
    let beat = rememberBeat(Duration::from_millis(5200));
    modifier.graphics_layer(move || {
        let turn = beat.get() * std::f32::consts::TAU;
        GraphicsLayer {
            translation_y: 5.0 * turn.sin(),
            rotation_z: 2.0 * turn.cos(),
            ..Default::default()
        }
    })
}

/// The accent ring around a bubble that is selected or that a jump landed on.
#[composable]
pub(crate) fn ring_colour(highlighted: bool, accent: Color) -> Color {
    let alpha = if highlighted { accent.3 } else { 0.0 };
    animateColorAsState(
        Color(accent.0, accent.1, accent.2, alpha),
        colour_shift(),
        "bubble ring",
    )
    .get()
}

/// How much of `active` shows: it runs from 0 to 1 when `active` turns on.
#[composable]
pub(crate) fn rememberPresence(active: bool) -> State<f32> {
    animateFloatAsState(if active { 1.0 } else { 0.0 }, colour_shift(), "presence")
}

/// A counter in a capsule. It pops in with the first unread message and hops with each new one.
#[composable]
pub(crate) fn CountBadge(count: u32, fill: Color, ink: Color) {
    let last = rememberLatest((count > 0).then_some(count));
    AnimatedVisibility(
        count > 0,
        (fade_in() + scale_in(0.2)).with_animation(LiquidMotion::bouncy()),
        (fade_out() + scale_out(0.2)).with_animation(colour_shift()),
        move || {
            let count = last.unwrap_or(count);
            Box(
                popping(Modifier::empty(), count)
                    .draw_behind(move |scope| {
                        let size = scope.size();
                        scope.draw_round_rect(
                            Brush::vertical_gradient(
                                vec![crate::glass::lighter(fill, 0.24), fill],
                                0.0,
                                size.height,
                            ),
                            CornerRadii::uniform(size.height * 0.5),
                        );
                    })
                    .padding_symmetric(7.0, 2.0),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        format_compact_u32(count),
                        Modifier::empty(),
                        text_style(11.0, FontWeight::BOLD, ink),
                    );
                },
            );
        },
    );
}

/// Three dots that rise one after another while somebody types.
#[composable]
pub(crate) fn TypingDots(color: Color) {
    let beat = rememberBeat(Duration::from_millis(1100));
    Canvas(Modifier::empty().size_points(17.0, 9.0), move |scope| {
        let beat = beat.get();
        for dot in 0..3_u8 {
            let turn = (beat - f32::from(dot) * 0.16) * std::f32::consts::TAU;
            let rise = turn.sin().max(0.0);
            scope.draw_circle(
                Brush::solid(Color(color.0, color.1, color.2, 0.45 + 0.55 * rise)),
                Point::new(2.5 + 6.0 * f32::from(dot), 6.0 - 3.0 * rise),
                1.9 + 0.3 * rise,
            );
        }
    });
}
