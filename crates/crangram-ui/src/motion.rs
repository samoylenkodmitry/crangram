// How controls answer a touch and how parts of the UI enter the screen.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use cranpose::{liquid::LiquidMotion, prelude::*, text::FontWeight};
use cranpose_animation::{
    AnimationSpec, AnimationType, Easing, RepeatMode, StartOffset,
    animate_float_as_state_with_initial, animateColorAsState, animateFloatAsState,
    infiniteRepeatable, rememberInfiniteTransition, tween,
};
use cranpose_ui_graphics::{TransformOrigin, accessibility::platform_accessibility_options};

use crate::{data::PowerSavingPrefs, theme::text_style, widgets::format_compact_u32};

const OVERSHOOT: Easing = Easing::CubicBezier(0.34, 1.45, 0.64, 1.0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PowerSavingEffect {
    Inactive,
    Active(PowerSavingPrefs),
}

thread_local! {
    static USER_REDUCE_MOTION: Cell<bool> = const { Cell::new(false) };
    static POWER_SAVING_EFFECT: Cell<PowerSavingEffect> = const { Cell::new(PowerSavingEffect::Inactive) };
}

pub(crate) fn set_user_reduce_motion(reduced: bool) {
    USER_REDUCE_MOTION.with(|slot| slot.set(reduced));
}

pub(crate) fn set_power_saving_effect(effect: PowerSavingEffect) {
    POWER_SAVING_EFFECT.with(|slot| slot.set(effect));
}

pub(crate) fn is_motion_reduced() -> bool {
    let power_reduced = matches!(
        POWER_SAVING_EFFECT.with(Cell::get),
        PowerSavingEffect::Active(prefs) if prefs.disable_animations
    );
    platform_accessibility_options().reduce_motion
        || USER_REDUCE_MOTION.with(Cell::get)
        || power_reduced
}

/// Let the composition retire running effects when an in-app or power setting changes.
pub(crate) fn local_reduced_motion() -> CompositionLocal<bool> {
    thread_local! {
        static REDUCED: std::cell::OnceCell<CompositionLocal<bool>> = const { std::cell::OnceCell::new() };
    }
    REDUCED.with(|slot| {
        slot.get_or_init(|| compositionLocalOf(is_motion_reduced))
            .clone()
    })
}

pub(crate) fn foreground() -> bool {
    cranpose_coroflow::is_active_for(local_lifecycle_state().current(), LifecycleState::Resumed)
}

pub(crate) fn continuous_motion() -> bool {
    foreground() && !local_reduced_motion().current()
}

pub(crate) fn local_autoplay() -> CompositionLocal<crangram_client::MediaAutoplay> {
    thread_local! {
        static PLAYBACK: std::cell::OnceCell<CompositionLocal<crangram_client::MediaAutoplay>> =
            const { std::cell::OnceCell::new() };
    }
    PLAYBACK.with(|slot| {
        slot.get_or_init(|| compositionLocalOf(crangram_client::MediaAutoplay::default))
            .clone()
    })
}

pub(crate) fn effective_autoplay(
    mut prefs: crangram_client::MediaAutoplay,
) -> crangram_client::MediaAutoplay {
    let motion = !is_motion_reduced();
    prefs.gifs &= motion && is_gif_autoplay_allowed();
    prefs.videos &= motion && is_video_autoplay_allowed();
    prefs
}

fn is_gif_autoplay_allowed() -> bool {
    !matches!(
        POWER_SAVING_EFFECT.with(Cell::get),
        PowerSavingEffect::Active(prefs) if prefs.disable_autoplay_gifs
    )
}

pub(crate) fn is_video_autoplay_allowed() -> bool {
    !matches!(
        POWER_SAVING_EFFECT.with(Cell::get),
        PowerSavingEffect::Active(prefs) if prefs.disable_autoplay_videos
    )
}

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
    /// Swells a control that has no glass of its own.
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
    SentMessage,
    ReceivedMessage,
}

impl Entrance {
    fn animation(self) -> AnimationType {
        match self {
            Self::Panel | Self::Page => LiquidMotion::snappy(),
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
    if is_motion_reduced() {
        return modifier;
    }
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
    if is_motion_reduced() {
        return modifier;
    }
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
    if is_motion_reduced() {
        return modifier;
    }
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
pub(crate) fn popping(modifier: Modifier, value: u32) -> Modifier {
    if !continuous_motion() {
        return modifier;
    }
    // The first badge has its own entrance. A replacement gets one pulse,
    // even when another count arrives before the previous spring settles.
    let appeared = remember(|| Cell::new(false)).with(|seen| seen.replace(true));
    let progress = key(value, move || {
        let start = if appeared { 0.0 } else { 1.0 };
        animate_float_as_state_with_initial(start, 1.0, LiquidMotion::snappy(), "pop")
    });
    modifier.graphics_layer(move || {
        let phase = progress.get().clamp(0.0, 1.0);
        let scale = 1.0 + 0.26 * (4.0 * phase * (1.0 - phase));
        GraphicsLayer {
            scale_x: scale,
            scale_y: scale,
            ..Default::default()
        }
    })
}

/// The frame clock owns the phase. Removing the transition also removes the frame request.
#[composable]
pub(crate) fn rememberBeat(period_ms: u64) -> State<f32> {
    if !continuous_motion() {
        return rememberMutableStateOf(|| 0.0_f32).as_state();
    }
    rememberInfiniteTransition("indicator").animateFloat(
        0.0,
        1.0,
        infiniteRepeatable(
            AnimationSpec::linear(period_ms),
            RepeatMode::Restart,
            StartOffset::default(),
        ),
        "phase",
    )
}

/// The time a colour takes to change with the theme or a selection.
pub(crate) fn colour_shift() -> AnimationType {
    if is_motion_reduced() {
        tween(0, Easing::FastOutSlowInEasing)
    } else {
        tween(220, Easing::FastOutSlowInEasing)
    }
}

/// How long one screen takes to turn into the next.
pub(crate) fn screen_fade() -> AnimationType {
    if is_motion_reduced() {
        tween(0, Easing::FastOutSlowInEasing)
    } else {
        tween(260, Easing::FastOutSlowInEasing)
    }
}

/// How one screen pushes the other one out.
pub(crate) fn screen_push() -> AnimationType {
    tween(320, Easing::FastOutSlowInEasing)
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
    let beat = rememberBeat(5200);
    modifier.graphics_layer(move || {
        let turn = beat.get() * std::f32::consts::TAU;
        GraphicsLayer {
            translation_y: 5.0 * turn.sin(),
            rotation_z: 2.0 * turn.cos(),
            ..Default::default()
        }
    })
}

/// The ring around a bubble. It has the colour `lit` while the bubble is selected or a jump landed
/// on it.
#[composable]
pub(crate) fn ring_colour(lit: Option<Color>, accent: Color) -> Color {
    let clear = Color(accent.0, accent.1, accent.2, 0.0);
    animateColorAsState(lit.unwrap_or(clear), colour_shift(), "bubble ring").get()
}

/// How much of `active` shows: it runs from 0 to 1 when `active` turns on.
#[composable]
pub(crate) fn rememberPresence(active: bool) -> State<f32> {
    animateFloatAsState(if active { 1.0 } else { 0.0 }, colour_shift(), "presence")
}

/// A counter in a capsule. It pops in with the first unread message and hops with each new one.
#[composable]
pub(crate) fn CountBadge(count: u32, fill: Color, ink: Color) {
    SizedCountBadge(count, fill, ink, 11.0);
}

/// The badge of a tall row.
#[composable]
pub(crate) fn LargeCountBadge(count: u32, fill: Color, ink: Color) {
    SizedCountBadge(count, fill, ink, 14.5);
}

#[composable]
fn SizedCountBadge(count: u32, fill: Color, ink: Color, text: f32) {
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
                    .padding_symmetric(text * 0.64, text * 0.2),
                BoxSpec::new().content_alignment(Alignment::CENTER),
                move || {
                    Text(
                        format_compact_u32(count),
                        Modifier::empty(),
                        text_style(text, FontWeight::BOLD, ink),
                    );
                },
            );
        },
    );
}

/// Three dots that rise one after another while somebody types.
#[composable]
pub(crate) fn TypingDots(color: Color) {
    let beat = rememberBeat(1100);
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
