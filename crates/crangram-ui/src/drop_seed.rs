//! What tells one drop of water from every other one.

use std::cell::Cell;

use cranpose::prelude::*;

/// Sets the outline of a drop apart from the others. It lies between zero and one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DropSeed(f32);

impl DropSeed {
    /// The seed of the thing with the number `id`. A message keeps its outline while it scrolls.
    pub(crate) fn of(id: i64) -> Self {
        // Steps of the golden ratio lie far from each other, however many there are.
        const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
        let spread = (id as u64).wrapping_mul(GOLDEN) >> 40;
        Self(spread as f32 / (1_u32 << 24) as f32)
    }

    /// The seed of this place in the UI, for as long as it stays there.
    pub(crate) fn here() -> Self {
        thread_local! {
            static NEXT: Cell<i64> = const { Cell::new(1) };
        }
        remember(|| {
            NEXT.with(|next| {
                let id = next.get();
                next.set(id + 1);
                Self::of(id)
            })
        })
        .with(|seed| *seed)
    }

    pub(crate) fn value(self) -> f32 {
        self.0
    }
}
