// ViewModel for multi-account switching, cancelable onboarding, and independent per-account sign-out (`A05`).

use coroflow::StateFlow;
use crangram_client::{AccountKey, AccountsState, ClientCommand};

use crate::data::TelegramRepository;

pub(crate) struct AccountsViewModel {
    telegram: TelegramRepository,
}

impl AccountsViewModel {
    pub(crate) fn new(telegram: TelegramRepository) -> Self {
        Self { telegram }
    }

    pub(crate) fn state(&self) -> StateFlow<AccountsState> {
        self.telegram.accounts()
    }

    pub(crate) fn on_switch_account(&self, key: AccountKey) {
        self.telegram.dispatch(ClientCommand::SwitchAccount(key));
    }

    pub(crate) fn on_start_add_account(&self) {
        self.telegram.dispatch(ClientCommand::StartAddAccount);
    }

    pub(crate) fn on_sign_out_account(&self, key: AccountKey) {
        self.telegram.dispatch(ClientCommand::SignOutAccount(key));
    }
}
