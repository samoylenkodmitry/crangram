//! The water inside the glass. It lags behind what moves the glass, runs back and settles.

use cranpose::{liquid::GlassSlosh, prelude::Point};

use crate::drop_seed::DropSeed;

// How fast each spring swings, in radians per second, and how much of a swing it keeps. No two
// drops of a list have the same mix of them.
const SPRINGS: [Spring; 4] = [
    Spring::new(9.6, 0.24),
    Spring::new(11.8, 0.24),
    Spring::new(14.2, 0.25),
    Spring::new(17.0, 0.26),
];
// A list that moves this fast, in dp per second, throws the water three quarters of its way.
const FAST: f32 = 1000.0;
// A list that jumps to a far row counts as this fast. The water could go no further and would take
// longer to come back.
const TOP: f32 = 3.0 * FAST;
// The speed of a finger is uneven. This many seconds even it out.
const EVEN: f32 = 0.045;
const LONGEST_STEP: f32 = 0.006;
// A swing smaller than this meets up to this much more drag.
const SMALL: f32 = 0.2;
const HELD: f32 = 1.8;
// Water that ran less than this looks still. It moves an outline by a tenth of a dp.
const STILL: f32 = 0.012;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Swing {
    at: f32,
    speed: f32,
}

#[derive(Clone, Copy, Debug)]
struct Spring {
    pull: f32,
    drag: f32,
    turn: f32,
}

impl Spring {
    const fn new(turn: f32, damping: f32) -> Self {
        Self {
            pull: turn * turn,
            drag: 2.0 * damping * turn,
            turn,
        }
    }

    fn step(&self, swing: &mut Swing, goal: f32, seconds: f32) {
        // The rim holds water that barely moves, so a small swing dies sooner than a large one.
        let reach = (swing.at - goal).hypot(swing.speed / self.turn);
        let drag = self.drag * (1.0 + HELD * (1.0 - (reach / SMALL).min(1.0)));
        swing.speed += (self.pull * (goal - swing.at) - drag * swing.speed) * seconds;
        swing.at += swing.speed * seconds;
    }
}

/// Where the water of every drop is in one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SloshFrame([[Swing; 2]; SPRINGS.len()]);

impl SloshFrame {
    /// The water in the drop of `seed`. `share` tells how much of the motion reaches it.
    pub(crate) fn of(&self, seed: DropSeed, share: f32) -> GlassSlosh {
        let place = seed.value() * (SPRINGS.len() - 1) as f32;
        let first = (place as usize).min(SPRINGS.len() - 2);
        let part = place - first as f32;
        let mixed = |axis: usize, value: fn(&Swing, &Spring) -> f32| {
            let of = |index: usize| value(&self.0[index][axis], &SPRINGS[index]);
            share * (of(first) + (of(first + 1) - of(first)) * part)
        };
        let at = |swing: &Swing, _: &Spring| swing.at;
        let speed = |swing: &Swing, spring: &Spring| swing.speed / spring.turn;
        GlassSlosh {
            offset: (mixed(0, at), mixed(1, at)),
            speed: (mixed(0, speed), mixed(1, speed)),
        }
    }

    fn is_still(&self) -> bool {
        self.0.iter().zip(SPRINGS).all(|(swings, spring)| {
            swings
                .iter()
                .all(|swing| swing.at.abs() < STILL && swing.speed.abs() < STILL * spring.turn)
        })
    }
}

/// The motion of the water in every drop on the screen.
#[derive(Debug, Default)]
pub(crate) struct Slosh {
    frame: SloshFrame,
    // How far the lists moved since the last step, in dp.
    travel: Point,
    // How fast they move, in dp per second.
    speed: Point,
}

impl Slosh {
    pub(crate) fn frame(&self) -> SloshFrame {
        self.frame
    }

    /// Moves the glass by `x` and `y` dp. The water stays behind.
    pub(crate) fn carry(&mut self, x: f32, y: f32) {
        self.travel.x += x;
        self.travel.y += y;
    }

    /// Knocks the glass, as a new message or a new screen does.
    pub(crate) fn knock(&mut self, strength: f32) {
        for (swings, spring) in self.frame.0.iter_mut().zip(SPRINGS) {
            swings[1].speed += strength * spring.turn;
        }
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.frame != SloshFrame::default() || self.travel != Point::ZERO
    }

    pub(crate) fn step(&mut self, seconds: f32) {
        if seconds <= 0.0 || !self.is_moving() {
            return;
        }
        let even = 1.0 - (-seconds / EVEN).exp();
        let travel = std::mem::replace(&mut self.travel, Point::ZERO);
        let pace = |travel: f32| (travel / seconds).clamp(-TOP, TOP);
        self.speed.x += (pace(travel.x) - self.speed.x) * even;
        self.speed.y += (pace(travel.y) - self.speed.y) * even;
        let goals = [self.speed.x, self.speed.y].map(|speed| -(speed / FAST).tanh());
        let steps = (seconds / LONGEST_STEP).ceil().max(1.0);
        for _ in 0..steps as usize {
            for (swings, spring) in self.frame.0.iter_mut().zip(SPRINGS) {
                for (swing, goal) in swings.iter_mut().zip(goals) {
                    spring.step(swing, goal, seconds / steps);
                }
            }
        }
        if self.frame.is_still() && goals.iter().all(|goal| goal.abs() < STILL) {
            *self = Self::default();
        }
    }
}
