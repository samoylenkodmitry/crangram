//! Headless UI tests for forgotten password recovery and Settings Two-Step Verification (`A03`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{AccountProfile, AuthStage, ClientCommand, ConnectionStatus, TwoStepState};
use scroll::scroll_to;
use support::{conversation, render};

fn open_two_step_from_settings(robot: &mut support::Robot) {
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    let sheet = robot
        .find_by_tag("settings-sheet")
        .bounds()
        .expect("settings sheet");
    scroll_to(robot, "settings-two-step", sheet.y + sheet.height - 16.0);
    assert!(robot.find_by_tag("settings-two-step").click());
    robot.wait_for_motion();
}

fn settings_snapshot(two_step: TwoStepState) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 5,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: Some("demo".into()),
        phone: None,
        dc_id: 2,
        push_status: "Disabled".into(),
        cached_blobs: 0,
        secret_chat_count: 0,
        environment: "Production".into(),
        avatar_bytes: None,
    });
    snap.two_step = two_step;
    snap
}

#[test]
fn login_password_screen_supports_forgot_password_recovery_and_cancel() {
    {
        let mut snap = conversation();
        snap.auth = AuthStage::EnterPassword {
            hint: "pet".into(),
            has_recovery: true,
        };
        snap.connection = ConnectionStatus::Connected;

        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

        robot.find_by_text("Hint: pet").assert_exists();
        assert!(robot.find_by_tag("auth-forgot-password").click());
        robot.wait_for_motion();
        assert!(
            commands
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::RequestPasswordRecovery))
        );
    }

    let mut rec_snap = conversation();
    rec_snap.auth = AuthStage::RecoverPassword {
        hint: "pet".into(),
        email_pattern: "a***@b***.com".into(),
    };
    rec_snap.connection = ConnectionStatus::Connected;
    let rec_cmds = Rc::new(RefCell::new(Vec::new()));
    let rec_sink = Rc::clone(&rec_cmds);
    let mut rec_robot = render(rec_snap, move |cmd| rec_sink.borrow_mut().push(cmd));

    rec_robot
        .find_by_tag("auth-recover-password-form")
        .assert_exists();
    assert!(rec_robot.find_by_tag("auth-recovery-code-input").click());
    rec_robot.wait_for_motion();
    assert!(rec_robot.shell_mut().on_paste("654321"));
    rec_robot.wait_for_motion();
    assert!(rec_robot.find_by_tag("auth-recovery-submit").click());
    rec_robot.wait_for_motion();
    assert!(rec_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SubmitPasswordRecoveryCode { code } if code == "654321"
    )));

    assert!(rec_robot.find_by_tag("auth-recovery-back").click());
    rec_robot.wait_for_motion();
    assert!(
        rec_cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CancelPasswordRecovery))
    );
}

#[test]
fn settings_two_step_guards_unloaded_manages_pending_email_and_confirms_disable() {
    // 1. Unloaded dialog blocks password forms and dispatches LoadTwoStepSettings.
    {
        let unloaded_snap = settings_snapshot(TwoStepState::default());
        let cmds_unloaded = Rc::new(RefCell::new(Vec::new()));
        let sink_u = Rc::clone(&cmds_unloaded);
        let mut robot_u = render(unloaded_snap, move |cmd| sink_u.borrow_mut().push(cmd));

        open_two_step_from_settings(&mut robot_u);

        robot_u.find_by_tag("two-step-dialog").assert_exists();
        robot_u.find_by_tag("two-step-unloaded").assert_exists();
        assert!(!robot_u.find_by_tag("two-step-save-password").exists());
        assert!(
            cmds_unloaded
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::LoadTwoStepSettings))
        );
    }

    // 2. Loaded state with pending recovery email + 2-step Turn Off confirmation.
    let loaded_snap = settings_snapshot(TwoStepState {
        loaded: true,
        has_password: true,
        has_recovery: false,
        hint: "my cat".into(),
        email_unconfirmed_pattern: Some("u***@e***.com".into()),
        ..TwoStepState::default()
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(loaded_snap, move |cmd| sink.borrow_mut().push(cmd));

    open_two_step_from_settings(&mut robot);

    robot.find_by_tag("two-step-summary").assert_exists();
    robot.find_by_tag("two-step-pending-email").assert_exists();

    assert!(robot.find_by_tag("two-step-email-resend").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ResendTwoStepEmail))
    );

    assert!(robot.find_by_tag("two-step-email-code-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("112233"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("two-step-email-confirm").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ConfirmTwoStepEmail { code } if code == "112233"
    )));

    assert!(robot.find_by_tag("two-step-email-cancel").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CancelTwoStepEmail))
    );

    let dialog = robot
        .find_by_tag("two-step-dialog")
        .bounds()
        .expect("two-step dialog");
    scroll_to(
        &mut robot,
        "two-step-current-password",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("two-step-current-password").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("hunter2"));
    robot.wait_for_motion();

    scroll_to(
        &mut robot,
        "two-step-disable-btn",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("two-step-disable-btn").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DisableTwoStepPassword { .. }))
    );

    robot.find_by_text("Confirm Turn Off").assert_exists();
    assert!(robot.find_by_text("Confirm Turn Off").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DisableTwoStepPassword { current_password } if current_password == "hunter2"
    )));
}

#[test]
fn confirmed_two_step_change_clears_password_and_email_code_fields() {
    let initial = settings_snapshot(TwoStepState {
        loaded: true,
        has_password: true,
        has_recovery: false,
        hint: "old hint".into(),
        email_unconfirmed_pattern: Some("u***@e***.com".into()),
        completed_seq: 0,
        ..TwoStepState::default()
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let updates = coroflow::MutableStateFlow::new(initial.clone());
    let server = updates.clone();
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if matches!(cmd, ClientCommand::ConfirmTwoStepEmail { .. }) {
            server.update(|snap| {
                let mut next = snap.clone();
                next.two_step.completed_seq += 1;
                next.two_step.status_message = Some("Recovery email confirmed".into());
                next
            });
        }
        sink.borrow_mut().push(cmd);
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(initial, observer, None);

    open_two_step_from_settings(&mut robot);

    // Fill both the email code and current password inputs before confirming.
    assert!(robot.find_by_tag("two-step-email-code-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("778899"));
    robot.wait_for_motion();

    let dialog = robot
        .find_by_tag("two-step-dialog")
        .bounds()
        .expect("two-step dialog");
    scroll_to(
        &mut robot,
        "two-step-current-password",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("two-step-current-password").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("ephemeral-pw"));
    robot.wait_for_motion();

    // Scroll back up to Confirm Email; server replies with completed_seq = 1.
    scroll_to(
        &mut robot,
        "two-step-email-confirm",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("two-step-email-confirm").click());
    robot.wait_for_motion();
    robot.find_by_tag("two-step-status").assert_exists();

    // After confirmation cleared fields, attempting to save password sees empty current password
    // and shows the local error instead of dispatching another SaveTwoStepPassword command.
    commands.borrow_mut().clear();
    scroll_to(
        &mut robot,
        "two-step-save-password",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("two-step-save-password").click());
    robot.wait_for_motion();
    robot.find_by_tag("two-step-error").assert_exists();
    assert!(commands.borrow().is_empty());
}
