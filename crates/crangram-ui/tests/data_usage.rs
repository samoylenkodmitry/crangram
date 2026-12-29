//! Headless UI tests for Data & Auto-Download settings (per-network rules,
//! media limits, data usage totals, and reset confirmation) (`M13`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ClientCommand, DataUsageSettingsState, DataUsageTotals, MediaUsageKind, NetworkKind,
    TransferDirection,
};
use scroll::scroll_to;
use support::{conversation, render};

#[test]
fn data_usage_settings_rules_per_network_and_reset_dispatch_commands() {
    let mut snap = conversation();
    snap.active_chat = None;
    let mut usage = DataUsageTotals::default();
    usage.record(MediaUsageKind::Photos, TransferDirection::Received, 4096);
    usage.record(
        MediaUsageKind::Videos,
        TransferDirection::Received,
        2_097_152,
    );
    snap.data_usage = DataUsageSettingsState {
        usage,
        loaded_from_server: true,
        ..DataUsageSettingsState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();

    scroll_to(&mut robot, "settings-data-usage", 600.0);
    assert!(robot.find_by_tag("settings-data-usage").click());
    robot.wait_for_motion();

    robot.find_by_tag("data-usage-dialog").assert_exists();
    assert!(
        sent.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadAutoDownloadSettings)),
        "expected LoadAutoDownloadSettings on dialog open"
    );

    // Switch to Cellular, toggle photo limit preset, and save.
    assert!(robot.find_by_tag("data-net-cellular").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("data-limit-photo").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("data-autodl-save").click());
    robot.wait_for_motion();

    assert!(
        sent.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SetActiveNetwork(NetworkKind::Cellular))),
        "expected SetActiveNetwork(Cellular), got {:?}",
        sent.borrow()
    );
    assert!(
        sent.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SaveAutoDownloadRules {
                network: NetworkKind::Cellular,
                rules,
            } if rules.photo_size_max == 10_485_760
        )),
        "expected SaveAutoDownloadRules for Cellular with 10 MB photo limit, got {:?}",
        sent.borrow()
    );

    // Scroll down to data usage totals & reset confirmation.
    let dialog = robot
        .find_by_tag("data-usage-dialog")
        .bounds()
        .expect("data-usage-dialog bounds");
    scroll_to(
        &mut robot,
        "data-usage-reset-btn",
        dialog.y + dialog.height - 16.0,
    );
    robot.find_by_tag("data-usage-total").assert_exists();
    assert!(robot.find_by_tag("data-usage-reset-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Confirm Reset").click());
    robot.wait_for_motion();

    assert!(
        sent.borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ResetDataUsage)),
        "expected ResetDataUsage after confirmation, got {:?}",
        sent.borrow()
    );
}
