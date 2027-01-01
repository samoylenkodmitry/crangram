//! Headless UI verification for the Chat Folders manager: creating, editing inclusion/exclusion
//! and pinned rules, reordering, and two-step delete confirmation (`D01`).

#![cfg(feature = "preview")]

#[path = "support/choice.rs"]
mod choice;
#[path = "support/scroll.rs"]
mod scroll;
mod support;
#[path = "support/switch.rs"]
mod switch;
#[path = "support/tab.rs"]
mod tab;
use std::{cell::RefCell, rc::Rc};

use choice::{Check, assert_checkbox};
use crangram_client::{ChatId, ClientCommand, FolderRule, FolderTab};
use cranpose::ToggleableState;
use scroll::scroll_to;
use support::{CHAT, conversation, render};
use switch::assert_switch;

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

    support::open_settings(&mut robot);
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
    assert_switch(
        &mut robot,
        "folder-flag-exclude-muted",
        ToggleableState::Off,
    );
    assert!(robot.find_by_tag("folder-flag-exclude-muted").click());
    robot.wait_for_motion();
    assert_switch(&mut robot, "folder-flag-exclude-muted", ToggleableState::On);
    tab::assert_tabs(
        &mut robot,
        &[
            ("folder-bucket-pinned", false),
            ("folder-bucket-include", true),
            ("folder-bucket-exclude", false),
        ],
    );
    scroll_to(&mut robot, "folder-bucket-pinned", 680.);
    assert!(robot.find_by_tag("folder-bucket-pinned").click());
    robot.wait_for_motion();
    tab::assert_tabs(
        &mut robot,
        &[
            ("folder-bucket-pinned", true),
            ("folder-bucket-include", false),
            ("folder-bucket-exclude", false),
        ],
    );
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

fn labeled_folders(premium: bool, enabled: bool) -> crangram_client::AppSnapshot {
    use crangram_client::{AccountProfile, FolderTagColor, model::FolderPage};
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        user_id: 12,
        premium,
        ..Default::default()
    });
    snap.folder_editor.tags_enabled = enabled;
    snap.folder_rules.clear();
    snap.folder_pages.clear();
    snap.folders = vec![FolderTab {
        id: 0,
        title: "All Chats".into(),
        unread_count: 0,
    }];
    snap.folder_pages.push(FolderPage {
        folder_id: 0,
        dialogs: snap.dialogs.clone().into(),
    });
    for (id, title, color) in [
        (2, "Work", FolderTagColor::Red),
        (3, "Team", FolderTagColor::Hidden),
        (4, "Travel", FolderTagColor::Violet),
    ] {
        let mut folder = FolderRule {
            id,
            title: title.into(),
            groups: true,
            ..Default::default()
        };
        folder.appearance.select_tag(color);
        snap.folder_rules.push(folder);
        snap.folders.push(FolderTab {
            id,
            title: title.into(),
            unread_count: 0,
        });
        snap.folder_pages.push(FolderPage {
            folder_id: id,
            dialogs: snap.dialogs.clone().into(),
        });
    }
    snap
}

#[test]
fn dialog_tags_follow_confirmed_membership_order_and_visibility() {
    let snap = labeled_folders(true, true);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snap, observer, Some(Rc::clone(&time)));
    robot.shell_mut().set_buffer_size(320, 568);
    time.advance_until_idle();
    robot.wait_for_motion();
    let label = |id| format!("folder-tag-{}-{id}", CHAT.stable_key());
    let work = robot
        .find_by_tag(&label(2))
        .bounds()
        .expect("visible work tag");
    let travel = robot
        .find_by_tag(&label(4))
        .bounds()
        .expect("visible travel tag");
    assert!(work.x < travel.x || work.y < travel.y);
    assert!(!robot.find_by_tag(&label(0)).exists());
    assert!(!robot.find_by_tag(&label(3)).exists());
    let mut next = updates.value();
    next.active_folder_id = 4;
    next.folder_pages
        .retain(|page| !matches!(page.folder_id, 2 | 4));
    updates.set(next);
    time.advance_until_idle();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag(&label(2)).exists());
    robot.find_by_tag(&label(4)).assert_exists();
    let mut next = updates.value();
    next.folder_editor.tags_enabled = false;
    updates.set(next);
    time.advance_until_idle();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag(&label(4)).exists());
}

#[test]
fn folder_editor_saves_explicit_color_only_on_eligible_accounts() {
    use crangram_client::FolderTagColor;
    for (premium, enabled) in [(false, true), (true, false), (true, true)] {
        let commands = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&commands);
        let mut snapshot = labeled_folders(premium, enabled);
        snapshot.folder_editor.limits.folders = Some(if premium { 7 } else { 3 });
        let updates = coroflow::MutableStateFlow::new(snapshot.clone());
        let observer = crangram_ui::PreviewCommands::new(move |cmd| {
            log.borrow_mut().push(cmd);
        })
        .with_snapshots(updates.as_state_flow());
        let time = Rc::new(coroflow::TestScheduler::new());
        let mut robot = support::render_commands(snapshot, observer, Some(Rc::clone(&time)));
        time.advance_until_idle();
        support::open_settings(&mut robot);
        robot.wait_for_motion();
        scroll_to(&mut robot, "settings-folders", 600.0);
        assert!(robot.find_by_tag("settings-folders").click());
        robot.wait_for_motion();
        assert_eq!(robot.find_by_tag("folder-tags-toggle").exists(), premium);
        assert!(
            commands
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::LoadAccountLimits))
        );
        let usage = if premium {
            "3 of 7 folders"
        } else {
            "Folder limit reached · 3 of 3"
        };
        robot.find_by_text(usage).assert_exists();
        if !enabled {
            assert!(robot.find_by_tag("folder-tags-toggle").click());
            robot.wait_for_motion();
            assert!(commands.borrow().iter().any(|cmd| matches!(
                cmd,
                ClientCommand::SetFolderTags(crangram_client::FolderTagVisibility::Show)
            )));
        }
        if premium {
            scroll_to(&mut robot, "folder-down-0", 640.);
            assert!(!robot.find_by_tag("folder-delete-0").exists());
            assert!(!robot.find_by_tag("folder-edit-0").exists());
            assert!(robot.find_by_tag("folder-down-0").click());
            robot.wait_for_motion();
            assert!(commands.borrow().iter().any(|cmd| matches!(
                cmd, ClientCommand::ReorderFolders(order) if order.as_slice() == [2, 0, 3, 4]
            )));
        } else {
            assert!(!robot.find_by_tag("folder-down-0").exists());
        }
        scroll_to(&mut robot, "folder-edit-2", 640.);
        assert!(robot.find_by_tag("folder-edit-2").click());
        robot.wait_for_motion();
        if !premium || !enabled {
            assert!(!robot.find_by_tag("folder-color-Red").exists());
            continue;
        }
        assert_checkbox(
            &mut robot,
            "folder-color-Red",
            Check {
                checked: true,
                enabled: true,
            },
        );
        scroll_to(&mut robot, "folder-color-Blue", 640.);
        assert!(robot.find_by_tag("folder-color-Blue").click());
        robot.wait_for_motion();
        assert_checkbox(
            &mut robot,
            "folder-color-Blue",
            Check {
                checked: true,
                enabled: true,
            },
        );
        assert_checkbox(
            &mut robot,
            "folder-color-Red",
            Check {
                checked: false,
                enabled: true,
            },
        );
        scroll_to(&mut robot, "folder-editor-save", 680.);
        assert!(robot.find_by_tag("folder-editor-save").click());
        robot.wait_for_motion();
        assert!(commands.borrow().iter().any(|cmd| matches!(
            cmd, ClientCommand::EditFolder { original, rule }
                if original.id == 2 && original.appearance.tag() == Some(FolderTagColor::Red)
                    && rule.id == 2 && rule.appearance.tag() == Some(FolderTagColor::Blue)
        )));
        let mut next = updates.value();
        next.folder_editor.error = Some("Telegram rejected the folder update".into());
        updates.set(next);
        time.advance_until_idle();
        robot.wait_for_motion();
        robot.find_by_tag("folder-save-error").assert_exists();
        assert_checkbox(
            &mut robot,
            "folder-color-Blue",
            Check {
                checked: true,
                enabled: true,
            },
        );
        let mut next = updates.value();
        next.folder_rules[0].title = "Remote".into();
        updates.set(next);
        time.advance_until_idle();
        robot.wait_for_motion();
        let tree =
            cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("screen");
        let heading = tree.find_by_tag("folder-conflict").expect("warning");
        assert!(heading.focusable && !heading.clickable);
        let load = tree.find_by_tag("folder-reload").expect("reload action");
        assert!(load.clickable && load.focusable);
        assert!(
            load.label
                .as_deref()
                .is_some_and(|label| label.contains("discard local edits"))
        );
        assert!(
            load.layout_bounds.y
                < tree
                    .find_by_tag("folder-title-input")
                    .expect("name")
                    .layout_bounds
                    .y
        );
        // Focus starts on the warning. Enter alone cannot discard anything.
        use cranpose::prelude::{Key, KeyEvent};
        for key in [Key::Enter, Key::Tab, Key::Enter] {
            robot.shell_mut().on_key_event(&KeyEvent::key_down(key, ""));
            robot.shell_mut().on_key_event(&KeyEvent::key_up(key));
            time.run_current();
            robot.wait_for_motion();
            if key == Key::Tab {
                robot.find_by_tag("folder-conflict").assert_exists();
            }
        }
        assert!(!robot.find_by_tag("folder-conflict").exists());
        assert_checkbox(
            &mut robot,
            "folder-color-Red",
            Check {
                checked: true,
                enabled: true,
            },
        );
    }
}
