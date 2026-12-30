//! Headless UI tests for phone number changes and separate explicit immediate account deletion (`A10`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    AccountLifecycleState, AccountProfile, ClientCommand, DELETE_CONFIRMATION_PHRASE,
    PhoneChangeStage,
};
use scroll::scroll_to;
use support::{conversation, render};

fn settings_snapshot(lifecycle: AccountLifecycleState) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 5,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: Some("demo".into()),
        phone: Some("+15550101234".into()),
        dc_id: 2,
        push_status: "Disabled".into(),
        cached_blobs: 0,
        secret_chat_count: 0,
        environment: "Production".into(),
        avatar_bytes: None,
    });
    snap.account_lifecycle = lifecycle;
    snap
}

fn open_settings_button(robot: &mut support::Robot, tag: &str) {
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    let sheet = robot
        .find_by_tag("settings-sheet")
        .bounds()
        .expect("settings sheet");
    scroll_to(robot, tag, sheet.y + sheet.height - 16.0);
    assert!(robot.find_by_tag(tag).click());
    robot.wait_for_motion();
}

#[test]
fn settings_opens_change_phone_and_dispatches_send_confirm_resend_and_cancel() {
    // 1. EnterPhone stage from Settings -> Change phone number.
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(
        settings_snapshot(AccountLifecycleState::default()),
        move |cmd| sink.borrow_mut().push(cmd),
    );

    open_settings_button(&mut robot, "settings-change-phone");
    robot.find_by_tag("change-phone-dialog").assert_exists();

    assert!(robot.find_by_tag("change-phone-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("+1 555 010 9999"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("change-phone-send-btn").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendChangePhoneCode { phone_number } if phone_number == "+15550109999"
    )));
    drop(robot);

    // 2. VerifyCode stage dispatches ConfirmChangePhone, ResendChangePhoneCode, and CancelChangePhoneCode.
    let verify_snap = settings_snapshot(AccountLifecycleState {
        phone_stage: PhoneChangeStage::VerifyCode {
            phone_number: "+15550109999".into(),
            delivery_label: "SMS".into(),
            timeout_secs: Some(60),
        },
        ..AccountLifecycleState::default()
    });
    let verify_cmds = Rc::new(RefCell::new(Vec::new()));
    let verify_sink = Rc::clone(&verify_cmds);
    let mut robot = render(verify_snap, move |cmd| verify_sink.borrow_mut().push(cmd));

    open_settings_button(&mut robot, "settings-change-phone");
    robot
        .find_by_tag("change-phone-verify-prompt")
        .assert_exists();

    assert!(robot.find_by_tag("change-phone-code-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("54321"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("change-phone-confirm-btn").click());
    robot.wait_for_motion();
    assert!(verify_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ConfirmChangePhone { code } if code.as_str() == "54321"
    )));

    assert!(robot.find_by_tag("change-phone-resend-btn").click());
    robot.wait_for_motion();
    assert!(
        verify_cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ResendChangePhoneCode))
    );

    assert!(robot.find_by_tag("change-phone-cancel-btn").click());
    robot.wait_for_motion();
    assert!(
        verify_cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CancelChangePhoneCode))
    );
}

#[test]
fn delete_account_is_separate_from_logout_and_gates_submission_until_confirmation_phrase_matches() {
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(
        settings_snapshot(AccountLifecycleState::default()),
        move |cmd| sink.borrow_mut().push(cmd),
    );

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    let sheet = robot
        .find_by_tag("settings-sheet")
        .bounds()
        .expect("settings sheet");
    scroll_to(&mut robot, "settings-logout", sheet.y + sheet.height - 16.0);
    robot.find_by_tag("settings-logout").assert_exists();
    scroll_to(
        &mut robot,
        "settings-delete-account",
        sheet.y + sheet.height - 16.0,
    );
    assert!(robot.find_by_tag("settings-delete-account").click());
    robot.wait_for_motion();
    robot.find_by_tag("delete-account-dialog").assert_exists();

    // Clicking before typing DELETE must NOT dispatch DeleteAccount or LogOut.
    let _ = robot.find_by_tag("delete-account-submit").click();
    robot.wait_for_motion();
    assert!(cmds.borrow().is_empty());

    // Typing confirmation phrase + optional reason enables and dispatches DeleteAccount.
    assert!(robot.find_by_tag("delete-account-confirm-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste(DELETE_CONFIRMATION_PHRASE));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("delete-account-reason-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Cleanup"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("delete-account-submit").click());
    robot.wait_for_motion();

    assert!(cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteAccount {
            confirmation_phrase,
            reason,
            password: None
        } if confirmation_phrase == DELETE_CONFIRMATION_PHRASE && reason == "Cleanup"
    )));
    assert!(
        !cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LogOut))
    );
}
