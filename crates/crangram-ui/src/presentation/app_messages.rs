// Root one-shot event bus coordinating overlays, chat dismissal, and search focus across ViewModels.

use coroflow::{MutableSharedFlow, SharedFlow};

const EVENT_BUFFER: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppEvent {
    OpenSettings,
    OpenNewChat { highlight_secret: bool },
    OpenSecretSheet,
    CloseActiveChat,
    FocusSearch,
    SearchQuery(String),
}

pub(crate) struct AppMessages {
    events: MutableSharedFlow<AppEvent>,
}

impl Default for AppMessages {
    fn default() -> Self {
        Self {
            events: MutableSharedFlow::new(0, EVENT_BUFFER),
        }
    }
}

impl AppMessages {
    pub(crate) fn events(&self) -> SharedFlow<AppEvent> {
        self.events.as_shared_flow()
    }

    pub(crate) fn send(&self, event: AppEvent) {
        let _ = self.events.try_emit(event);
    }
}
