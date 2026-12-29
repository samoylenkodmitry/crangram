//! Store-scoped ViewModel for Settings -> Two-Step Verification (`A03`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{ClientCommand, TwoStepPasswordDraft, TwoStepState};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct TwoStepViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl TwoStepViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<TwoStepState> {
        self.telegram.two_step()
    }

    pub(crate) fn on_refresh(&self) {
        self.telegram.dispatch(ClientCommand::LoadTwoStepSettings);
    }

    pub(crate) fn on_save_password(&self, draft: TwoStepPasswordDraft) {
        self.telegram
            .dispatch(ClientCommand::SaveTwoStepPassword(draft));
    }

    pub(crate) fn on_disable_password(&self, current_password: String) {
        self.telegram
            .dispatch(ClientCommand::DisableTwoStepPassword {
                current_password: current_password.into(),
            });
    }

    pub(crate) fn on_update_recovery_email(&self, current_password: Option<String>, email: String) {
        self.telegram
            .dispatch(ClientCommand::UpdateTwoStepRecoveryEmail {
                current_password: current_password.map(Into::into),
                email,
            });
    }

    pub(crate) fn on_confirm_email(&self, code: String) {
        self.telegram
            .dispatch(ClientCommand::ConfirmTwoStepEmail { code: code.into() });
    }

    pub(crate) fn on_resend_email(&self) {
        self.telegram.dispatch(ClientCommand::ResendTwoStepEmail);
    }

    pub(crate) fn on_cancel_email(&self) {
        self.telegram.dispatch(ClientCommand::CancelTwoStepEmail);
    }
}
