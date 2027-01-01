//! The system bar above the app. It is taller than the camera island it makes room for.

use cranpose::prelude::{EdgeInsets, composable, window_insets};

// A bar up to this height has no island to clear.
const PLAIN_BAR: f32 = 40.0;
// The free room under an island, which the buttons of a header may take.
const FREE: f32 = 10.0;

/// The safe area of the window with the room under the camera island given to the app, so headers
/// stand close to it.
#[composable]
pub(crate) fn lifted_safe_area() -> EdgeInsets {
    let safe = window_insets().safe_area;
    EdgeInsets {
        top: safe.top - (safe.top - PLAIN_BAR).clamp(0.0, FREE),
        ..safe
    }
}
