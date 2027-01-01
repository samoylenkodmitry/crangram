//! The waves that a finger leaves on the wallpaper. They spread from its way as from a boat.

use std::sync::{Arc, OnceLock};

use cranpose::prelude::*;
use cranpose_ui_graphics::RUNTIME_SHADER_PRELUDE_WGSL;

// The points that one trail keeps. They outlast a wave.
const POINTS: usize = 11;
const LIFE: f32 = 1.25;
// A finger leaves a point after this time.
const SPAN: f32 = LIFE / (POINTS - 2) as f32;
// How far a wave runs in a second, as a part of the shorter side.
const SPEED: f32 = 0.58;
// The room that a wave takes before its front.
const ROOM: f32 = 0.09;
// A finger this fast, in shorter sides per second, makes the highest waves.
const FAST: f32 = 2.4;
const TAP: f32 = 0.85;
// A finger slower than this does not outrun its waves. It leaves a ring every so often.
const LINE: f32 = 1.3 * SPEED;
const RING_WAY: f32 = 0.085;
const RING: f32 = 0.5;
// A finger that came no further than this, or for a shorter time, tells no speed.
const NEAR: f32 = 0.02;
const SOONEST: f32 = 0.012;
// A finger that lay still for this time leaves a point where it was.
const PAUSE: f32 = 0.03;
// The uniform of the first point.
const POINT_SLOT: usize = 8;

/// A place that the finger passed. Positions are parts of the shorter side.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Mark {
    at: Point,
    age: f32,
    height: f32,
    // The finger went down here.
    is_first: bool,
}

/// The waves of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Wake {
    marks: [Mark; POINTS],
    len: usize,
}

impl Wake {
    fn push(&mut self, mark: Mark) {
        if self.len == POINTS {
            self.marks.rotate_left(1);
            self.len -= 1;
        }
        self.marks[self.len] = mark;
        self.len += 1;
    }

    fn marks(&self) -> &[Mark] {
        &self.marks[..self.len]
    }

    /// A finger touches the water.
    pub(crate) fn touch(&mut self, at: Point) {
        self.push(Mark {
            at,
            age: 0.0,
            height: TAP,
            is_first: true,
        });
    }

    /// The finger is now at `at`. A fast one draws a line that the waves leave to both sides. A slow
    /// one sends out a ring now and then.
    pub(crate) fn follow(&mut self, at: Point) {
        let Some((head, before)) = self.marks().split_last() else {
            return self.touch(at);
        };
        let way = |from: &Mark| (at.x - from.at.x).hypot(at.y - from.at.y);
        // The head follows the finger until its piece of the line is long enough.
        let from = before
            .last()
            .filter(|from| !head.is_first && head.age <= PAUSE && from.age < SPAN);
        let start = from.unwrap_or(head);
        let speed = way(start) / start.age.max(SOONEST);
        if speed > LINE && way(start) > NEAR {
            let next = Mark {
                at,
                age: 0.0,
                height: 0.45 + 0.55 * (speed / FAST).min(1.0),
                is_first: false,
            };
            if from.is_some() {
                self.marks[self.len - 1] = next;
            } else {
                self.push(next);
            }
        } else if way(head) > RING_WAY {
            self.push(Mark {
                at,
                age: 0.0,
                height: RING,
                is_first: true,
            });
        }
    }

    pub(crate) fn step(&mut self, seconds: f32) {
        for mark in &mut self.marks[..self.len] {
            mark.age += seconds;
        }
        let gone = self
            .marks()
            .iter()
            .take_while(|mark| mark.age > LIFE)
            .count();
        self.marks.rotate_left(gone);
        self.len -= gone;
    }

    pub(crate) fn is_still(&self) -> bool {
        self.len == 0
    }

    // The part of the wallpaper that the waves reach.
    fn reach(&self) -> [f32; 4] {
        let none = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        self.marks().iter().fold(none, |[x0, y0, x1, y1], mark| {
            let far = SPEED * mark.age + ROOM;
            [
                x0.min(mark.at.x - far),
                y0.min(mark.at.y - far),
                x1.max(mark.at.x + far),
                y1.max(mark.at.y + far),
            ]
        })
    }

    /// Bends the picture of a wallpaper that gives way by `softness`. Waves lie flat on the water
    /// below `shore`, which is a part of the height.
    pub(crate) fn effect(&self, softness: f32, shore: Option<f32>) -> Option<RenderEffect> {
        if self.is_still() || softness <= 0.0 {
            return None;
        }
        let mut shader = shader();
        shader.set_float4(0, self.len as f32, softness, shore.unwrap_or(-1.0), 0.0);
        let [x0, y0, x1, y1] = self.reach();
        shader.set_float4(4, x0, y0, x1, y1);
        for (index, mark) in self.marks().iter().enumerate() {
            let height = mark.height * (1.0 - mark.age / LIFE).max(0.0).powf(1.6);
            let height = if mark.is_first { -height } else { height };
            shader.set_float4(
                POINT_SLOT + index * 4,
                mark.at.x,
                mark.at.y,
                mark.age,
                height,
            );
        }
        Some(RenderEffect::runtime_shader(shader))
    }
}

/// The shader of the waves, for a screen that warms it up before the first touch.
pub(crate) fn shader() -> RuntimeShader {
    static SOURCE: OnceLock<Arc<str>> = OnceLock::new();
    let source = SOURCE.get_or_init(|| {
        let waves = include_str!("wallpaper/wake.wgsl");
        Arc::from(format!(
            "{RUNTIME_SHADER_PRELUDE_WGSL}const SPEED: f32 = {SPEED:?};\n{waves}"
        ))
    });
    RuntimeShader::from_shared_source(Arc::clone(source))
}
