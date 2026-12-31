//! Headless UI tests for Telegram Passkeys in Settings and pre-auth AuthView (`A04`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    AuthStage, ClientCommand, ConnectionStatus, PasskeyChallengeView, PasskeyEntry, PasskeysState,
};
use crangram_mtproto::Environment;
use crangram_ui::PreviewCommands;
use scroll::scroll_to;
use support::{conversation, render, render_commands};

#[test]
fn settings_passkeys_dialog_lists_creates_and_confirms_delete() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.passkeys = PasskeysState {
        loaded: true,
        passkeys: vec![PasskeyEntry {
            id: "pk-icloud".into(),
            name: "iCloud Keychain".into(),
            created_at: 1_760_000_100,
            software_emoji_id: None,
            last_used_at: Some(1_760_100_000),
        }],
        ..PasskeysState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-passkeys", 600.0);
    assert!(robot.find_by_tag("settings-passkeys").click());
    robot.wait_for_motion();

    robot.find_by_tag("passkeys-dialog").assert_exists();
    robot.find_by_text("iCloud Keychain").assert_exists();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::LoadPasskeys))
    );

    // Clicking Add Passkey requests a registration challenge.
    assert!(robot.find_by_tag("passkeys-add").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::InitPasskeyRegistration))
    );

    // First delete tap arms 2-step confirmation without deleting immediately.
    assert!(robot.find_by_tag("passkey-delete-pk-icloud").click());
    robot.wait_for_motion();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::DeletePasskey { .. })),
        "delete must wait for explicit confirmation"
    );
    assert!(robot.find_by_text("Confirm Delete").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::DeletePasskey { id } if id == "pk-icloud"
    )));
}

#[test]
fn auth_view_passkey_login_starts_and_cancels_challenge() {
    let mut snap = conversation();
    snap.auth = AuthStage::EnterPhone {
        env: Environment::Production,
    };
    snap.connection = ConnectionStatus::Connected;
    snap.profile = None;
    snap.dialogs.clear();
    snap.active_chat = None;
    snap.active_messages.clear();

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);

    assert!(robot.find_by_tag("auth-passkey-login").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::InitPasskeyLogin))
    );

    // When Telegram returns the challenge, AuthView renders the passkey assertion panel.
    let mut chal_snap = snap;
    chal_snap.passkeys.pending_login = Some(PasskeyChallengeView {
        rp_id: Some("telegram.org".into()),
        challenge_present: true,
        options_json: r#"{"rpId":"telegram.org","challenge":"abc"}"#.into(),
    });
    snapshots.set(chal_snap);
    robot.wait_for_motion();

    robot.find_by_tag("auth-passkey-panel").assert_exists();
    scroll_to(&mut robot, "auth-passkey-cancel", 700.0);
    assert!(robot.find_by_tag("auth-passkey-cancel").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::CancelPasskeyLogin))
    );
}
