//! Headless UI tests for configurable Archive Behavior in Settings, timed snooze durations
//! in the dialog quick-action menu, and archived unread-mention surfacing (`D04`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    AccountProfile, ArchiveBehaviorPatch, ArchiveSettingsState, ArchivedMentionSummary, ChatId,
    ClientCommand, DialogSnoozeDeadline, SnoozeDuration,
};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

fn settings_snapshot(archive_settings: ArchiveSettingsState) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 7,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: Some("notmyname2".into()),
        phone: None,
        dc_id: 2,
        environment: "Production".into(),
        secret_chat_count: 0,
        cached_blobs: 0,
        push_status: "Inactive".into(),
        avatar_bytes: None,
    });
    snap.archive_settings = archive_settings;
    snap
}

#[test]
fn settings_archive_behavior_guards_unloaded_and_dispatches_load_and_patch() {
    // 1. Unloaded state hides toggles and exposes Load action.
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(
        settings_snapshot(ArchiveSettingsState {
            loaded: false,
            loading: false,
            ..ArchiveSettingsState::default()
        }),
        move |cmd| sink.borrow_mut().push(cmd),
    );
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-archive-loading", 600.0);
    robot
        .find_by_tag("settings-archive-loading")
        .assert_exists();
    assert!(!robot.find_by_tag("settings-archive-noncontacts").exists());
    assert!(robot.find_by_tag("settings-archive-load").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadArchiveSettings))
    );
    drop(robot);

    // 2. Loaded state displays all three toggles and dispatches full ArchiveBehaviorPatch on click.
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(
        settings_snapshot(ArchiveSettingsState {
            loaded: true,
            archive_and_mute_new_noncontact_peers: false,
            keep_archived_unmuted: true,
            keep_archived_folders: false,
            ..ArchiveSettingsState::default()
        }),
        move |cmd| sink.borrow_mut().push(cmd),
    );
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-archive-noncontacts", 600.0);
    assert!(robot.find_by_tag("settings-archive-noncontacts").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateArchiveSettings(ArchiveBehaviorPatch {
            archive_and_mute_new_noncontact_peers: true,
            keep_archived_unmuted: true,
            keep_archived_folders: false,
            hide_read_marks: None,
        })
    )));
}

#[test]
fn dialog_list_surfaces_archived_mentions_and_quick_menu_dispatches_timed_snooze() {
    let archived_chat = ChatId::Channel(202);
    let mut snap = conversation();
    snap.active_chat = None;
    snap.archived_mentions = vec![ArchivedMentionSummary {
        chat: archived_chat,
        title: "Archived Rust Alerts".into(),
        unread_mentions_count: 3,
        last_date: 1_700_000_200,
    }];
    snap.dialog_snooze_deadlines = vec![DialogSnoozeDeadline {
        chat: CHAT,
        mute_until: i32::MAX,
    }];

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(360, 680);
    robot.wait_for_motion();

    // 1. Archived unread mentions strip appears above dialogs and opens the archived chat on click.
    robot.find_by_tag("archived-mentions-strip").assert_exists();
    assert!(
        robot
            .find_by_tag(&format!(
                "archived-mention-open-{}",
                archived_chat.stable_key()
            ))
            .click()
    );
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChat(Some(c)) if *c == archived_chat))
    );

    // 2. Long-pressing a dialog opens quick actions with timed snooze presets fitting mobile width.
    robot
        .shell_mut()
        .set_pointer_source(cranpose::prelude::PointerSource::Touch);
    assert!(robot.find_by_text("Chat").long_press());
    robot.wait_for_motion();
    robot.find_by_tag("dialog-snooze-section").assert_exists();
    robot.find_by_tag("dialog-snooze-badge").assert_exists();
    let menu = robot
        .find_by_tag("row-action-menu")
        .bounds()
        .expect("row menu");
    assert!(
        menu.x > 0.0 && menu.x + menu.width < 360.0,
        "snooze menu fits narrow screen: {menu:?}"
    );
    assert!(robot.find_by_tag("dialog-snooze-8h").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SnoozeDialog {
            chat,
            duration: SnoozeDuration::EightHours,
        } if *chat == CHAT
    )));
}
