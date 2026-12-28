//! The offline app observes QR expiry with the same clock as its coroutines.

#![cfg(feature = "preview")]

use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

mod support;

use coroflow::{Clock, MutableStateFlow, TestScheduler};
use crangram_client::{AppSnapshot, AuthStage, ClientCommand, ConnectionStatus};
use crangram_mtproto::Environment;
use crangram_ui::PreviewCommands;
use cranpose_services::{ClockProvider, clear_platform_clock, set_platform_clock};
use support::{conversation, render_commands};

struct VirtualClock(Arc<dyn Clock>);

impl ClockProvider for VirtualClock {
    fn unix_time_ms(&self) -> u64 {
        u64::try_from(self.0.now().as_millis()).expect("virtual milliseconds")
    }

    fn monotonic_nanos(&self) -> u64 {
        u64::try_from(self.0.now().as_nanos()).expect("virtual nanoseconds")
    }
}

fn qr(expires_at: i32) -> AuthStage {
    AuthStage::QrLogin {
        token_url: String::new(),
        expires_at,
    }
}

fn observe_qr(
    time: &Rc<TestScheduler>,
    snapshot: &AppSnapshot,
) -> (
    support::Robot,
    MutableStateFlow<AppSnapshot>,
    Rc<Cell<usize>>,
) {
    let requests = Rc::new(Cell::new(0));
    let sink = Rc::clone(&requests);
    let updates = MutableStateFlow::new(snapshot.clone());
    let observer = PreviewCommands::new(move |command| {
        if matches!(command, ClientCommand::StartQrLogin) {
            sink.set(sink.get() + 1);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = render_commands(snapshot.clone(), observer, Some(Rc::clone(time)));
    time.run_current();
    robot.wait_for_motion();
    (robot, updates, requests)
}

#[test]
fn only_the_visible_qr_can_refresh_at_its_own_deadline() {
    let time = Rc::new(TestScheduler::new());
    set_platform_clock(Arc::new(VirtualClock(Arc::clone(
        time.dispatcher().clock(),
    ))));
    let mut snapshot = conversation();
    snapshot.auth = qr(3);
    snapshot.active_chat = None;
    let (mut robot, updates, requests) = observe_qr(&time, &snapshot);
    robot.find_by_text("Expires in 3s").assert_exists();

    time.advance_time_by(Duration::from_millis(1250));
    snapshot.auth = qr(5);
    updates.set(snapshot.clone());
    time.run_current();
    robot.wait_for_motion();
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Expires in 4s").assert_exists();
    let boundary = Duration::from_secs(5);
    let last_instant = boundary - Duration::from_millis(1);
    time.advance_time_by(last_instant - time.now());
    robot.wait_for_motion();
    robot.find_by_text("Expires in 1s").assert_exists();
    assert_eq!(requests.get(), 0);
    time.advance_time_by(boundary - time.now());
    robot.wait_for_motion();
    assert_eq!(requests.get(), 1);
    robot.find_by_text("QR code expired").assert_exists();

    snapshot.auth = qr(7);
    updates.set(snapshot.clone());
    time.run_current();
    robot.wait_for_motion();
    time.run_current();
    snapshot.auth = AuthStage::EnterPhone {
        env: Environment::Production,
    };
    updates.set(snapshot);
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Send Code").assert_exists();
    time.advance_until_idle();
    assert_eq!(requests.get(), 1);
    clear_platform_clock();
}

#[test]
fn back_can_cancel_a_pending_qr_refresh() {
    let mut snapshot = conversation();
    snapshot.auth = qr(0);
    snapshot.auth_busy = true;
    let cancelled = Rc::new(Cell::new(false));
    let sink = Rc::clone(&cancelled);
    let mut robot = support::render(snapshot, move |command| {
        assert!(matches!(command, ClientCommand::CancelQrLogin));
        sink.set(true);
    });
    assert!(!cancelled.get());
    assert!(robot.find_by_text("Use phone").click());
    robot.wait_for_motion();
    assert!(cancelled.get());
}

#[test]
fn reconnect_refreshes_an_expired_qr_once_without_a_live_account() {
    let time = Rc::new(TestScheduler::new());
    let mut snapshot = conversation();
    snapshot.auth = qr(0);
    snapshot.connection = ConnectionStatus::Error("Offline".into());
    let (mut robot, updates, requests) = observe_qr(&time, &snapshot);
    assert_eq!(requests.get(), 0);
    snapshot.connection = ConnectionStatus::Connected;
    updates.set(snapshot.clone());
    time.run_current();
    robot.wait_for_motion();
    time.run_current();
    assert_eq!(requests.get(), 1);
    snapshot.status_banner = Some("Connected again".into());
    updates.set(snapshot);
    time.run_current();
    robot.wait_for_motion();
    time.run_current();
    assert_eq!(requests.get(), 1);
}
