//! Off-by-default preview entry point for headless UI screenshot rendering.

use std::rc::Rc;

use coroflow::StateFlow;
use crangram_client::model::{AppSnapshot, ClientCommand};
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

/// Optional observer for commands emitted by the offline preview.
/// Install it under the unit key in the surrounding view model store.
#[derive(Clone, Default)]
pub struct PreviewCommands {
    observer: Option<Rc<dyn Fn(ClientCommand)>>,
    pub(crate) snapshots: Option<StateFlow<AppSnapshot>>,
}

impl PreviewCommands {
    /// Observes user actions without connecting to Telegram.
    pub fn new(record: impl Fn(ClientCommand) + 'static) -> Self {
        Self {
            observer: Some(Rc::new(record)),
            snapshots: None,
        }
    }

    /// Publishes offline server updates through the same repository flows as live chat.
    #[must_use]
    pub fn with_snapshots(mut self, snapshots: StateFlow<AppSnapshot>) -> Self {
        self.snapshots = Some(snapshots);
        self
    }

    pub(crate) fn record(&self, command: ClientCommand) {
        if let Some(record) = &self.observer {
            record(command);
        }
    }
}
