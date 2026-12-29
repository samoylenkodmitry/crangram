//! Profile tabs and paging for one open profile.
use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{ChatId, ClientCommand, SharedMediaTab};

use crate::data::TelegramRepository;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InfoTabMode {
    Shared,
    Members,
}

pub(crate) struct SharedMediaViewModel {
    _scope: MainScope,
    chat: ChatId,
    telegram: TelegramRepository,
    mode: MutableStateFlow<InfoTabMode>,
}

impl SharedMediaViewModel {
    pub(crate) fn new(scope: MainScope, chat: ChatId, telegram: TelegramRepository) -> Self {
        Self {
            _scope: scope,
            chat,
            telegram,
            mode: MutableStateFlow::new(InfoTabMode::Shared),
        }
    }

    pub(crate) fn mode(&self) -> StateFlow<InfoTabMode> {
        self.mode.as_state_flow()
    }

    pub(crate) fn on_members(&self) {
        self.mode.set(InfoTabMode::Members);
    }

    pub(crate) fn on_tab(&self, tab: SharedMediaTab) {
        self.mode.set(InfoTabMode::Shared);
        self.telegram.dispatch(ClientCommand::LoadSharedMedia {
            chat: self.chat,
            tab,
        });
    }

    pub(crate) fn on_more(&self, tab: SharedMediaTab) {
        if self.mode.value() == InfoTabMode::Shared {
            self.telegram.dispatch(ClientCommand::LoadOlderSharedMedia {
                chat: self.chat,
                tab,
            });
        }
    }
}
