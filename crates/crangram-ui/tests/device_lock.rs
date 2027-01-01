//! The system prompt and lifecycle are shared by this test binary.
#![cfg(feature = "preview")]

#[path = "support/settings.rs"]
mod settings_page;
mod support;

use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use crangram_client::{AppLock, IdleLock, LockState};
use crangram_ui::PreviewCommands;
use cranpose_services::{
    BlobStore, BlobStoreError, clear_platform_blob_store, set_platform_blob_store,
};

#[derive(Default)]
struct Prefs(Mutex<BTreeMap<String, Vec<u8>>>);

impl BlobStore for Prefs {
    fn read(&self, _: &str, key: &str) -> Result<Option<Vec<u8>>, BlobStoreError> {
        Ok(self.0.lock().expect("storage").get(key).cloned())
    }
    fn write(&self, _: &str, key: &str, bytes: &[u8]) -> Result<(), BlobStoreError> {
        self.0
            .lock()
            .expect("storage")
            .insert(key.into(), bytes.to_vec());
        Ok(())
    }
    fn remove(&self, _: &str, key: &str) -> Result<(), BlobStoreError> {
        self.0.lock().expect("storage").remove(key);
        Ok(())
    }
    fn list_keys(&self, _: &str) -> Result<Vec<String>, BlobStoreError> {
        Ok(Vec::new())
    }
}
use cranpose_services::{
    DeviceAuthAvailability, DeviceAuthOutcome, DeviceAuthRequest, DeviceAuthenticator,
    LifecycleState, dispatch_lifecycle_state, finish_device_auth,
    set_platform_device_authenticator,
};
use settings_page::tap_setting;
use support::{Robot, conversation, render_commands};

#[derive(Default)]
struct Phone(Mutex<Option<DeviceAuthRequest>>);

impl DeviceAuthenticator for Phone {
    fn availability(&self) -> DeviceAuthAvailability {
        DeviceAuthAvailability::Credential
    }
    fn authenticate(&self, request: DeviceAuthRequest, reason: &str) {
        assert!(!reason.is_empty());
        assert!(self.0.lock().expect("requests").replace(request).is_none());
    }
}

impl Phone {
    fn answer(&self, outcome: DeviceAuthOutcome, robot: &mut Robot) {
        let request = self
            .0
            .lock()
            .expect("requests")
            .take()
            .expect("open prompt");
        finish_device_auth(request, outcome);
        robot.wait_for_motion();
    }
}

fn launch() -> Robot {
    launch_with(AppLock::restore(), None)
}

fn launch_with(gate: AppLock, time: Option<Rc<coroflow::TestScheduler>>) -> Robot {
    let mut snap = conversation();
    snap.active_chat = None;
    render_commands(snap, PreviewCommands::default().with_app_lock(gate), time)
}

fn verify_foreground_timeout(gate: AppLock) {
    let time = Rc::new(coroflow::TestScheduler::new());
    let visits = gate.visits();
    let before = visits.value().0;
    let mut robot = launch_with(gate.clone(), Some(Rc::clone(&time)));
    time.run_current();
    time.advance_time_by(Duration::from_secs(45));
    robot.shell_mut().pointer_scrolled(0.0, 4.0);
    time.advance_time_by(Duration::from_secs(15));
    assert_eq!(gate.state().value(), LockState::Open);
    robot.mouse_move(8.0, 8.0);
    time.advance_time_by(Duration::from_secs(45));
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(gate.state().value(), LockState::Locked);
    assert_eq!(visits.value(), (before + 1, true));
    assert!(cranpose_services::is_screen_capture_protected());
    robot.find_by_tag("app-locked").assert_exists();
}

fn tap(robot: &mut Robot, tag: &str) {
    assert!(robot.find_by_tag(tag).click(), "{tag}");
    robot.wait_for_motion();
}

// This shares the system prompt and the lifecycle with the restart scenario.
fn verify_interrupted_edit_lock(phone: &Phone) {
    let mut snapshot = conversation();
    let text = "Revised time";
    snapshot.interrupted_edits = vec![crangram_client::InterruptedEdit {
        message_id: 1,
        text: text.into(),
        preview: crangram_client::LinkPreview::Automatic,
        original_changed: false,
    }]
    .into();
    let mut robot = render_commands(
        snapshot,
        PreviewCommands::default().with_app_lock(AppLock::restore()),
        None,
    );
    let assert_locked = |robot: &mut Robot| {
        robot.find_by_tag("app-locked").assert_exists();
        assert!(!robot.find_by_text(text).exists());
        assert!(!robot.find_by_tag("resume-edit").exists());
        assert!(!robot.find_by_tag("discard-edit").exists());
    };
    assert_locked(&mut robot);
    tap(&mut robot, "unlock-device");
    phone.answer(DeviceAuthOutcome::Unlocked, &mut robot);
    robot.find_by_text(text).assert_exists();
    robot.find_by_tag("resume-edit").assert_exists();
    dispatch_lifecycle_state(LifecycleState::Paused);
    dispatch_lifecycle_state(LifecycleState::Stopped);
    dispatch_lifecycle_state(LifecycleState::Resumed);
    robot.wait_for_motion();
    assert_locked(&mut robot);
    tap(&mut robot, "unlock-device");
    phone.answer(DeviceAuthOutcome::Unlocked, &mut robot);
    robot.find_by_text(text).assert_exists();
}

#[test]
fn app_lock_requires_the_owner_after_a_restart_or_loss_of_focus() {
    let mut preview = support::render(conversation(), |_| {});
    assert!(!preview.find_by_tag("app-locked").exists());
    drop(preview);
    let prefs = Arc::new(Prefs::default());
    set_platform_blob_store(Arc::<Prefs>::clone(&prefs));
    let phone = Arc::new(Phone::default());
    set_platform_device_authenticator(Some(Arc::<Phone>::clone(&phone)));
    dispatch_lifecycle_state(LifecycleState::Resumed);
    let gate = AppLock::restore();
    let mut robot = launch_with(gate.clone(), None);
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "enable-device-lock");
    phone.answer(DeviceAuthOutcome::Cancelled, &mut robot);
    tap_setting(&mut robot, "enable-device-lock");
    phone.answer(DeviceAuthOutcome::Unlocked, &mut robot);
    tap_setting(&mut robot, "lock-now");
    assert!(cranpose_services::is_screen_capture_protected());
    robot.find_by_tag("unlock-device").assert_exists();
    assert!(!robot.find_by_tag("settings-sheet").exists());
    assert!(!robot.find_by_tag("open-menu-btn").exists());
    tap(&mut robot, "unlock-device");
    phone.answer(DeviceAuthOutcome::Failed, &mut robot);
    assert!(cranpose_services::is_screen_capture_protected());
    assert!(!robot.find_by_tag("open-menu-btn").exists());
    tap(&mut robot, "unlock-device");
    phone.answer(DeviceAuthOutcome::Unlocked, &mut robot);
    robot.find_by_tag("open-menu-btn").assert_exists();
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "idle-lock-1m");
    assert_eq!(AppLock::restore().idle_lock().value(), Ok(IdleLock::Minute));
    drop(robot);
    verify_foreground_timeout(gate);
    let mut robot = launch();
    robot.find_by_tag("app-locked").assert_exists();
    tap(&mut robot, "unlock-device");
    phone.answer(DeviceAuthOutcome::Unlocked, &mut robot);
    assert!(!cranpose_services::is_screen_capture_protected());

    dispatch_lifecycle_state(LifecycleState::Paused);
    assert!(cranpose_services::is_screen_capture_protected());
    dispatch_lifecycle_state(LifecycleState::Stopped);
    dispatch_lifecycle_state(LifecycleState::Resumed);
    robot.wait_for_motion();
    robot.find_by_tag("unlock-device").assert_exists();
    assert!(!robot.find_by_tag("open-menu-btn").exists());
    drop(robot);
    verify_interrupted_edit_lock(&phone);
    let mut robot = launch();
    robot.find_by_tag("app-locked").assert_exists();
    tap(&mut robot, "unlock-device");
    dispatch_lifecycle_state(LifecycleState::Paused);
    phone.answer(DeviceAuthOutcome::Unlocked, &mut robot);
    dispatch_lifecycle_state(LifecycleState::Stopped);
    dispatch_lifecycle_state(LifecycleState::Resumed);
    robot.wait_for_motion();
    robot.find_by_tag("app-locked").assert_exists();
    tap(&mut robot, "unlock-device");
    dispatch_lifecycle_state(LifecycleState::Paused);
    phone.answer(DeviceAuthOutcome::Unlocked, &mut robot);
    robot.find_by_tag("app-locked").assert_exists();
    dispatch_lifecycle_state(LifecycleState::Resumed);
    robot.wait_for_motion();
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "disable-device-lock");
    phone.answer(DeviceAuthOutcome::Cancelled, &mut robot);
    tap_setting(&mut robot, "disable-device-lock");
    phone.answer(DeviceAuthOutcome::Unlocked, &mut robot);
    drop(robot);
    let mut robot = launch();
    robot.find_by_tag("open-menu-btn").assert_exists();
    drop(robot);
    let disabled = prefs.0.lock().expect("storage").clone();
    for bytes in prefs.0.lock().expect("storage").values_mut() {
        *bytes = vec![0xff];
    }
    let mut robot = launch();
    assert!(!robot.find_by_tag("open-menu-btn").exists());
    robot.find_by_tag("retry-device-lock").assert_exists();
    *prefs.0.lock().expect("storage") = disabled;
    tap(&mut robot, "retry-device-lock");
    robot.find_by_tag("open-menu-btn").assert_exists();
    drop(robot);
    set_platform_device_authenticator(None);
    clear_platform_blob_store();
}
