//! Off-by-default preview entry point for headless UI screenshot rendering.

use std::{rc::Rc, sync::Arc};

use coroflow::{MutableStateFlow, StateFlow};
use crangram_client::{
    client::{DispatchFeedback, storage_usage::StorageUsage},
    model::{AppSnapshot, ClientCommand},
};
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

/// A local send receipt for an offline preview of live location sharing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PreviewLocation {
    /// Recipient of the confirmed share.
    pub chat: crangram_client::ChatId,
    /// Message ID from Telegram.
    pub message_id: i64,
    /// Original server date in Unix seconds.
    pub sent: i64,
    /// End of the share in Unix seconds, or no deadline.
    pub expires: Option<i64>,
}

type CommandFeedback = Rc<dyn Fn(&ClientCommand) -> DispatchFeedback>;

/// Optional observer for commands emitted by the offline preview.
/// Install it under the unit key in the surrounding view model store.
#[derive(Clone)]
pub struct PreviewCommands {
    observer: Option<Rc<dyn Fn(ClientCommand)>>,
    feedback: Option<CommandFeedback>,
    pub(crate) app_lock: Option<crangram_client::AppLock>,
    pub(crate) locations: Option<StateFlow<Vec<PreviewLocation>>>,
    pub(crate) snapshots: Option<StateFlow<AppSnapshot>>,
    pub(crate) storage: Option<StateFlow<Arc<StorageUsage>>>,
    pub(crate) glass: MutableStateFlow<String>,
    pub(crate) appearance: MutableStateFlow<String>,
}

impl Default for PreviewCommands {
    fn default() -> Self {
        Self {
            observer: None,
            feedback: None,
            app_lock: None,
            snapshots: None,
            locations: None,
            storage: None,
            glass: MutableStateFlow::new(String::new()),
            appearance: MutableStateFlow::new(String::new()),
        }
    }
}

impl PreviewCommands {
    /// Observes user actions without connecting to Telegram.
    pub fn new(record: impl Fn(ClientCommand) + 'static) -> Self {
        Self {
            observer: Some(Rc::new(record)),
            ..Self::default()
        }
    }

    /// Installs a device lock backed by the test host. The default preview never opens a prompt.
    #[must_use]
    pub fn with_app_lock(mut self, gate: crangram_client::AppLock) -> Self {
        self.app_lock = Some(gate);
        self
    }

    /// Supplies local measurements on each request without opening the host cache.
    #[must_use]
    pub fn with_storage_usage(mut self, usage: StateFlow<Arc<StorageUsage>>) -> Self {
        self.storage = Some(usage);
        self
    }

    /// Supplies confirmed shares independent of the visible conversation.
    #[must_use]
    pub fn with_live_shares(mut self, locations: StateFlow<Vec<PreviewLocation>>) -> Self {
        self.locations = Some(locations);
        self
    }

    /// Publishes offline server updates through the same repository flows as live chat.
    #[must_use]
    pub fn with_snapshots(mut self, snapshots: StateFlow<AppSnapshot>) -> Self {
        self.snapshots = Some(snapshots);
        self
    }

    /// Reads the saved glass settings from `glass` and saves them there. Each line is
    /// `surface.knob = value`. Without this call a preview starts with the shipped glass.
    #[must_use]
    pub fn with_glass(mut self, glass: MutableStateFlow<String>) -> Self {
        self.glass = glass;
        self
    }

    /// Reads the saved look of the app from `appearance` and saves it there. The text names the
    /// material behind the glass and the colour of the glass, for example `backdrop = marble`
    /// and `tint = rose` on two lines.
    #[must_use]
    pub fn with_appearance(mut self, appearance: MutableStateFlow<String>) -> Self {
        self.appearance = appearance;
        self
    }

    /// Returns custom dispatch feedback for preview tests exercising rejected commands.
    #[must_use]
    pub fn with_feedback(
        mut self,
        feedback: impl Fn(&ClientCommand) -> DispatchFeedback + 'static,
    ) -> Self {
        self.feedback = Some(Rc::new(feedback));
        self
    }

    pub(crate) fn record(&self, command: ClientCommand) -> DispatchFeedback {
        let result = self
            .feedback
            .as_ref()
            .map_or(DispatchFeedback::Handled, |check| check(&command));
        if let Some(record) = &self.observer {
            record(command);
        }
        result
    }
}
