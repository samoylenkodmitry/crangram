//! Store-scoped ViewModel for notification category defaults, per-chat notification settings,
//! and custom notification exceptions (`C09`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChatId, NotifyCategory, NotifySettingsPatch, NotifySettingsState, NotifyTarget,
    model::ClientCommand,
};

use crate::data::TelegramRepository;

pub(crate) struct NotifySettingsViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl NotifySettingsViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        Self {
            telegram,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<NotifySettingsState> {
        self.telegram.notify_settings()
    }

    pub(crate) fn on_load_all(&self) {
        self.telegram
            .dispatch(ClientCommand::LoadAllNotifyCategories);
    }

    pub(crate) fn on_load_category(&self, category: NotifyCategory) {
        self.telegram
            .dispatch(ClientCommand::LoadNotifyCategory(category));
    }

    pub(crate) fn on_open_peer(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::LoadPeerNotifySettings(chat));
    }

    pub(crate) fn on_close_peer(&self) {
        self.telegram
            .dispatch(ClientCommand::ClosePeerNotifySettings);
    }

    pub(crate) fn on_update(&self, target: NotifyTarget, patch: NotifySettingsPatch) {
        self.telegram
            .dispatch(ClientCommand::UpdateNotifySettings { target, patch });
    }

    pub(crate) fn on_load_exceptions(&self, category: NotifyCategory) {
        self.telegram
            .dispatch(ClientCommand::LoadNotifyExceptions(category));
    }

    pub(crate) fn on_reset_all(&self) {
        self.telegram
            .dispatch(ClientCommand::ResetAllNotifySettings);
    }
}
