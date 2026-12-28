//! Sign-in navigation and reconnect through the offline CranGram UI.

#![cfg(feature = "preview")]

use std::{cell::Cell, rc::Rc};

mod support;

use crangram_client::{AppSnapshot, AuthStage, ClientCommand, ConnectionStatus};
use crangram_mtproto::Environment;
use cranpose::prelude::{Key, KeyEvent};
use support::{conversation, render};

fn phone_screen() -> AppSnapshot {
    let mut snapshot = conversation();
    snapshot.auth = AuthStage::EnterPhone {
        env: Environment::Production,
    };
    snapshot.active_chat = None;
    snapshot.dialogs.clear();
    snapshot.active_messages.clear();
    snapshot
}

#[test]
fn editing_api_settings_never_logs_out_and_back_restores_the_phone_form() {
    let mut robot = render(phone_screen(), |command| {
        assert!(!matches!(
            command,
            ClientCommand::LogOut | ClientCommand::SetApiCredentials { .. }
        ));
    });
    assert!(robot.find_by_text("Change API Credentials").click());
    robot.wait_for_motion();
    robot.find_by_text("Save & Connect").assert_exists();
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    robot.find_by_text("Send Code").assert_exists();
}

#[test]
fn first_time_setup_has_no_back_route_to_an_unconfigured_phone_form() {
    let mut snapshot = phone_screen();
    snapshot.auth = AuthStage::NeedsApiCredentials {
        env: Environment::Test,
    };
    let mut robot = render(snapshot, |_| panic!("setup must be passive"));
    robot.find_by_text("Save & Connect").assert_exists();
    assert!(!robot.find_by_text("Cancel").exists());
    robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_down(Key::Escape, ""));
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Send Code").exists());
}

#[test]
fn pending_sign_in_locks_configuration_and_does_not_claim_two_requests() {
    let mut snapshot = phone_screen();
    snapshot.auth_busy = true;
    let mut robot = render(snapshot, |_| panic!("an active request must not log out"));
    let _ = robot.find_by_text("Change API Credentials").click();
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Save & Connect").exists());
    assert!(
        !(robot.find_by_text("Sending…").exists() && robot.find_by_text("Fetching QR…").exists())
    );
}

#[test]
fn an_auth_error_appears_only_once() {
    let mut snapshot = phone_screen();
    let error = "The connection was interrupted";
    snapshot.auth_error = Some(error.into());
    snapshot.status_banner = snapshot.auth_error.clone();
    let mut robot = render(snapshot, |_| {});
    assert_eq!(
        robot
            .get_all_text()
            .iter()
            .filter(|text| text.as_str() == error)
            .count(),
        1
    );
}

#[test]
fn cancelling_settings_preserves_unsubmitted_phone_text() {
    let mut robot = render(phone_screen(), |_| {
        panic!("navigation dispatched a command")
    });
    assert!(robot.find_by_tag("sign-in-phone").click());
    assert!(robot.shell_mut().on_paste("+"));
    robot.wait_for_motion();
    assert!(robot.find_by_text("Change API Credentials").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Cancel").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("sign-in-phone").click());
    assert_eq!(
        robot
            .shell_mut()
            .ime_editor_state()
            .expect("phone input")
            .text,
        "+"
    );
}

#[test]
fn explicit_logout_still_works_on_the_password_screen() {
    let mut snapshot = phone_screen();
    snapshot.auth = AuthStage::EnterPassword {
        hint: String::new(),
    };
    snapshot.connection = ConnectionStatus::Error("Offline".into());
    let logouts = Rc::new(Cell::new(0));
    let sink = Rc::clone(&logouts);
    let mut robot = render(snapshot, move |command| {
        assert!(matches!(command, ClientCommand::LogOut));
        sink.set(sink.get() + 1);
    });
    let _ = robot.find_by_text("Unlock").click();
    robot.wait_for_motion();
    assert!(
        !robot
            .find_by_text("Enter your two-step verification password.")
            .exists()
    );
    assert!(robot.find_by_text("Log Out").click());
    robot.wait_for_motion();
    assert_eq!(logouts.get(), 1);
}

#[test]
fn a_queued_phone_request_can_be_cancelled_during_reconnect() {
    let mut snapshot = phone_screen();
    snapshot.connection = ConnectionStatus::Error("Offline".into());
    snapshot.auth_busy = true;
    let cancelled = Rc::new(Cell::new(false));
    let sink = Rc::clone(&cancelled);
    let mut robot = render(snapshot, move |command| {
        assert!(matches!(command, ClientCommand::CancelSignIn));
        sink.set(true);
    });
    robot
        .find_by_text("Waiting for a connection…")
        .assert_exists();
    assert!(robot.find_by_text("Cancel").click());
    robot.wait_for_motion();
    assert!(cancelled.get());
}
