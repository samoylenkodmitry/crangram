//! Off-by-default preview entry point for headless UI screenshot rendering.

use crangram_client::model::AppSnapshot;
use cranpose::prelude::composable;

/// Initial modal/overlay presentation flags for [`CrangramPreview`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewOverlays {
    /// Whether the settings dialog starts open.
    pub show_settings: bool,
    /// Whether the secret chat verification sheet starts open.
    pub show_secret_sheet: bool,
    /// Whether an active VoIP call renders as a minimized banner instead of full-screen.
    pub call_minimized: bool,
}

/// Renders an immutable [`AppSnapshot`] through the production CranGram UI tree without networking.
#[composable]
pub fn CrangramPreview(snapshot: AppSnapshot, overlays: PreviewOverlays) {
    crate::app::render_snapshot_preview(snapshot, overlays);
}
