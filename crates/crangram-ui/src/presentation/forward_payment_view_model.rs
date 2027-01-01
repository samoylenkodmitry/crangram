//! Forwarding approval survives dismissal of the recipient picker.
use std::{sync::Arc, time::Duration};

use coroflow::{FlowExt, MainScope, SharingStarted, StateFlow};
use crangram_client::{ClientCommand, ForwardPayment};

use crate::data::{AppServices, TelegramRepository};

pub(crate) struct ForwardPaymentViewModel {
    telegram: TelegramRepository,
    state: StateFlow<Option<Arc<ForwardPayment>>>,
    _scope: MainScope,
}

impl ForwardPaymentViewModel {
    pub(crate) fn new(scope: MainScope, services: &AppServices) -> Self {
        let telegram = services.telegram.clone();
        let messages = telegram.messages();
        let initial = messages.value().forward_payment;
        let state = messages.map(|m| m.forward_payment).state_in(
            &scope,
            SharingStarted::while_subscribed(Duration::ZERO),
            initial,
        );
        Self {
            telegram,
            state,
            _scope: scope,
        }
    }
    pub(crate) fn state(&self) -> StateFlow<Option<Arc<ForwardPayment>>> {
        self.state.clone()
    }
    pub(crate) fn on_confirm(&self, id: i64) {
        self.telegram
            .dispatch(ClientCommand::ConfirmForwardPayment(id));
    }
    pub(crate) fn on_cancel(&self, id: i64) {
        self.telegram
            .dispatch(ClientCommand::CancelForwardPayment(id));
    }
}
