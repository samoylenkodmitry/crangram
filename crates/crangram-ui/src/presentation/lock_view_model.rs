// One system prompt may outlive the settings dialog that started it.

use coroflow::{MainScope, MutableStateFlow, StateFlow};
use crangram_client::{AppLock, LockAction, LockFailure, LockState};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LockPrompt {
    Ready,
    Waiting,
    Error(LockFailure),
}

pub(crate) struct LockViewModel {
    gate: AppLock,
    prompt: MutableStateFlow<LockPrompt>,
    scope: MainScope,
}

impl LockViewModel {
    pub(crate) fn new(scope: MainScope, gate: AppLock) -> Self {
        Self {
            gate,
            prompt: MutableStateFlow::new(LockPrompt::Ready),
            scope,
        }
    }

    pub(crate) fn state(&self) -> StateFlow<LockState> {
        self.gate.state()
    }

    pub(crate) fn pin_configured(&self) -> StateFlow<bool> {
        self.gate.pin_configured()
    }

    pub(crate) fn prompt(&self) -> StateFlow<LockPrompt> {
        self.prompt.as_state_flow()
    }

    pub(crate) fn on_confirm(&self, action: LockAction) {
        if self.prompt.value() == LockPrompt::Waiting {
            return;
        }
        self.prompt.set(LockPrompt::Waiting);
        let prompt = self.prompt.clone();
        let gate = self.gate.clone();
        self.scope.launch(async move {
            let result = gate.confirm(action).await;
            prompt.set(match result {
                Ok(()) | Err(LockFailure::Cancelled) => LockPrompt::Ready,
                Err(error) => LockPrompt::Error(error),
            });
        });
    }

    pub(crate) fn on_unlock_with_pin(&self, pin: &str) -> bool {
        if self.prompt.value() == LockPrompt::Waiting {
            return false;
        }
        match self.gate.unlock_with_pin(pin) {
            Ok(()) => {
                self.prompt.set(LockPrompt::Ready);
                true
            }
            Err(error) => {
                self.prompt.set(LockPrompt::Error(error));
                false
            }
        }
    }

    pub(crate) fn on_set_pin(&self, current_pin: Option<&str>, new_pin: &str) -> bool {
        if self.prompt.value() == LockPrompt::Waiting {
            return false;
        }
        match self.gate.set_pin(current_pin, new_pin) {
            Ok(()) => {
                self.prompt.set(LockPrompt::Ready);
                true
            }
            Err(error) => {
                self.prompt.set(LockPrompt::Error(error));
                false
            }
        }
    }

    pub(crate) fn on_remove_pin(&self, current_pin: &str) -> bool {
        if self.prompt.value() == LockPrompt::Waiting {
            return false;
        }
        match self.gate.remove_pin(current_pin) {
            Ok(()) => {
                self.prompt.set(LockPrompt::Ready);
                true
            }
            Err(error) => {
                self.prompt.set(LockPrompt::Error(error));
                false
            }
        }
    }

    pub(crate) fn on_lock_now(&self) {
        if self.prompt.value() != LockPrompt::Waiting {
            self.prompt.set(LockPrompt::Ready);
            self.gate.lock_now();
        }
    }

    pub(crate) fn on_retry(&self) {
        self.gate.retry();
    }
}
