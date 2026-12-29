// Store-scoped ViewModel for phone number changes and explicit immediate account deletion (A10).

use coroflow::{MainScope, StateFlow};
use crangram_client::{AccountLifecycleState, ClientCommand, SensitiveText};

use crate::data::TelegramRepository;

pub(crate) struct AccountLifecycleViewModel {
    telegram: TelegramRepository,
}

impl AccountLifecycleViewModel {
    pub(crate) fn new(_scope: MainScope, telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<AccountLifecycleState> {
        self.telegram.account_lifecycle()
    }

    pub(crate) fn on_send_change_phone_code(&self, phone_number: String) {
        self.telegram
            .dispatch(ClientCommand::SendChangePhoneCode { phone_number });
    }

    pub(crate) fn on_resend_change_phone_code(&self) {
        self.telegram.dispatch(ClientCommand::ResendChangePhoneCode);
    }

    pub(crate) fn on_cancel_change_phone_code(&self) {
        self.telegram.dispatch(ClientCommand::CancelChangePhoneCode);
    }

    pub(crate) fn on_confirm_change_phone(&self, code: String) {
        self.telegram.dispatch(ClientCommand::ConfirmChangePhone {
            code: SensitiveText::new(code),
        });
    }

    pub(crate) fn on_delete_account(
        &self,
        confirmation_phrase: String,
        reason: String,
        password: String,
    ) {
        let password = if password.is_empty() {
            None
        } else {
            Some(SensitiveText::new(password))
        };
        self.telegram.dispatch(ClientCommand::DeleteAccount {
            confirmation_phrase,
            reason,
            password,
        });
    }
}
