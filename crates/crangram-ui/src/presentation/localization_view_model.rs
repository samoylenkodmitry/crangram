// Pure-Rust ViewModel for application language switching, Telegram langpacks,
// clock format, and RTL/BiDi localization state (X01).

use coroflow::{MainScope, StateFlow};
use crangram_client::{ClientCommand, ClockFormat, LocalizationState};

use crate::data::TelegramRepository;

pub(crate) struct LocalizationViewModel {
    telegram: TelegramRepository,
    state: StateFlow<LocalizationState>,
    _scope: MainScope,
}

impl LocalizationViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let state = telegram.localization();
        Self {
            telegram,
            state,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<LocalizationState> {
        self.state.clone()
    }

    pub(crate) fn on_load_languages(&self) {
        self.telegram.dispatch(ClientCommand::LoadLanguages);
    }

    pub(crate) fn on_select_language(&self, lang_code: String) {
        self.telegram
            .dispatch(ClientCommand::SelectLanguage { lang_code });
    }

    pub(crate) fn on_refresh_pack(&self) {
        self.telegram.dispatch(ClientCommand::RefreshLangPack);
    }

    pub(crate) fn on_set_clock_format(&self, format: ClockFormat) {
        self.telegram
            .dispatch(ClientCommand::SetClockFormat(format));
    }
}
