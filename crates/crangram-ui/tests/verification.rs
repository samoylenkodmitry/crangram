//! Verification UI rendered without a Telegram session.
#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    AuthStage, ClientCommand, CodeDelivery, ConnectionStatus, ResendMethod, ResendOption,
};
use support::{Robot, conversation, render};

type Commands = Rc<RefCell<Vec<ClientCommand>>>;

fn prompt(delivery: CodeDelivery, resend: Option<ResendOption>) -> (Robot, Commands) {
    let mut snap = conversation();
    snap.auth = AuthStage::EnterCode {
        phone: "offline-user".into(),
        delivery,
        resend,
        revision: 0,
    };
    snap.connection = ConnectionStatus::Connected;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let calls = Rc::clone(&commands);
    let mut robot = render(snap, move |c| calls.borrow_mut().push(c));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    (robot, commands)
}

fn submit(robot: &mut Robot, text: &str) {
    assert!(robot.find_by_tag("verification-input").click());
    assert!(robot.shell_mut().on_paste(text));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("verification-submit").click());
    robot.wait_for_idle();
}

#[test]
fn sms_words_and_phrases_keep_letters_and_internal_spaces() {
    for (method, value) in [
        (CodeDelivery::Word(None), "слово"),
        (CodeDelivery::Phrase(Some("Blue".into())), "Blue sky"),
    ] {
        let (mut robot, calls) = prompt(method, None);
        assert!(!robot.find_by_tag("verification-resend").exists());
        submit(&mut robot, value);
        assert!(
            matches!(calls.borrow().as_slice(),[ClientCommand::SubmitCode{code}] if code==value)
        );
    }
}

#[test]
fn numeric_input_rejects_letters_and_accepts_pasted_formatting() {
    let (mut robot, calls) = prompt(CodeDelivery::Sms(5), None);
    submit(&mut robot, "hidden");
    assert!(calls.borrow().is_empty());
    robot.find_by_text("Enter digits only.").assert_exists();
    let (mut robot, calls) = prompt(CodeDelivery::MissedCall("area".into(), 5), None);
    submit(&mut robot, "12-345");
    assert!(matches!(calls.borrow().as_slice(),[ClientCommand::SubmitCode{code}] if code=="12345"));
}

#[test]
fn resend_is_gated_by_the_prompt_deadline() {
    let now = cranpose_services::unix_time_ms();
    let next = |available_at_ms| {
        Some(ResendOption {
            method: ResendMethod::Call,
            available_at_ms,
        })
    };
    let (mut robot, calls) = prompt(CodeDelivery::App(5), next(now + 60_000));
    let _ = robot.find_by_tag("verification-resend").click();
    robot.wait_for_motion();
    assert!(calls.borrow().is_empty());
    let (mut robot, calls) = prompt(CodeDelivery::Sms(5), next(now));
    robot.find_by_text("Call me").assert_exists();
    assert!(robot.find_by_tag("verification-resend").click());
    robot.wait_for_idle();
    assert!(matches!(
        calls.borrow().as_slice(),
        [ClientCommand::ResendCode]
    ));
}

#[test]
fn login_email_setup_can_send_a_code_or_change_the_address() {
    let (mut robot, calls) = prompt(CodeDelivery::SetUpEmail, None);
    robot.find_by_text("Send email code").assert_exists();
    submit(&mut robot, "name@example.invalid");
    assert!(
        matches!(calls.borrow().as_slice(),[ClientCommand::SubmitLoginEmail{email}] if email=="name@example.invalid")
    );
    let (mut robot, calls) = prompt(
        CodeDelivery::ConfirmEmail("n***@example.invalid".into(), 6),
        None,
    );
    robot
        .find_by_text("Enter the 6-digit code sent to n***@example.invalid.")
        .assert_exists();
    assert!(robot.find_by_tag("change-email").click());
    robot.wait_for_idle();
    assert!(matches!(
        calls.borrow().as_slice(),
        [ClientCommand::ChangeLoginEmail]
    ));
}

#[test]
fn existing_login_email_uses_the_mask_and_has_no_setup_action() {
    let (mut robot, calls) = prompt(CodeDelivery::Email("m***@example.invalid".into(), 5), None);
    assert!(!robot.find_by_tag("change-email").exists());
    submit(&mut robot, "54321");
    assert!(matches!(calls.borrow().as_slice(),[ClientCommand::SubmitCode{code}] if code=="54321"));
}

#[test]
fn an_email_reset_waits_for_the_deadline_and_an_explicit_confirmation() {
    use crangram_client::LoginEmailReset;
    let offer = |reset| CodeDelivery::EmailWithReset {
        pattern: "m***@example.invalid".into(),
        length: 5,
        reset,
    };
    let now = cranpose_services::unix_time_ms();
    let (mut robot, calls) = prompt(offer(LoginEmailReset::PendingUntil(now + 60_000)), None);
    robot
        .find_by_tag("login-email-reset-deadline")
        .assert_exists();
    assert!(!robot.find_by_tag("login-email-reset").exists());
    assert!(calls.borrow().is_empty());
    drop(robot);

    let reset = LoginEmailReset::AvailableAt(now);
    let (mut robot, calls) = prompt(offer(reset), None);
    assert!(robot.find_by_tag("login-email-reset").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("login-email-reset-cancel").click());
    robot.wait_for_motion();
    assert!(calls.borrow().is_empty());
    assert!(robot.find_by_tag("login-email-reset").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("login-email-reset-confirm").click());
    robot.wait_for_idle();
    assert!(
        matches!(calls.borrow().as_slice(), [ClientCommand::ResetLoginEmail { revision: 0, reset: selected }] if *selected == reset)
    );
}

#[test]
fn verification_checks_the_server_length_before_dispatch() {
    let (mut robot, calls) = prompt(CodeDelivery::Sms(6), None);
    submit(&mut robot, "12-345");
    robot.find_by_tag("auth-field-error").assert_exists();
    assert!(calls.borrow().is_empty());
    assert!(robot.shell_mut().on_paste("6"));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("auth-field-error").exists());
    assert!(robot.find_by_tag("verification-submit").click());
    robot.wait_for_idle();
    assert!(
        matches!(calls.borrow().as_slice(),[ClientCommand::SubmitCode{code}] if code=="123456")
    );
}
