//! Store-scoped ViewModel for notification category defaults, per-chat notification settings,
//! custom notification exceptions, and custom notification sounds (`C09`, `C10`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    ChatId, NotifyCategory, NotifySettingsPatch, NotifySettingsState, NotifyTarget,
    ReactionsNotifyConfig, RingtoneSaveAction, model::ClientCommand,
};

use crate::data::{DialogsSlice, TelegramRepository};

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

    pub(crate) fn dialogs(&self) -> StateFlow<DialogsSlice> {
        self.telegram.dialogs()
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

    pub(crate) fn on_reset_peer_exception(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::ResetPeerNotifyException(chat));
    }

    pub(crate) fn on_reset_all(&self) {
        self.telegram
            .dispatch(ClientCommand::ResetAllNotifySettings);
    }

    pub(crate) fn on_load_reactions(&self) {
        self.telegram
            .dispatch(ClientCommand::LoadReactionsNotifySettings);
    }

    pub(crate) fn on_update_reactions(&self, config: ReactionsNotifyConfig) {
        self.telegram
            .dispatch(ClientCommand::UpdateReactionsNotifySettings(config));
    }

    pub(crate) fn on_install_ringtone(&self, id: i64) {
        self.telegram.dispatch(ClientCommand::InstallRingtone(id));
    }

    pub(crate) fn on_load_ringtones(&self) {
        self.telegram.dispatch(ClientCommand::LoadSavedRingtones);
    }

    pub(crate) fn on_save_ringtone(
        &self,
        id: i64,
        access_hash: i64,
        file_reference: Vec<u8>,
        action: RingtoneSaveAction,
    ) {
        self.telegram.dispatch(ClientCommand::SaveRingtone {
            id,
            access_hash,
            file_reference,
            action,
        });
    }
}
