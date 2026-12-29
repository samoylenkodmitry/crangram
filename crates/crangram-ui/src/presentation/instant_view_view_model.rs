//! Store-scoped ViewModel driving the Telegram Instant View reader modal (`B09`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{ClientCommand, InstantViewState};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct InstantViewViewModel {
    telegram: TelegramRepository,
    state: StateFlow<InstantViewState>,
}

impl InstantViewViewModel {
    pub(crate) fn new(_scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            state: services.telegram.instant_view(),
        }
    }

    pub(crate) fn state(&self) -> StateFlow<InstantViewState> {
        self.state.clone()
    }

    pub(crate) fn on_open(&self, url: String, page_id: Option<i64>, anchor: Option<String>) {
        self.telegram.dispatch(ClientCommand::OpenInstantView {
            url,
            page_id,
            anchor,
        });
    }

    pub(crate) fn on_retry(&self, url: String) {
        self.telegram
            .dispatch(ClientCommand::RetryInstantView { url });
    }

    pub(crate) fn on_back(&self) {
        self.telegram.dispatch(ClientCommand::InstantViewBack);
    }

    pub(crate) fn on_jump_anchor(&self, anchor: String) {
        self.telegram
            .dispatch(ClientCommand::InstantViewJumpAnchor { anchor });
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseInstantView);
    }
}
