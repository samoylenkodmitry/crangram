// Root one-shot event bus coordinating overlays, chat dismissal, and search focus across ViewModels.

use coroflow::{MutableSharedFlow, SharedFlow};
use crangram_client::{ChatId, DiscussionTarget};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachmentKind {
    Photo,
    File,
}

const EVENT_BUFFER: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppEvent {
    PickAttachment(ChatId, AttachmentKind),
    PickDiscussionAttachment {
        target: DiscussionTarget,
        kind: AttachmentKind,
        reply_to_id: Option<i64>,
    },
    OpenSettings,
    OpenNewChat {
        highlight_secret: bool,
    },
    OpenSecretSheet,
    CloseActiveChat,
    FocusSearch,
    SearchInChat(ChatId),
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
