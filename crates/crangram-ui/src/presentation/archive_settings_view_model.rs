//! Store-scoped ViewModel for configurable archive behavior settings (`D04`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{ArchiveBehaviorPatch, ArchiveSettingsState, model::ClientCommand};

use crate::data::TelegramRepository;

pub(crate) struct ArchiveSettingsViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl ArchiveSettingsViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        Self {
            telegram,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<ArchiveSettingsState> {
        self.telegram.archive_settings()
    }

    pub(crate) fn on_load(&self) {
        self.telegram.dispatch(ClientCommand::LoadArchiveSettings);
    }

    pub(crate) fn on_update(&self, patch: ArchiveBehaviorPatch) {
        self.telegram
            .dispatch(ClientCommand::UpdateArchiveSettings(patch));
    }
}
