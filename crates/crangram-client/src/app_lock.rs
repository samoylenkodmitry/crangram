//! A device-local gate for the entire client supporting both OS biometrics/device
//! credentials and an optional app-only PBKDF2-HMAC-SHA256 passcode PIN.

use std::sync::Arc;

use coroflow::{FlowExt, MutableStateFlow, StateFlow};
use crangram_crypto::{constant_time_eq, pbkdf2_hmac_sha256};
use cranpose_services::{
    DeviceAuthOutcome, LifecycleObserver, LifecycleState, authenticate_device_owner,
    current_lifecycle_state, fill_random, observe_lifecycle,
};

use crate::{
    IdleLock,
    storage::{self, AppLockRecord},
};

const PIN_MIN_CHARS: usize = 4;
const PIN_MAX_CHARS: usize = 32;
const PIN_PBKDF2_ITERATIONS: u32 = 100_000;

/// Access to the local interface, independent of Telegram authorization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockState {
    /// The owner has not enabled the gate.
    Disabled,
    /// The owner authenticated during the current foreground visit.
    Open,
    /// The next visit needs a system prompt or the local passcode PIN.
    Locked,
    /// The client cannot tell whether the owner enabled the gate.
    ReadError,
}

impl LockState {
    /// Whether the shell may display private content.
    pub fn admits_content(self) -> bool {
        matches!(self, Self::Disabled | Self::Open)
    }

    /// Alerts can outlive an unlocked visit, so the policy also covers an open gate.
    pub fn hides_alerts(self) -> bool {
        self != Self::Disabled
    }

    fn load_pair() -> (Self, bool) {
        match storage::load_app_lock_record() {
            Ok(AppLockRecord::Off) => (Self::Disabled, false),
            Ok(AppLockRecord::DeviceOnly) => (Self::Locked, false),
            Ok(AppLockRecord::Pin { .. }) => (Self::Locked, true),
            Err(_) => (Self::ReadError, false),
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

/// A prompt or passcode check result that did not grant the requested change.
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
    /// The supplied passcode did not meet the length rule (`4..=32` characters).
    InvalidPin,
    /// The supplied passcode did not match the stored local PIN hash.
    WrongPin,
}

/// Identifies an unlocked session across a system picker's normal suspension.
/// A lock or the end of the signed-in session invalidates every prior grant.
#[derive(Clone, Debug, Eq)]
pub struct ContentAccess(Arc<()>);

impl ContentAccess {
    fn new() -> Self {
        Self(Arc::new(()))
    }
}

impl PartialEq for ContentAccess {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

// Keep a lease across suspension. A composition can stop before it draws the lock screen.
struct LockCapture {
    lease: std::sync::Mutex<Option<cranpose_services::ScreenProtectionLease>>,
    access: MutableStateFlow<Option<ContentAccess>>,
}

impl LockCapture {
    fn lock(&self, gate: &MutableStateFlow<LockState>) -> bool {
        if gate.value() != LockState::Open {
            return false;
        }
        let lease = cranpose_services::acquire_screen_protection();
        // Invalidate prior requests before a synchronous observer can unlock.
        self.access.set(None);
        let locked = gate.compare_and_set(&LockState::Open, LockState::Locked);
        self.access.set(Some(ContentAccess::new()));
        if locked {
            let previous = self
                .lease
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(lease);
            drop(previous);
            // A synchronous state observer may already have reopened the gate.
            self.release_if_open(gate);
            return true;
        }
        false
    }

    fn release_if_open(&self, gate: &MutableStateFlow<LockState>) {
        let mut active = self
            .lease
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if gate.value().admits_content() {
            let lease = active.take();
            drop(active);
            // The platform can dispatch another lifecycle event during release.
            drop(lease);
        }
    }
}

/// Shared local access state for the UI and local notifications.
#[derive(Clone)]
pub struct AppLock {
    state: MutableStateFlow<LockState>,
    pin_configured: MutableStateFlow<bool>,
    idle_lock: MutableStateFlow<Result<IdleLock, LockFailure>>,
    capture: Arc<LockCapture>,
    visits: MutableStateFlow<(u64, bool)>,
    _observer: Arc<LifecycleObserver>,
}

impl AppLock {
    /// Loads the persisted policy before any private screen can appear.
    pub fn restore() -> Self {
        let (initial_state, has_pin) = LockState::load_pair();
        let state = MutableStateFlow::new(initial_state);
        let pin_configured = MutableStateFlow::new(has_pin);
        let capture = Arc::new(LockCapture {
            lease: std::sync::Mutex::default(),
            access: MutableStateFlow::new(Some(ContentAccess::new())),
        });
        let privacy = Arc::clone(&capture);
        let gate = state.clone();
        let visits =
            MutableStateFlow::new((0_u64, current_lifecycle_state() == LifecycleState::Resumed));
        let events = visits.clone();
        // Capture the edge even when the renderer suspends before the next frame.
        let observer = observe_lifecycle(move |event| {
            if matches!(
                event.to,
                LifecycleState::Paused | LifecycleState::Stopped | LifecycleState::Destroyed
            ) {
                privacy.lock(&gate);
                events.update(|&(generation, visible)| {
                    (generation.wrapping_add(u64::from(visible)), false)
                });
            } else if event.to == LifecycleState::Resumed {
                events.update(|&(generation, _)| (generation, true));
            }
        });
        Self {
            state,
            pin_configured,
            idle_lock: MutableStateFlow::new(
                storage::load_idle_lock().map_err(|_| LockFailure::Storage),
            ),
            capture,
            visits,
            _observer: Arc::new(observer),
        }
    }

    /// Every suspension or foreground lock ends the current visit, even across a fast unlock.
    /// The second value describes the host lifecycle independently of the lock.
    pub fn visits(&self) -> StateFlow<(u64, bool)> {
        self.visits.as_state_flow()
    }

    /// Captures the current permission for a deferred file operation. Compare
    /// it again after each asynchronous result, even if the screen is unlocked.
    #[must_use]
    pub fn content_access(&self) -> Option<ContentAccess> {
        let access = self.capture.access.value()?;
        self.admits_content().then_some(access)
    }

    pub(crate) fn revoke_access(&self) {
        self.capture.access.set(Some(ContentAccess::new()));
    }

    pub(crate) fn visible(&self) -> bool {
        self.visits.value().1 && self.admits_content()
    }

    /// Observes the current access policy, including changes while the UI is suspended.
    pub fn state(&self) -> StateFlow<LockState> {
        self.state.as_state_flow()
    }

    /// Observes whether an app-only local passcode PIN is currently configured.
    pub fn pin_configured(&self) -> StateFlow<bool> {
        self.pin_configured.as_state_flow()
    }

    /// Returns whether an app-only local passcode PIN is currently configured.
    #[must_use]
    pub fn has_pin(&self) -> bool {
        self.pin_configured.value()
    }

    /// Re-reads a preference after a temporary storage failure.
    pub fn retry(&self) {
        if self.state.value() == LockState::ReadError {
            let (next_state, has_pin) = LockState::load_pair();
            self.idle_lock
                .set(storage::load_idle_lock().map_err(|_| LockFailure::Storage));
            self.pin_configured.set(has_pin);
            self.state.set(next_state);
        }
    }

    /// Observes the owner's foreground timeout preference.
    pub fn idle_lock(&self) -> StateFlow<Result<IdleLock, LockFailure>> {
        self.idle_lock.as_state_flow()
    }

    /// Changes the device preference only from the unlocked settings screen.
    pub fn set_idle_lock(&self, choice: IdleLock) -> Result<(), LockFailure> {
        if self.state.value() != LockState::Open {
            return Err(LockFailure::Cancelled);
        }
        storage::save_idle_lock(choice).map_err(|_| LockFailure::Storage)?;
        self.idle_lock.set(Ok(choice));
        Ok(())
    }

    /// Locks immediately if the owner has enabled app lock.
    pub fn lock_now(&self) {
        if self.capture.lock(&self.state) {
            // A foreground lock has no OS pause event. Interrupt work for this visit
            // without pretending the host is paused or waiting for another resume.
            self.visits.update(|&(generation, visible)| {
                (generation.wrapping_add(u64::from(visible)), visible)
            });
        }
    }

    /// Configures or changes the app-only local passcode PIN (PBKDF2-HMAC-SHA256).
    ///
    /// When a PIN is already set, `current_pin` must match it before replacing it.
    pub fn set_pin(&self, current_pin: Option<&str>, new_pin: &str) -> Result<(), LockFailure> {
        let len = new_pin.chars().count();
        if !(PIN_MIN_CHARS..=PIN_MAX_CHARS).contains(&len) {
            return Err(LockFailure::InvalidPin);
        }
        if matches!(self.state.value(), LockState::Locked | LockState::ReadError) {
            return Err(LockFailure::Cancelled);
        }
        let existing = storage::load_app_lock_record().map_err(|_| LockFailure::Storage)?;
        if let AppLockRecord::Pin { salt, digest } = existing {
            let Some(supplied) = current_pin else {
                return Err(LockFailure::WrongPin);
            };
            if !verify_pin(supplied, &salt, &digest) {
                return Err(LockFailure::WrongPin);
            }
        }
        let mut salt = [0u8; 16];
        fill_random(&mut salt).map_err(|_| LockFailure::Storage)?;
        let digest = pbkdf2_hmac_sha256(new_pin.as_bytes(), &salt, PIN_PBKDF2_ITERATIONS);
        storage::save_app_lock_record(&AppLockRecord::Pin { salt, digest })
            .map_err(|_| LockFailure::Storage)?;
        self.pin_configured.set(true);
        self.state.set(LockState::Open);
        self.capture.release_if_open(&self.state);
        Ok(())
    }

    /// Unlocks the application using the configured local passcode PIN.
    pub fn unlock_with_pin(&self, pin: &str) -> Result<(), LockFailure> {
        match self.state.value() {
            LockState::Disabled | LockState::Open => return Ok(()),
            LockState::ReadError => return Err(LockFailure::Cancelled),
            LockState::Locked => {}
        }
        let record = storage::load_app_lock_record().map_err(|_| LockFailure::Storage)?;
        let AppLockRecord::Pin { salt, digest } = record else {
            return Err(LockFailure::WrongPin);
        };
        if !verify_pin(pin, &salt, &digest) {
            return Err(LockFailure::WrongPin);
        }
        self.state
            .compare_and_set(&LockState::Locked, LockState::Open);
        self.capture.release_if_open(&self.state);
        Ok(())
    }

    /// Removes the configured local passcode PIN and disables app lock after verifying `current_pin`.
    pub fn remove_pin(&self, current_pin: &str) -> Result<(), LockFailure> {
        if self.state.value() != LockState::Open {
            return Err(LockFailure::Cancelled);
        }
        let record = storage::load_app_lock_record().map_err(|_| LockFailure::Storage)?;
        let AppLockRecord::Pin { salt, digest } = record else {
            return Err(LockFailure::WrongPin);
        };
        if !verify_pin(current_pin, &salt, &digest) {
            return Err(LockFailure::WrongPin);
        }
        storage::save_app_lock_record(&AppLockRecord::Off).map_err(|_| LockFailure::Storage)?;
        self.pin_configured.set(false);
        self.state.set(LockState::Disabled);
        self.capture.release_if_open(&self.state);
        Ok(())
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
                let record = if enable {
                    AppLockRecord::DeviceOnly
                } else {
                    AppLockRecord::Off
                };
                storage::save_app_lock_record(&record).map_err(|_| LockFailure::Storage)?;
                if !enable {
                    self.pin_configured.set(false);
                }
                self.state.set(if enable {
                    LockState::Open
                } else {
                    LockState::Disabled
                });
            }
        }
        self.capture.release_if_open(&self.state);
        Ok(())
    }

    pub(crate) fn admits_content(&self) -> bool {
        self.state.value().admits_content()
    }

    pub(crate) fn hides_alerts(&self) -> bool {
        self.state.value().hides_alerts()
    }
}

fn verify_pin(pin: &str, salt: &[u8; 16], expected: &[u8; 32]) -> bool {
    let candidate = pbkdf2_hmac_sha256(pin.as_bytes(), salt, PIN_PBKDF2_ITERATIONS);
    constant_time_eq(&candidate, expected)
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
