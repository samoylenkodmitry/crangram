// One system prompt may outlive the settings dialog that started it.

use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use coroflow::{Clock, FlowExt, MainScope, MutableStateFlow, StateFlow, combine3};
use crangram_client::{AppLock, IdleLock, LockAction, LockFailure, LockState};

#[derive(Clone, Copy, PartialEq, Eq)]
struct IdleWindow {
    visit: u64,
    timeout: Duration,
}

impl IdleWindow {
    fn active(
        state: LockState,
        (visit, visible): (u64, bool),
        policy: Result<IdleLock, LockFailure>,
    ) -> Option<Self> {
        if state != LockState::Open || !visible {
            return None;
        }
        // An unreadable preference must neither disable protection nor block unlock.
        let timeout = policy.unwrap_or(IdleLock::Minute).timeout()?;
        Some(Self { visit, timeout })
    }
}

struct IdleTimer {
    clock: Arc<dyn Clock>,
    deadline: Cell<Option<(Duration, Duration)>>,
}

impl IdleTimer {
    fn start(scope: &MainScope, gate: &AppLock) -> Rc<Self> {
        let timer = Rc::new(Self {
            clock: Arc::clone(scope.dispatcher().dispatcher().clock()),
            deadline: Cell::new(None),
        });
        let windows = combine3(
            gate.state(),
            gate.visits(),
            gate.idle_lock(),
            |state, visit, policy| IdleWindow::active(*state, *visit, *policy),
        )
        .distinct_until_changed();
        let gate = gate.clone();
        let running = Rc::clone(&timer);
        scope.launch(async move {
            windows
                .collect_latest(async move |window| {
                    running.deadline.set(None);
                    if let Some(window) = window {
                        running.arm(&gate, window).await;
                    }
                })
                .await;
        });
        timer
    }

    async fn arm(&self, gate: &AppLock, window: IdleWindow) {
        self.deadline.set(Some((
            self.clock.now().saturating_add(window.timeout),
            window.timeout,
        )));
        // Each wake is the actual deadline set by an unlock or an input event.
        // A drag moves that deadline without scheduling one task per sample.
        while let Some((deadline, _)) = self.deadline.get() {
            let remaining = deadline.saturating_sub(self.clock.now());
            if !remaining.is_zero() {
                coroflow::delay(remaining).await;
                continue;
            }
            self.deadline.set(None);
            if IdleWindow::active(
                gate.state().value(),
                gate.visits().value(),
                gate.idle_lock().value(),
            ) == Some(window)
            {
                gate.lock_now();
            }
        }
    }
}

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
    idle: Rc<IdleTimer>,
}

impl LockViewModel {
    pub(crate) fn new(scope: MainScope, gate: AppLock) -> Self {
        let idle = IdleTimer::start(&scope, &gate);
        Self {
            idle,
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

    pub(crate) fn idle_lock(&self) -> StateFlow<Result<IdleLock, LockFailure>> {
        self.gate.idle_lock()
    }

    pub(crate) fn on_idle_lock(&self, choice: IdleLock) {
        if self.prompt.value() != LockPrompt::Waiting {
            self.prompt.set(match self.gate.set_idle_lock(choice) {
                Ok(()) => LockPrompt::Ready,
                Err(error) => LockPrompt::Error(error),
            });
        }
    }

    pub(crate) fn on_input_activity(&self) {
        let Some((deadline, timeout)) = self.idle.deadline.get() else {
            return;
        };
        let now = self.idle.clock.now();
        if now < deadline {
            self.idle
                .deadline
                .set(Some((now.saturating_add(timeout), timeout)));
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
