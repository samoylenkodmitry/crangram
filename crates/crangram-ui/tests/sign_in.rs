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
    assert!(robot.find_by_text("Advanced settings").click());
    robot.wait_for_motion();
    robot.find_by_text("Save & Connect").assert_exists();
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    robot.find_by_text("Send code").assert_exists();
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
    assert!(!robot.find_by_text("Send code").exists());
}

#[test]
fn pending_sign_in_locks_configuration_and_does_not_claim_two_requests() {
    let mut snapshot = phone_screen();
    snapshot.auth_busy = true;
    let mut robot = render(snapshot, |_| panic!("an active request must not log out"));
    let _ = robot.find_by_text("Advanced settings").click();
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
    assert!(robot.find_by_text("Advanced settings").click());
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
        has_recovery: false,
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

fn registration(popup: bool) -> AppSnapshot {
    let mut snap = phone_screen();
    snap.auth = AuthStage::Register {
        terms: Some(std::sync::Arc::new(crangram_client::RegistrationTerms {
            id: "policy".into(),
            text: "Read the current terms.".into(),
            entities: vec![],
            min_age: Some(17),
            popup,
        })),
    };
    snap
}

#[test]
fn a_new_user_reviews_the_terms_and_decides_whether_to_notify_contacts() {
    let calls = Rc::new(Cell::new(0));
    let sent = Rc::clone(&calls);
    let mut robot = render(registration(true), move |command| {
        let ClientCommand::RegisterAccount {
            first_name,
            last_name,
            notify_contacts,
            accepted_terms,
        } = command
        else {
            panic!("unexpected navigation")
        };
        assert_eq!(first_name, "Аня");
        assert_eq!(last_name, "Lee");
        assert_eq!(notify_contacts, crangram_client::JoinNotification::Notify);
        assert_eq!(accepted_terms.expect("accepted terms").id, "policy");
        sent.set(sent.get() + 1);
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    robot
        .find_by_text("Read the current terms.")
        .assert_exists();
    robot
        .find_by_text("I am at least 17 years old")
        .assert_exists();
    let _ = robot.find_by_tag("registration-agree").click();
    robot.wait_for_motion();
    robot.find_by_tag("registration-terms").assert_exists();
    assert!(robot.find_by_tag("registration-age").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("registration-agree").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("registration-terms").exists());
    let _ = robot.find_by_tag("registration-submit").click();
    assert_eq!(calls.get(), 0);
    assert!(robot.find_by_tag("registration-first").click());
    assert!(robot.shell_mut().on_paste("Аня"));
    assert!(robot.find_by_tag("registration-last").click());
    assert!(robot.shell_mut().on_paste("Lee"));
    assert!(robot.find_by_tag("registration-notify").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("registration-submit").click());
    robot.wait_for_motion();
    assert_eq!(calls.get(), 1);
}

#[test]
fn dismissing_the_terms_leaves_registration_unconfirmed_and_back_returns_to_phone() {
    let cancelled = Rc::new(Cell::new(false));
    let flag = Rc::clone(&cancelled);
    let mut robot = render(registration(false), move |command| {
        assert!(matches!(command, ClientCommand::CancelSignIn));
        flag.set(true);
    });
    assert!(!robot.find_by_tag("registration-terms").exists());
    assert!(robot.find_by_tag("registration-first").click());
    assert!(robot.shell_mut().on_paste("Kim"));
    assert!(robot.find_by_tag("registration-review").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Cancel").click());
    robot.wait_for_motion();
    let _ = robot.find_by_tag("registration-submit").click();
    assert!(!cancelled.get());
    assert!(robot.find_by_text("Back to phone").click());
    robot.wait_for_idle();
    assert!(cancelled.get());
}

#[test]
fn no_terms_and_no_join_notification_is_a_valid_registration() {
    let mut snap = phone_screen();
    snap.auth = AuthStage::Register { terms: None };
    let submitted = Rc::new(Cell::new(false));
    let result = Rc::clone(&submitted);
    let mut robot = render(snap, move |command| {
        assert!(matches!(
            command,
            ClientCommand::RegisterAccount {
                notify_contacts: crangram_client::JoinNotification::Silent,
                accepted_terms: None,
                ..
            }
        ));
        result.set(true);
    });
    assert!(!robot.find_by_tag("registration-review").exists());
    assert!(robot.find_by_tag("registration-first").click());
    assert!(robot.shell_mut().on_paste("Kim"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("registration-submit").click());
    robot.wait_for_idle();
    assert!(submitted.get());
}

#[test]
fn both_name_fields_fit_above_the_keyboard_in_a_short_window() {
    let mut robot = render(registration(false), |_| panic!("unexpected request"));
    robot.set_viewport(320, 310);
    robot.wait_for_motion();
    for tag in ["registration-first", "registration-last"] {
        let field = robot.find_by_tag(tag).bounds().expect("name input");
        assert!(field.y >= 0.0 && field.y + field.height <= 310.0);
        assert!(robot.find_by_tag(tag).click());
        assert!(robot.shell_mut().on_paste("Example"));
    }
}

#[test]
fn keyboard_next_moves_to_the_optional_name_without_creating_the_account() {
    let mut snapshot = phone_screen();
    snapshot.auth = AuthStage::Register { terms: None };
    let created = Rc::new(Cell::new(false));
    let observed = Rc::clone(&created);
    let mut robot = render(snapshot, move |cmd| {
        let ClientCommand::RegisterAccount {
            first_name,
            last_name,
            ..
        } = cmd
        else {
            panic!("unexpected command")
        };
        assert_eq!(first_name, "Ana");
        assert_eq!(last_name, "Lee");
        observed.set(true);
    });
    assert!(robot.find_by_tag("registration-first").click());
    assert!(robot.shell_mut().on_paste("Ana"));
    robot.wait_for_motion();
    robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_down(Key::Enter, ""));
    robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_up(Key::Enter));
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Lee"));
    robot.wait_for_motion();
    assert!(!created.get());
    assert!(robot.find_by_tag("registration-submit").click());
    robot.wait_for_idle();
    assert!(created.get());
}
