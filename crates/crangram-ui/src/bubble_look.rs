// The measures of a chat under each glass.

use crate::live_glass::is_clear;

/// The sizes of a message in dp. Clear glass shapes a bubble like a drop of water, with large text
/// and the time beside the last line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BubbleLook {
    pub(crate) text: f32,
    pub(crate) name: f32,
    pub(crate) time: f32,
    pub(crate) ticks: f32,
    pub(crate) corner: f32,
    /// The corner that points at the sender, or that meets the message before.
    pub(crate) join: f32,
    pub(crate) side: f32,
    pub(crate) over: f32,
    /// The room between the lines of a bubble.
    pub(crate) line_gap: f32,
    pub(crate) avatar: f32,
    /// The room between two messages of one sender, and before a new sender.
    pub(crate) gaps: [f32; 2],
    pub(crate) is_drop: bool,
}

impl BubbleLook {
    pub(crate) fn current() -> Self {
        if is_clear() { Self::DROP } else { Self::SHEET }
    }

    const DROP: Self = Self {
        text: 18.0,
        name: 18.0,
        time: 15.5,
        ticks: 22.0,
        corner: 46.0,
        join: 46.0,
        side: 22.0,
        over: 18.0,
        line_gap: 1.0,
        avatar: 64.0,
        gaps: [0.0, 4.0],
        is_drop: true,
    };

    const SHEET: Self = Self {
        text: 14.0,
        name: 12.5,
        time: 10.5,
        ticks: 12.0,
        corner: 16.0,
        join: 4.0,
        side: 12.0,
        over: 7.0,
        line_gap: 4.0,
        avatar: 32.0,
        gaps: [2.0, 6.0],
        is_drop: false,
    };

    /// The widest bubble in a chat of `width`.
    pub(crate) fn widest(self, width: f32) -> f32 {
        if self.is_drop {
            (width * 0.77).clamp(200.0, 520.0)
        } else {
            (width * 0.75).clamp(210.0, 500.0)
        }
    }

    /// The widest bubble beside a picture or a button. A drop takes the room that is there.
    pub(crate) fn widest_beside_avatar(self, widest: f32) -> f32 {
        if self.is_drop {
            widest
        } else {
            (widest - 40.0).max(180.0)
        }
    }

    pub(crate) fn gap_before(self, grouped_with_prev: bool) -> f32 {
        let [within, between] = self.gaps;
        if grouped_with_prev { within } else { between }
    }
}
