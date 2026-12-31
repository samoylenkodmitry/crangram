// Pure-Rust ViewModel for AI text editing (L1132) and post/article summarization (L1133).

use std::sync::Arc;

use coroflow::{MainScope, StateFlow};
use crangram_client::{AiAssistState, AiEditRequest, ClientCommand, SummaryViewMode};

use crate::data::TelegramRepository;

pub(crate) struct AiAssistViewModel {
    telegram: TelegramRepository,
    state: StateFlow<Arc<AiAssistState>>,
    _scope: MainScope,
}

impl AiAssistViewModel {
    pub(crate) fn new(scope: MainScope, telegram: TelegramRepository) -> Self {
        let state = telegram.ai_assist();
        Self {
            telegram,
            state,
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<Arc<AiAssistState>> {
        self.state.clone()
    }

    pub(crate) fn on_close_editor(&self) {
        self.telegram.dispatch(ClientCommand::CloseAiTextEditor);
    }

    pub(crate) fn on_run_edit(&self, request: AiEditRequest) {
        self.telegram
            .dispatch(ClientCommand::RunAiTextEdit(request));
    }

    pub(crate) fn on_cancel_edit(&self) {
        self.telegram.dispatch(ClientCommand::CancelAiTextEdit);
    }

    pub(crate) fn on_close_summary(&self) {
        self.telegram.dispatch(ClientCommand::CloseTextSummary);
    }

    pub(crate) fn on_run_summary(&self, to_lang: Option<String>, tone: Option<String>) {
        self.telegram
            .dispatch(ClientCommand::RunTextSummary { to_lang, tone });
    }

    pub(crate) fn on_set_summary_view(&self, mode: SummaryViewMode) {
        self.telegram
            .dispatch(ClientCommand::SetSummaryViewMode(mode));
    }
}
