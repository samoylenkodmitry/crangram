// Store-scoped ViewModel for Settings -> Passkeys (`A04`).

use coroflow::{MainScope, StateFlow};
use crangram_client::{ClientCommand, PasskeyRegistrationCredential, PasskeysState};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct PasskeysViewModel {
    telegram: TelegramRepository,
    _scope: MainScope,
}

impl PasskeysViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        Self {
            telegram: services.telegram.clone(),
            _scope: scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<PasskeysState> {
        self.telegram.passkeys()
    }

    pub(crate) fn on_refresh(&self) {
        self.telegram.dispatch(ClientCommand::LoadPasskeys);
    }

    pub(crate) fn on_init_registration(&self) {
        self.telegram
            .dispatch(ClientCommand::InitPasskeyRegistration);
    }

    pub(crate) fn on_register(&self, credential: PasskeyRegistrationCredential) {
        self.telegram
            .dispatch(ClientCommand::RegisterPasskey(credential));
    }

    pub(crate) fn on_cancel_registration(&self) {
        self.telegram
            .dispatch(ClientCommand::CancelPasskeyRegistration);
    }

    pub(crate) fn on_delete(&self, id: String) {
        self.telegram.dispatch(ClientCommand::DeletePasskey { id });
    }
}
