// Motion of the wallpaper: a slow drift, a light that follows the pointer, rings that spread from
// touches and messages, and squares that change under a tap.

use std::{
    cell::{Cell, OnceCell, RefCell},
    f32::consts::TAU,
    rc::Rc,
    time::Duration,
};

use cranpose::{
    Axis, FrameEffect, NestedScroll, NestedScrollConnection, NestedScrollSource,
    liquid::{GlassLean, GlassRipple},
    prelude::*,
};

use crate::{
    drop_seed::DropSeed,
    slosh::{Slosh, SloshFrame},
    wake::Wake,
};

const RINGS: usize = 3;
// The drift angle turns once in this time while nobody touches the app.
const DRIFT_PERIOD: f32 = 120.0;
// How much a finger that pushes against the end of a list moves the water.
const PUSH: f32 = 0.5;
// The length of the waves on the edges of the glass in dp.
const WAVE_LENGTH: f32 = 210.0;
// How far a knock throws the water in the glass.
const MESSAGE_KNOCK: f32 = 0.34;
const SCREEN_KNOCK: f32 = 0.22;
const RING_LIFE: f32 = 1.15;
const RING_SPEED: f32 = 1.25;
// The drift slows down to a stop after this time without input, so a forgotten window costs
// nothing.
const REST_AFTER: f32 = 30.0;
const REST_FADE: f32 = 6.0;
// The drift alone is slow and needs few frames. It needs more of them while the water is stirred.
const DRIFT_FRAME: Duration = Duration::from_millis(50);
const STIRRED_FRAME: Duration = Duration::from_millis(25);
const LONGEST_STEP: f32 = 0.05;
// The squares of the wallpaper: five across its shorter side and up to sixteen along the longer one.
const SQUARES_ACROSS: usize = 5;
const SQUARES: usize = SQUARES_ACROSS * 16;
// The uniform of the first square.
const SQUARE_SLOT: usize = 24;
// A tapped square changes in this time.
const SQUARE_TURN: f32 = 0.55;
// The light of a pointer that hovers. One that presses has all of it.
const HOVER_LIGHT: f32 = 0.42;
// A pointer that moves further than this draws a line. It does not tap.
const TAP_SLOP: f32 = 10.0;

/// One ring on the water. `at` is a fraction of the wallpaper.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Ring {
    at: Point,
    age: f32,
    strength: f32,
}

impl Ring {
    fn is_alive(&self) -> bool {
        self.strength > 0.0 && self.age < RING_LIFE
    }

    fn uniform(&self) -> [f32; 4] {
        if !self.is_alive() {
            return [0.0; 4];
        }
        let left = 1.0 - self.age / RING_LIFE;
        let rise = (self.age / 0.10).min(1.0);
        [
            self.at.x,
            self.at.y,
            self.age * RING_SPEED,
            self.strength * rise * left * left,
        ]
    }
}

/// How often a person tapped each square. A part of a whole number is a change under way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Taps([f32; SQUARES]);

impl Default for Taps {
    fn default() -> Self {
        Self([0.0; SQUARES])
    }
}

// The square at `at` on a wallpaper of `size`. A wallpaper far longer than wide has more squares
// than change.
fn square_at(at: Point, size: Size) -> Option<usize> {
    let side = size.width.min(size.height) / SQUARES_ACROSS as f32;
    let (across, along) = if size.height >= size.width {
        (at.x, at.y)
    } else {
        (at.y, at.x)
    };
    let step = |way: f32| (side > 0.0 && way >= 0.0).then(|| (way / side) as usize);
    let across = step(across).filter(|step| *step < SQUARES_ACROSS)?;
    Some(step(along)? * SQUARES_ACROSS + across).filter(|square| *square < SQUARES)
}

/// What the shader draws in one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TideFrame {
    drift: f32,
    energy: f32,
    surge: f32,
    light: [f32; 3],
    rings: [Ring; RINGS],
    taps: Taps,
}

impl TideFrame {
    /// Still water at one turn of the drift.
    pub(crate) fn still(drift: f32) -> Self {
        Self {
            drift,
            ..Self::default()
        }
    }

    pub(crate) fn write(&self, shader: &mut RuntimeShader) {
        shader.set_float(1, self.drift);
        shader.set_float(2, self.energy);
        shader.set_float(3, self.surge);
        for (offset, value) in self.light.into_iter().enumerate() {
            shader.set_float(4 + offset, value);
        }
        for (index, ring) in self.rings.iter().enumerate() {
            for (offset, value) in ring.uniform().into_iter().enumerate() {
                shader.set_float(8 + index * 4 + offset, value);
            }
        }
        for (square, taps) in self.taps.0.into_iter().enumerate() {
            shader.set_float(SQUARE_SLOT + square, taps);
        }
    }
}

/// What moves the glass in one frame. Glass that nobody touches or scrolls is still.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GlassFrame {
    slosh: SloshFrame,
    light: [f32; 3],
}

impl GlassFrame {
    /// The outline of the drop of `seed`, up to `height` dp deep. `share` tells how much of the
    /// motion of a list reaches its water.
    pub(crate) fn ripple(&self, height: f32, seed: DropSeed, share: f32) -> GlassRipple {
        GlassRipple {
            height_dp: height,
            length_dp: WAVE_LENGTH,
            phase: seed.value() * TAU,
            drop: 1.0,
            seed: seed.value(),
            slosh: self.slosh.of(seed, share),
        }
    }

    /// How a thin wave on a glass moved from its place, in radians.
    pub(crate) fn wave_phase(&self) -> f32 {
        let slosh = self.slosh.of(DropSeed::of(0), 1.0);
        TAU * (slosh.offset.0 + slosh.offset.1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pace {
    // Something moves fast: draw every frame.
    Lively,
    // Only the drift is left.
    Drifting,
    Resting,
}

#[derive(Debug, Default)]
struct Motion {
    frame: TideFrame,
    light_target: [f32; 3],
    // The light that the glass sees. It moves on while the wallpaper holds still.
    glass_light: [f32; 3],
    surge_speed: f32,
    slosh: Slosh,
    // It runs over the picture of the water, so it goes on while a list moves.
    wake: Wake,
    // The finger on the window, in dp, and whether a list took it. Such a finger only tells how far
    // it moves the list.
    finger: Option<Point>,
    is_taken: bool,
    // A list moves, or the water in the glass still swings from it. The wallpaper holds still.
    is_held: bool,
    quiet_for: f32,
    next_ring: usize,
    // How often a person tapped each square. The frame follows.
    taps: Taps,
    // Where a finger went down that may still tap.
    press: Option<Point>,
    last_nanos: Option<u64>,
}

impl Motion {
    fn stir(&mut self, energy: f32) {
        self.quiet_for = 0.0;
        self.frame.energy = (self.frame.energy + energy).min(1.0);
    }

    fn drop_ring(&mut self, at: Point, strength: f32) {
        self.frame.rings[self.next_ring] = Ring {
            at,
            age: 0.0,
            strength,
        };
        self.next_ring = (self.next_ring + 1) % RINGS;
    }

    // A pointer rests over the water with no button down.
    fn is_hovered(&self) -> bool {
        (f32::MIN_POSITIVE..=HOVER_LIGHT).contains(&self.light_target[2])
    }

    // A list that moves takes all frames for itself. The light of a finger or a ring would freeze on
    // the water, so they go out.
    fn hold(&mut self) {
        if self.is_held {
            return;
        }
        self.is_held = true;
        self.calm();
        if !self.is_hovered() {
            self.frame.light[2] = 0.0;
        }
    }

    // What a finger stirs while the water holds still would start late, when the list has stopped.
    fn calm(&mut self) {
        self.surge_speed = 0.0;
        self.frame.surge = 0.0;
        self.frame.rings = [Ring::default(); RINGS];
    }

    fn tap(&mut self, square: usize) {
        self.taps.0[square] += 1.0;
        self.quiet_for = 0.0;
    }

    // A light that is out starts where the pointer is.
    fn light_from(&mut self, at: Point) {
        for light in [&mut self.frame.light, &mut self.glass_light] {
            if light[2] < 0.05 {
                *light = [at.x, at.y, light[2]];
            }
        }
    }

    fn turn_squares(&mut self, seconds: f32) {
        for (shown, due) in self.frame.taps.0.iter_mut().zip(self.taps.0) {
            // Many taps in a row do not wait for each other.
            let speed = (due - *shown).max(1.0) / SQUARE_TURN;
            *shown = (*shown + speed * seconds).min(due);
        }
    }

    fn step(&mut self, seconds: f32) {
        follow_light(&mut self.glass_light, self.light_target, seconds);
        self.slosh.step(seconds);
        self.wake.step(seconds);
        self.quiet_for += seconds;
        if self.is_held {
            self.is_held = self.slosh.is_moving();
            self.calm();
            if self.is_hovered() {
                follow_light(&mut self.frame.light, self.light_target, seconds);
            }
            return;
        }
        self.turn_squares(seconds);
        let frame = &mut self.frame;
        let drift = 1.0 - ((self.quiet_for - REST_AFTER) / REST_FADE).clamp(0.0, 1.0);
        let speed = TAU / DRIFT_PERIOD * drift * (1.0 + 0.8 * frame.energy);
        frame.drift = (frame.drift + speed * seconds) % TAU;
        frame.energy *= (-seconds / 1.1).exp();

        follow_light(&mut frame.light, self.light_target, seconds);
        self.surge_speed += (-90.0 * frame.surge - 11.0 * self.surge_speed) * seconds;
        frame.surge = (frame.surge + self.surge_speed * seconds).clamp(-0.05, 0.05);

        for ring in &mut frame.rings {
            if ring.is_alive() {
                ring.age += seconds;
            } else {
                *ring = Ring::default();
            }
        }
    }

    fn drift_frame(&self) -> Duration {
        if self.frame.energy > 0.05 {
            STIRRED_FRAME
        } else {
            DRIFT_FRAME
        }
    }

    fn pace(&self) -> Pace {
        let frame = &self.frame;
        let light_moves = [frame.light, self.glass_light]
            .iter()
            .any(|light| is_apart(*light, self.light_target));
        if self.is_held
            || light_moves
            || self.slosh.is_moving()
            || !self.wake.is_still()
            || frame.surge.abs() > 0.0004
            || self.surge_speed.abs() > 0.004
            || frame.rings.iter().any(Ring::is_alive)
            || frame.taps != self.taps
        {
            Pace::Lively
        } else if self.quiet_for < REST_AFTER + REST_FADE {
            Pace::Drifting
        } else {
            Pace::Resting
        }
    }
}

fn follow_light(light: &mut [f32; 3], target: [f32; 3], seconds: f32) {
    let follow = 1.0 - (-seconds / 0.09).exp();
    let fade = 1.0 - (-seconds / 0.22).exp();
    for (index, (light, target)) in light.iter_mut().zip(target).enumerate() {
        let rate = if index == 2 { fade } else { follow };
        *light += (target - *light) * rate;
    }
}

fn is_apart(light: [f32; 3], target: [f32; 3]) -> bool {
    light
        .iter()
        .zip(target)
        .any(|(light, target)| (target - light).abs() > 0.01)
}

/// Where a message enters or leaves the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Splash {
    Sent,
    Received,
}

/// Handle through which the UI moves the wallpaper.
#[derive(Clone)]
pub(crate) struct Tide {
    frame: MutableState<TideFrame>,
    glass: MutableState<GlassFrame>,
    wake: MutableState<Wake>,
    pace: MutableState<Pace>,
    motion: Rc<RefCell<Motion>>,
    size: Rc<Cell<Size>>,
}

impl PartialEq for Tide {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.motion, &other.motion)
    }
}

impl Tide {
    pub(crate) fn frame(&self) -> TideFrame {
        self.frame.get()
    }

    pub(crate) fn glass(&self) -> GlassFrame {
        self.glass.get()
    }

    /// The waves behind the fingers.
    pub(crate) fn wake(&self) -> Wake {
        self.wake.get()
    }

    /// How the glass near the pointer of `frame` leans to it.
    pub(crate) fn lean(&self, frame: &GlassFrame) -> GlassLean {
        let size = self.size.get();
        let [x, y, light] = frame.light;
        GlassLean {
            finger: (x * size.width, y * size.height),
            strength: (light / HOVER_LIGHT).min(1.0),
            press: ((light - HOVER_LIGHT) / (1.0 - HOVER_LIGHT)).clamp(0.0, 1.0),
        }
    }

    /// Drops a ring where a message appears and stirs the water.
    pub(crate) fn splash(&self, splash: Splash) {
        let at = match splash {
            Splash::Sent => Point::new(0.92, 0.93),
            Splash::Received => Point::new(0.12, 0.84),
        };
        self.nudge(|motion| {
            motion.stir(0.3);
            motion.drop_ring(at, 0.6);
            motion.slosh.knock(MESSAGE_KNOCK);
        });
    }

    /// Knocks the water in the glass for a moment, as a new screen does.
    pub(crate) fn swell(&self) {
        self.nudge(|motion| {
            motion.stir(0.2);
            motion.slosh.knock(SCREEN_KNOCK);
        });
    }

    // A list moved by `amount` dp along `axis`, under a finger or on its own.
    fn carry(&self, axis: Axis, amount: f32) {
        if amount == 0.0 {
            return;
        }
        self.nudge(|motion| {
            motion.quiet_for = 0.0;
            motion.hold();
            match axis {
                Axis::Horizontal => motion.slosh.carry(amount, 0.0),
                Axis::Vertical => motion.slosh.carry(0.0, amount),
            }
        });
    }

    // A finger that drags a list goes `amount` dp along `axis`.
    fn drag(&self, axis: Axis, amount: f32) {
        let side = self.side();
        self.nudge(|motion| {
            let Some(finger) = motion.finger.as_mut().filter(|_| motion.is_taken) else {
                return;
            };
            match axis {
                Axis::Horizontal => finger.x += amount,
                Axis::Vertical => finger.y += amount,
            }
            motion
                .wake
                .follow(Point::new(finger.x / side, finger.y / side));
        });
    }

    fn let_go(&self) {
        self.motion.borrow_mut().finger = None;
    }

    fn side(&self) -> f32 {
        let size = self.size.get();
        size.width.min(size.height).max(1.0)
    }

    // A tap that no button took changes the square under it.
    fn follow_tap(&self, event: &PointerEvent) {
        let mut motion = self.motion.borrow_mut();
        match event.kind {
            PointerEventKind::Down => motion.press = Some(event.position),
            PointerEventKind::Move => {
                let near = |from: &Point| {
                    let (x, y) = (event.position.x - from.x, event.position.y - from.y);
                    x.hypot(y) <= TAP_SLOP
                };
                motion.press = motion.press.filter(near);
            }
            PointerEventKind::Up => {
                let square = motion
                    .press
                    .take()
                    .filter(|_| !event.is_consumed())
                    .and_then(|at| square_at(at, self.size.get()));
                let Some(square) = square else {
                    return;
                };
                motion.tap(square);
                if motion_is_reduced() {
                    motion.frame.taps = motion.taps;
                    drop(motion);
                    self.publish();
                } else {
                    drop(motion);
                    self.settle_pace();
                }
            }
            PointerEventKind::Cancel | PointerEventKind::Scroll => motion.press = None,
            _ => {}
        }
    }

    fn point(&self, event: &PointerEvent) {
        self.follow_tap(event);
        let size = self.size.get();
        let at = Point::new(
            event.position.x / size.width.max(1.0),
            event.position.y / size.height.max(1.0),
        );
        let pressed = event.buttons != PointerButtons::NONE;
        let side = self.side();
        let on_water = Point::new(event.position.x / side, event.position.y / side);
        match event.kind {
            PointerEventKind::Down => self.nudge(|motion| {
                motion.stir(0.1);
                motion.finger = Some(event.position);
                motion.is_taken = false;
                motion.wake.touch(on_water);
                motion.light_target = [at.x, at.y, 1.0];
                motion.light_from(at);
            }),
            PointerEventKind::Move | PointerEventKind::Enter => self.nudge(|motion| {
                let held = pressed || motion.light_target[2] > 0.9;
                if held {
                    motion.finger = Some(event.position);
                    motion.wake.follow(on_water);
                    motion.surge_speed += (at.y - motion.light_target[1]) * 0.5;
                }
                motion.quiet_for = 0.0;
                motion.light_from(at);
                motion.light_target = [at.x, at.y, if held { 1.0 } else { HOVER_LIGHT }];
            }),
            PointerEventKind::Scroll => self.nudge(|motion| {
                let travel = event.scroll_delta.y / size.height.max(1.0);
                motion.surge_speed += (travel * 0.5).clamp(-0.05, 0.05);
                motion.quiet_for = 0.0;
            }),
            PointerEventKind::Up | PointerEventKind::Cancel | PointerEventKind::Exit => {
                let rest = match event.source {
                    PointerSource::Mouse if event.kind == PointerEventKind::Up => HOVER_LIGHT,
                    _ => 0.0,
                };
                self.nudge(|motion| {
                    motion.light_target[2] = rest;
                    motion.is_taken = event.kind != PointerEventKind::Up;
                    motion.finger = motion.finger.filter(|_| motion.is_taken);
                });
            }
            _ => {}
        }
    }

    fn nudge(&self, change: impl FnOnce(&mut Motion)) {
        if motion_is_reduced() {
            return;
        }
        change(&mut self.motion.borrow_mut());
        self.settle_pace();
    }

    fn advance_to(&self, nanos: u64) {
        let mut motion = self.motion.borrow_mut();
        let last = motion.last_nanos.replace(nanos).unwrap_or(nanos);
        motion.step((nanos.saturating_sub(last) as f32 / 1e9).min(LONGEST_STEP));
        drop(motion);
        self.publish();
    }

    fn drift_frame(&self) -> Duration {
        self.motion.borrow().drift_frame()
    }

    fn drift_on(&self, frame: Duration) {
        self.motion.borrow_mut().step(frame.as_secs_f32());
        self.publish();
    }

    fn publish(&self) {
        let (frame, glass, wake) = {
            let motion = self.motion.borrow();
            let glass = GlassFrame {
                slosh: motion.slosh.frame(),
                light: motion.glass_light,
            };
            (motion.frame, glass, motion.wake)
        };
        if self.wake.get_non_reactive() != wake {
            self.wake.set(wake);
        }
        if self.frame.get_non_reactive() != frame {
            self.frame.set(frame);
        }
        // The drift of the wallpaper leaves the glass alone.
        if self.glass.get_non_reactive() != glass {
            self.glass.set(glass);
        }
        self.settle_pace();
    }

    fn settle_pace(&self) {
        let mut motion = self.motion.borrow_mut();
        let pace = motion.pace();
        if pace != Pace::Lively {
            motion.last_nanos = None;
        }
        drop(motion);
        if self.pace.get_non_reactive() != pace {
            self.pace.set(pace);
        }
    }
}

// Tells the water how the lists inside move. It takes nothing from them.
struct Carried(Tide);

impl NestedScrollConnection for Carried {
    fn on_pre_scroll(&self, axis: Axis, available: f32, source: NestedScrollSource) -> f32 {
        if source == NestedScrollSource::Drag {
            self.0.drag(axis, available);
        }
        0.0
    }

    fn on_pre_fling(&self, _: Axis, _: f32) -> f32 {
        self.0.let_go();
        0.0
    }

    fn on_post_scroll(&self, axis: Axis, consumed: f32, left: f32, _: NestedScrollSource) -> f32 {
        self.0.carry(axis, consumed + PUSH * left);
        0.0
    }
}

fn motion_is_reduced() -> bool {
    crate::motion::is_motion_reduced()
}

fn local_tide_slot() -> CompositionLocal<Option<Tide>> {
    thread_local! {
        static TIDE: OnceCell<CompositionLocal<Option<Tide>>> = const { OnceCell::new() };
    }
    TIDE.with(|slot| slot.get_or_init(|| compositionLocalOf(|| None)).clone())
}

/// The wallpaper under this part of the UI. A part rendered alone has none.
pub(crate) fn local_tide() -> Option<Tide> {
    local_tide_slot().current()
}

/// Gives `content` a moving wallpaper and feeds it every pointer event that crosses the window.
#[composable]
pub(crate) fn TideSurface(content: impl Fn() + Clone + 'static) {
    let frame = rememberMutableStateOf(TideFrame::default);
    let glass = rememberMutableStateOf(GlassFrame::default);
    let wake = rememberMutableStateOf(Wake::default);
    let pace = rememberMutableStateOf(|| Pace::Resting);
    let tide = remember(|| Tide {
        frame,
        glass,
        wake,
        pace,
        motion: Rc::new(RefCell::new(Motion::default())),
        size: Rc::new(Cell::new(Size::ZERO)),
    })
    .with(Tide::clone);
    TideClock(tide.clone());

    Box(
        Modifier::empty()
            .fill_max_size()
            .report_size(Rc::clone(&tide.size)),
        BoxSpec::new(),
        move || {
            let content = content.clone();
            CompositionLocalProvider(
                [local_tide_slot().provides(Some(tide.clone()))],
                move || MovesWater(content),
            );
        },
    );
}

/// Lets fingers and lists on `content` move the water. A dialog does not pass on what happens in it,
/// so a page needs one of its own.
#[composable]
pub(crate) fn MovesWater(content: impl Fn() + 'static) {
    let content = Rc::new(content);
    let Some(tide) = local_tide() else {
        content();
        return;
    };
    let carried = remember(|| Rc::new(Carried(tide.clone()))).with(Rc::clone);
    Box(
        Modifier::empty()
            .fill_max_size()
            .pointer_input((), move |scope| {
                let tide = tide.clone();
                async move {
                    scope
                        .await_pointer_event_scope(|events| async move {
                            loop {
                                tide.point(&events.await_pointer_event().await);
                            }
                        })
                        .await;
                }
            }),
        BoxSpec::new(),
        move || {
            let content = Rc::clone(&content);
            NestedScroll(
                Rc::clone(&carried) as Rc<dyn NestedScrollConnection>,
                move || content(),
            );
        },
    );
}

#[composable]
fn TideClock(tide: Tide) {
    let pace = tide.pace.get();
    let in_front = matches!(
        local_lifecycle_state().current(),
        LifecycleState::Resumed | LifecycleState::Started | LifecycleState::Created
    );
    let start = tide.clone();
    LaunchedEffect(in_front, async move |_| {
        if in_front {
            start.swell();
        }
    });
    let lively = tide.clone();
    FrameEffect((), in_front && pace == Pace::Lively, move |nanos| {
        lively.advance_to(nanos);
    });
    LaunchedEffect((in_front, pace), async move |_| {
        while in_front && pace == Pace::Drifting {
            let frame = tide.drift_frame();
            delay(frame).await;
            tide.drift_on(frame);
        }
    });
}
