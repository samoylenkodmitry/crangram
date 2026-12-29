//! Store-scoped ViewModel driving the Language & Translation Settings dialog (`C06`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{ClientCommand, ExcludedLanguageAction, TranscribeTranslateState};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct TranslationSettingsViewModel {
    telegram: TelegramRepository,
    state: StateFlow<TranscribeTranslateState>,
    _scope: MainScope,
}

impl TranslationSettingsViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            state: services.telegram.transcribe_translate(),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<TranscribeTranslateState> {
        self.state.clone()
    }

    pub(crate) fn on_set_target_language(&self, lang: String) {
        self.telegram
            .dispatch(ClientCommand::SetTranslationTargetLanguage(lang));
    }

    pub(crate) fn on_update_excluded_language(&self, lang: String, action: ExcludedLanguageAction) {
        self.telegram
            .dispatch(ClientCommand::UpdateExcludedLanguage { lang, action });
    }

    pub(crate) fn on_set_show_translate_button(&self, show: bool) {
        self.telegram
            .dispatch(ClientCommand::SetShowTranslateButton(show));
    }
}
