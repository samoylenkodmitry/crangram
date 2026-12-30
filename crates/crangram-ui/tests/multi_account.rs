//! Headless UI tests for multi-account switching, Add Account cancellation,
//! independent per-account sign-out confirmation, free 3-account limit, and
//! cross-account notification routing (`A05`).

#![cfg(feature = "preview")]

mod support;

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Mutex, PoisonError},
};

use crangram_client::{
    AccountKey, AccountProfile, AccountSummary, AccountsState, AuthStage, ClientCommand,
};
use crangram_mtproto::Environment;
use cranpose_services::{clear_opened_links, publish_opened_link};
use support::{conversation, render};

static HOST: Mutex<()> = Mutex::new(());

fn account(uid: i64, name: &str, username: &str, active: bool) -> AccountSummary {
    AccountSummary {
        key: AccountKey::new(Environment::Production, uid),
        display_name: name.into(),
        username: Some(username.into()),
        phone: None,
        dc_id: 2,
        active,
    }
}

fn alice_profile() -> AccountProfile {
    AccountProfile {
        premium: false,
        user_id: 101,
        first_name: "Alice".into(),
        last_name: String::new(),
        username: Some("alice".into()),
        phone: None,
        dc_id: 2,
        environment: "Production".into(),
        secret_chat_count: 0,
        cached_blobs: 0,
        push_status: "Local only".into(),
        avatar_bytes: None,
    }
}

#[test]
fn settings_switches_adds_signs_out_independently_and_enforces_free_limit() {
    let _guard = HOST.lock().unwrap_or_else(PoisonError::into_inner);
    clear_opened_links();
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(alice_profile());
    snap.accounts = AccountsState {
        accounts: vec![
            account(101, "Alice", "alice", true),
            account(202, "Bob", "bob", false),
        ],
        active_account: Some(AccountKey::new(Environment::Production, 101)),
        return_to_account: None,
        error: None,
    };

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("settings-accounts").click());
    robot.wait_for_motion();

    assert!(robot.find_by_tag("accounts-dialog").exists());
    assert!(robot.find_by_text("Accounts (2 / 3)").exists());
    assert!(robot.find_by_tag("account-active-badge-101").exists());
    assert!(robot.find_by_tag("account-switch-202").exists());

    // Two-step sign-out confirmation for inactive Account Bob.
    assert!(robot.find_by_tag("account-signout-202").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Sign out this account?").exists());
    assert!(robot.find_by_text("Confirm").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SignOutAccount(key) if *key == AccountKey::new(Environment::Production, 202)
    )));

    // Switch to Bob.
    assert!(robot.find_by_tag("account-switch-202").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SwitchAccount(key) if *key == AccountKey::new(Environment::Production, 202)
    )));

    drop(robot);

    // Reopen settings to verify Add Account dispatch.
    commands.borrow_mut().clear();
    let sink2 = Rc::clone(&commands);
    let mut snap2 = conversation();
    snap2.active_chat = None;
    snap2.profile = Some(alice_profile());
    snap2.accounts = AccountsState {
        accounts: vec![
            account(101, "Alice", "alice", true),
            account(202, "Bob", "bob", false),
        ],
        active_account: Some(AccountKey::new(Environment::Production, 101)),
        return_to_account: None,
        error: None,
    };
    let mut robot2 = render(snap2, move |cmd| sink2.borrow_mut().push(cmd));
    robot2.wait_for_motion();
    assert!(robot2.find_by_tag("open-settings-btn").click());
    robot2.wait_for_motion();
    assert!(robot2.find_by_tag("settings-accounts").click());
    robot2.wait_for_motion();
    assert!(robot2.find_by_tag("settings-add-account").click());
    robot2.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::StartAddAccount))
    );
    drop(robot2);

    // At 3 / 3 free accounts, Add Account is replaced by the free-tier note.
    let mut snap3 = conversation();
    snap3.active_chat = None;
    snap3.profile = Some(alice_profile());
    snap3.accounts = AccountsState {
        accounts: vec![
            account(101, "Alice", "alice", true),
            account(202, "Bob", "bob", false),
            account(303, "Carol", "carol", false),
        ],
        active_account: Some(AccountKey::new(Environment::Production, 101)),
        return_to_account: None,
        error: None,
    };
    let mut robot3 = render(snap3, |_| {});
    robot3.wait_for_motion();
    assert!(robot3.find_by_tag("open-settings-btn").click());
    robot3.wait_for_motion();
    assert!(robot3.find_by_tag("settings-accounts").click());
    robot3.wait_for_motion();
    assert!(robot3.find_by_text("Accounts (3 / 3)").exists());
    assert!(!robot3.find_by_tag("settings-add-account").exists());
    assert!(robot3.find_by_tag("settings-accounts-limit-note").exists());
}

#[test]
fn auth_view_cancels_add_account_and_notification_routes_to_stored_account_only() {
    let _guard = HOST.lock().unwrap_or_else(PoisonError::into_inner);
    clear_opened_links();

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.auth = AuthStage::EnterPhone {
        env: Environment::Production,
    };
    snap.accounts = AccountsState {
        accounts: vec![account(101, "Alice", "alice", true)],
        active_account: Some(AccountKey::new(Environment::Production, 101)),
        return_to_account: Some(AccountKey::new(Environment::Production, 101)),
        error: None,
    };

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(360, 720);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("auth-cancel-add-account").exists());
    assert!(robot.find_by_text("Cancel — Back to Alice").exists());
    assert!(robot.find_by_tag("auth-cancel-add-account").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CancelAddAccount))
    );
    drop(robot);

    // Cross-account notification tap routes stored Bob but rejects unknown 999.
    commands.borrow_mut().clear();
    let sink2 = Rc::clone(&commands);
    let mut authorized = conversation();
    authorized.profile = Some(alice_profile());
    authorized.accounts = AccountsState {
        accounts: vec![
            account(101, "Alice", "alice", true),
            account(202, "Bob", "bob", false),
        ],
        active_account: Some(AccountKey::new(Environment::Production, 101)),
        return_to_account: None,
        error: None,
    };
    let mut robot2 = render(authorized, move |cmd| sink2.borrow_mut().push(cmd));
    robot2.set_viewport(360, 720);
    robot2.wait_for_motion();

    let bob_link = "crangram://notification/production/202/user/55/9";
    let unknown_link = "crangram://notification/production/999/user/55/9";
    publish_opened_link(unknown_link);
    publish_opened_link(bob_link);
    robot2.wait_for_motion();

    let opened: Vec<String> = commands
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::OpenNotification(link) => Some(link.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(opened, vec![bob_link.to_owned()]);
}
