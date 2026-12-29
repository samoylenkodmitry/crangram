// Store-scoped ViewModel for the channel/supergroup admin event log and antispam settings (G07).

use coroflow::{MainScope, StateFlow};
use crangram_client::{AdminLogFilter, AdminLogState, ChatId, ClientCommand};

use crate::data::TelegramRepository;

pub(crate) struct AdminLogViewModel {
    telegram: TelegramRepository,
}

impl AdminLogViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<AdminLogState> {
        self.telegram.admin_log()
    }

    pub(crate) fn on_open_or_filter(
        &self,
        chat: ChatId,
        query: String,
        filter: AdminLogFilter,
        admin_ids: Vec<i64>,
    ) {
        self.telegram.dispatch(ClientCommand::OpenAdminLog {
            chat,
            query,
            filter,
            admin_ids,
        });
    }

    pub(crate) fn on_load_more(&self, chat: ChatId) {
        self.telegram
            .dispatch(ClientCommand::LoadMoreAdminLog { chat });
    }

    pub(crate) fn on_close(&self) {
        self.telegram.dispatch(ClientCommand::CloseAdminLog);
    }

    pub(crate) fn on_enable_antispam(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::SetChannelAntiSpam {
            chat,
            enabled: true,
        });
    }

    pub(crate) fn on_disable_antispam(&self, chat: ChatId) {
        self.telegram.dispatch(ClientCommand::SetChannelAntiSpam {
            chat,
            enabled: false,
        });
    }

    pub(crate) fn on_report_false_positive(&self, chat: ChatId, msg_id: i32) {
        self.telegram
            .dispatch(ClientCommand::ReportAntiSpamFalsePositive { chat, msg_id });
    }
}
