//! Headless UI verification for the Chat Folders manager: creating, editing inclusion/exclusion
//! and pinned rules, reordering, and two-step delete confirmation (`D01`).

#![cfg(feature = "preview")]

#[path = "support/choice.rs"]
mod choice;
#[path = "support/scroll.rs"]
mod scroll;
mod support;
use std::{cell::RefCell, rc::Rc};

use choice::{Check, assert_checkbox};
use crangram_client::{ChatId, ClientCommand, FolderRule, FolderTab};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

#[test]
fn settings_chat_folders_create_reorder_and_delete_flow() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    let base_dialog = snap.dialogs[0].clone();
    // Populate 25 cloud chats so the 25th peer is verified reachable without a 24-chat cap.
    for idx in 2_i64..=25 {
        let mut extra = base_dialog.clone();
        extra.id = ChatId::User(idx);
        extra.title = format!("Peer {idx}");
        extra.draft = None;
        snap.dialogs.push(extra);
    }
    let peer_25 = ChatId::User(25);
    snap.folders = vec![
        FolderTab {
            id: 0,
            title: "All Chats".into(),
            unread_count: 0,
        },
        FolderTab {
            id: 2,
            title: "Work".into(),
            unread_count: 0,
        },
        FolderTab {
            id: 3,
            title: "Friends".into(),
            unread_count: 0,
        },
    ];
    snap.folder_rules = vec![
        FolderRule {
            id: 2,
            title: "Work".into(),
            groups: true,
            ..FolderRule::default()
        },
        FolderRule {
            id: 3,
            title: "Friends".into(),
            contacts: true,
            ..FolderRule::default()
        },
    ];

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-folders", 600.0);
    assert!(robot.find_by_tag("settings-folders").click());
    robot.wait_for_motion();
    robot.find_by_tag("folder-manager-dialog").assert_exists();

    // 1. Reorder: move Friends (id=3) up before Work (id=2).
    assert!(robot.find_by_tag("folder-up-3").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ReorderFolders(order) if order == &[3, 2]))
    );

    // 2. Delete uses 2-step confirmation: clicking Delete alone does NOT dispatch DeleteFolder.
    assert!(robot.find_by_tag("folder-delete-2").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteFolder(_)))
    );
    assert!(robot.find_by_tag("folder-delete-confirm-2").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteFolder(2)))
    );

    // 3. Create new folder with title, rule flags, and pinned chat.
    assert!(robot.find_by_tag("folder-create-btn").click());
    robot.wait_for_motion();
    robot.find_by_text("New chat folder").assert_exists();
    assert!(robot.find_by_tag("folder-title-input").click());
    assert!(robot.shell_mut().on_paste("VIP"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("folder-icon").click());
    robot.wait_for_motion();
    assert!(!robot.shell_mut().on_paste("accidental input"));
    assert!(robot.find_by_text("😀").click());
    robot.wait_for_motion();
    robot.find_by_text("😀").assert_exists();
    assert!(robot.find_by_tag("folder-icon-clear").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("folder-icon-clear").exists());
    assert!(robot.find_by_tag("folder-icon").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("😁").click());
    robot.wait_for_motion();
    assert_checkbox(
        &mut robot,
        "folder-flag-exclude-muted",
        Check {
            checked: false,
            enabled: true,
        },
    );
    assert!(robot.find_by_tag("folder-flag-exclude-muted").click());
    robot.wait_for_motion();
    assert_checkbox(
        &mut robot,
        "folder-flag-exclude-muted",
        Check {
            checked: true,
            enabled: true,
        },
    );
    assert!(robot.find_by_tag("folder-bucket-pinned").click());
    robot.wait_for_motion();
    assert!(
        robot
            .find_by_tag(&format!("folder-peer-{}", CHAT.stable_key()))
            .click()
    );
    robot.wait_for_motion();
    let tag_25 = format!("folder-peer-{}", peer_25.stable_key());
    scroll_to(&mut robot, &tag_25, 680.0);
    assert!(robot.find_by_tag(&tag_25).click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "folder-editor-save", 700.0);
    assert!(robot.find_by_tag("folder-editor-save").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SaveFolder(rule)
            if rule.id == 0
                && rule.title == "VIP"
                && rule.appearance.icon.as_deref() == Some("😁")
                && rule.contacts
                && rule.exclude_muted
                && rule.pinned_peers == vec![CHAT, peer_25]
    )));
}
