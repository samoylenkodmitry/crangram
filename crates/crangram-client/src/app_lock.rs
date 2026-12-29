//! A device-local gate for the entire client. Only the opt-in bit survives a restart.

use std::sync::Arc;

use coroflow::{FlowExt, MutableStateFlow, StateFlow};
use cranpose_services::{
    DeviceAuthOutcome, LifecycleObserver, LifecycleState, authenticate_device_owner,
    current_lifecycle_state, observe_lifecycle,
};

use crate::storage;

/// Access to the local interface, independent of Telegram authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockState {
    /// The owner has not enabled the gate.
    Disabled,
    /// The owner authenticated during the current foreground visit.
    Open,
    /// The next visit needs a system prompt.
    Locked,
    /// The client cannot tell whether the owner enabled the gate.
    ReadError,
}

impl LockState {
    /// Whether the shell may display private content.
    pub fn admits_content(self) -> bool {
        matches!(self, Self::Disabled | Self::Open)
    }

    fn load() -> Self {
        match storage::load_app_lock() {
            Ok(false) => Self::Disabled,
            Ok(true) => Self::Locked,
            Err(_) => Self::ReadError,
        }
    }
}

/// A change that requires a fresh prompt from the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockAction {
    /// Confirm that the owner can authenticate before enabling the gate.
    Enable,
    /// Allow access until the next loss of focus.
    Unlock,
    /// Remove the local gate after an additional owner check.
    Disable,
}

/// A prompt result that did not grant the requested change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockFailure {
    /// The owner dismissed the prompt or left the app.
    Cancelled,
    /// The system refused authentication.
    Failed,
    /// The system cannot ask the owner at present.
    Unavailable,
    /// The preference could not be saved.
    Storage,
}

/// Shared local access state for the UI and local notifications.
#[derive(Clone)]
pub struct AppLock {
    state: MutableStateFlow<LockState>,
    _observer: Arc<LifecycleObserver>,
}

impl AppLock {
    /// Loads the persisted policy before any private screen can appear.
    pub fn restore() -> Self {
        let state = MutableStateFlow::new(LockState::load());
        let gate = state.clone();
        // Capture the edge even when the renderer suspends before the next frame.
        let observer = observe_lifecycle(move |event| {
            if matches!(
                event.to,
                LifecycleState::Paused | LifecycleState::Stopped | LifecycleState::Destroyed
            ) {
                gate.compare_and_set(&LockState::Open, LockState::Locked);
            }
        });
        Self {
            state,
            _observer: Arc::new(observer),
        }
    }

    /// Observes the current access policy, including changes while the UI is suspended.
    pub fn state(&self) -> StateFlow<LockState> {
        self.state.as_state_flow()
    }

    /// Re-reads a preference after a temporary storage failure.
    pub fn retry(&self) {
        if self.state.value() == LockState::ReadError {
            self.state.set(LockState::load());
        }
    }

    /// Locks immediately if the owner has enabled app lock.
    pub fn lock_now(&self) {
        self.state
            .compare_and_set(&LockState::Open, LockState::Locked);
    }

    /// Requests a system owner check. No credential enters the application.
    pub async fn confirm(&self, action: LockAction) -> Result<(), LockFailure> {
        let (required, reason) = match action {
            LockAction::Enable => (LockState::Disabled, "Turn on CranGram app lock"),
            LockAction::Disable => (LockState::Open, "Turn off CranGram app lock"),
            LockAction::Unlock => (LockState::Locked, "Unlock CranGram"),
        };
        if self.state.value() != required || current_lifecycle_state() != LifecycleState::Resumed {
            return Err(LockFailure::Cancelled);
        }
        match authenticate_device_owner(reason).await {
            DeviceAuthOutcome::Cancelled => return Err(LockFailure::Cancelled),
            DeviceAuthOutcome::Failed => return Err(LockFailure::Failed),
            DeviceAuthOutcome::Unavailable => return Err(LockFailure::Unavailable),
            DeviceAuthOutcome::Unlocked => {}
        }
        if !foreground_after_prompt().await {
            return Err(LockFailure::Cancelled);
        }
        match action {
            LockAction::Unlock => {
                self.state
                    .compare_and_set(&LockState::Locked, LockState::Open);
            }
            LockAction::Enable | LockAction::Disable => {
                let enable = action == LockAction::Enable;
                storage::save_app_lock(enable).map_err(|_| LockFailure::Storage)?;
                self.state.set(if enable {
                    LockState::Open
                } else {
                    LockState::Disabled
                });
            }
        }
        Ok(())
    }

    pub(crate) fn admits_content(&self) -> bool {
        self.state.value().admits_content()
    }

    pub(crate) fn hides_alerts(&self) -> bool {
        self.state.value() != LockState::Disabled
    }
}

// A system dialog can finish before the app receives its resume event. Only
// the next foreground visit after that dialog may accept the answer.
async fn foreground_after_prompt() -> bool {
    if current_lifecycle_state() != LifecycleState::Paused {
        return current_lifecycle_state() == LifecycleState::Resumed;
    }
    let result = MutableStateFlow::new(None);
    let next = result.clone();
    let _observer = observe_lifecycle(move |event| {
        if event.to != LifecycleState::Paused {
            next.compare_and_set(&None, Some(event.to));
        }
    });
    let current = current_lifecycle_state();
    if current != LifecycleState::Paused {
        result.compare_and_set(&None, Some(current));
    }
    result
        .as_state_flow()
        .filter_map(|state| state)
        .first()
        .await
        == Some(LifecycleState::Resumed)
        && current_lifecycle_state() == LifecycleState::Resumed
}
