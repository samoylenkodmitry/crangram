// Store-scoped ViewModel for account data export (JSON/HTML with progress and cancellation)
// and Telegram message-history imports (E10).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{
    AccountExportOptions, ClientCommand, DataPortabilityState, HistoryImportDraft,
};

use crate::data::TelegramRepository;

pub(crate) struct DataPortabilityViewModel {
    telegram: TelegramRepository,
}

impl DataPortabilityViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<DataPortabilityState>> {
        self.telegram.data_portability()
    }

    pub(crate) fn on_start_export(&self, options: AccountExportOptions) {
        self.telegram
            .dispatch(ClientCommand::StartAccountDataExport(options));
    }

    pub(crate) fn on_cancel_export(&self) {
        self.telegram
            .dispatch(ClientCommand::CancelAccountDataExport);
    }

    pub(crate) fn on_check_import(&self, draft: HistoryImportDraft) {
        self.telegram
            .dispatch(ClientCommand::CheckHistoryImport(draft));
    }

    pub(crate) fn on_confirm_import(&self) {
        self.telegram.dispatch(ClientCommand::ConfirmHistoryImport);
    }

    pub(crate) fn on_cancel_import(&self) {
        self.telegram.dispatch(ClientCommand::CancelHistoryImport);
    }
}
