//! Taps on a large area that show no press. The light of a press would flash the whole screen.

use cranpose::prelude::{Indication, Modifier, Point};

/// Adds taps with no press to a modifier.
pub(crate) trait QuietTap {
    /// Calls `on_tap` for a tap on the area.
    fn quiet_tap(self, on_tap: impl Fn(Point) + 'static) -> Self;

    /// Keeps a tap on a sheet from what lies under it.
    fn keep_taps(self) -> Self;
}

impl QuietTap for Modifier {
    fn quiet_tap(self, on_tap: impl Fn(Point) + 'static) -> Self {
        self.clickable_with_indication(Indication::NONE, on_tap)
    }

    fn keep_taps(self) -> Self {
        self.quiet_tap(|_| {})
    }
}
