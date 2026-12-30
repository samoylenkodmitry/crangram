//! Headless UI tests for Telegram Passport vault & bot authorization review (`README.md:1137`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    ClientCommand, PassportAuthFormView, PassportAuthRequest, PassportFieldValues,
    PassportRequiredItem, PassportState, PassportValueKind, PassportVaultEntry,
};
use crangram_ui::PreviewCommands;
use scroll::scroll_to;
use support::{Robot, conversation, render, render_commands};

fn paste_into(robot: &mut Robot, tag: &str, text: &str) {
    assert!(robot.find_by_tag(tag).click(), "click {tag}");
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste(text), "paste into {tag}");
    robot.wait_for_motion();
}

#[test]
fn settings_passport_opens_unlocks_saves_and_confirms_delete() {
    let mut snap = conversation();
    snap.active_chat = None;

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);

    // Open Settings -> Telegram Passport.
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-passport", 600.0);
    assert!(robot.find_by_tag("settings-passport").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::OpenPassport))
    );

    // Locked vault renders unlock card and dispatches UnlockPassport.
    let mut locked = snap.clone();
    locked.passport = PassportState {
        open: true,
        unlocked: false,
        ..PassportState::default()
    };
    snapshots.set(locked);
    robot.wait_for_motion();
    robot.find_by_tag("passport-unlock-card").assert_exists();
    paste_into(&mut robot, "passport-password-input", "cloud-pass-2026");
    assert!(robot.find_by_tag("passport-unlock-btn").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::UnlockPassport { password } if password == "cloud-pass-2026"
    )));

    // Unlocked vault lets the user enter Personal Details and save.
    let mut unlocked = snap;
    unlocked.passport = PassportState {
        open: true,
        unlocked: true,
        entries: vec![PassportVaultEntry {
            kind: PassportValueKind::PersonalDetails,
            fields: PassportFieldValues {
                first_name: "Ada".into(),
                last_name: "Lovelace".into(),
                country_code: "GB".into(),
                ..PassportFieldValues::default()
            },
            value_hash: vec![1, 2, 3, 4],
            data_hash: vec![5; 32],
            decrypted: true,
        }],
        ..PassportState::default()
    };
    snapshots.set(unlocked);
    robot.wait_for_motion();
    robot.find_by_tag("passport-vault-section").assert_exists();
    robot.find_by_text("Ada Lovelace").assert_exists();

    // First Delete tap arms 2-step confirmation without deleting immediately.
    assert!(
        robot
            .find_by_tag("passport-delete-personal_details")
            .click()
    );
    robot.wait_for_motion();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::DeletePassportValue { .. })),
        "Passport delete must wait for explicit confirmation"
    );
    assert!(robot.find_by_text("Confirm Delete").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::DeletePassportValue {
            kind: PassportValueKind::PersonalDetails
        }
    )));

    scroll_to(&mut robot, "passport-field-first-name", 700.0);
    paste_into(&mut robot, "passport-field-first-name", "Grace");
    scroll_to(&mut robot, "passport-field-last-name", 700.0);
    paste_into(&mut robot, "passport-field-last-name", "Hopper");
    scroll_to(&mut robot, "passport-field-country", 700.0);
    paste_into(&mut robot, "passport-field-country", "US");
    scroll_to(&mut robot, "passport-save-btn", 730.0);
    assert!(robot.find_by_tag("passport-save-btn").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SavePassportValue {
            kind: PassportValueKind::PersonalDetails,
            fields,
        } if fields.first_name == "Grace" && fields.last_name == "Hopper" && fields.country_code == "US"
    )));
}

#[test]
fn passport_bot_authorization_review_accepts_and_declines() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.passport = PassportState {
        open: true,
        unlocked: true,
        entries: vec![PassportVaultEntry {
            kind: PassportValueKind::PersonalDetails,
            fields: PassportFieldValues {
                first_name: "Ada".into(),
                last_name: "Lovelace".into(),
                country_code: "GB".into(),
                ..PassportFieldValues::default()
            },
            value_hash: vec![9; 32],
            data_hash: vec![7; 32],
            decrypted: true,
        }],
        auth_form: Some(PassportAuthFormView {
            request: PassportAuthRequest {
                bot_id: 777,
                scope: r#"{"data":["personal_details"],"v":1}"#.into(),
                public_key: "-----BEGIN RSA PUBLIC KEY-----\nTEST\n-----END RSA PUBLIC KEY-----"
                    .into(),
                nonce: "nonce-123".into(),
                callback_url: None,
            },
            bot_name: "VerifyBot".into(),
            privacy_policy_url: Some("https://example.org/privacy".into()),
            required_items: vec![PassportRequiredItem {
                kind: PassportValueKind::PersonalDetails,
                present_in_vault: true,
                error_message: None,
            }],
            accepted: false,
        }),
        ..PassportState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("passport-auth-review").assert_exists();
    robot
        .find_by_text("VerifyBot requests Passport access")
        .assert_exists();

    assert!(robot.find_by_tag("passport-auth-accept-btn").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::AcceptPassportAuthorization))
    );

    assert!(robot.find_by_tag("passport-auth-decline-btn").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::DismissPassportAuthForm))
    );
}
