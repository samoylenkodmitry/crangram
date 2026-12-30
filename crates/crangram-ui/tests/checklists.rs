//! Headless UI tests for collaborative checklists (`B06`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/choice.rs"]
mod choice;
mod support;
use choice::{Check, assert_checkbox};
use crangram_client::{ChecklistItemView, ClientCommand, MessageAttachment};
use support::{CHAT, conversation, render};

#[test]
fn outgoing_checklist_card_renders_progress_toggles_appends_and_edits() {
    let mut snap = conversation();
    snap.active_messages[0].outgoing = true;
    snap.active_messages[0].attachment = Some(MessageAttachment::Checklist {
        title: "Release checklist".into(),
        items: vec![
            ChecklistItemView {
                id: 1,
                title: "Build macOS".into(),
                completed: true,
                completed_by: Some(CHAT),
                completed_by_name: Some("Alice".into()),
                completed_date: Some(1_700_000_010),
            },
            ChecklistItemView {
                id: 2,
                title: "Build iOS".into(),
                completed: false,
                completed_by: None,
                completed_by_name: None,
                completed_date: None,
            },
        ],
        others_can_append: true,
        others_can_complete: true,
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("checklist-card-1").assert_exists();
    robot.find_by_text("1 of 2 completed").assert_exists();
    robot.find_by_text("Done by Alice").assert_exists();

    assert_checkbox(
        &mut robot,
        "checklist-toggle-1-2",
        Check {
            checked: false,
            enabled: true,
        },
    );
    assert_checkbox(
        &mut robot,
        "checklist-toggle-1-1",
        Check {
            checked: true,
            enabled: true,
        },
    );
    assert!(robot.find_by_tag("checklist-toggle-1-2").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ToggleChecklistItem {
            chat,
            message_id: 1,
            item_id: 2,
            completed: true,
        } if *chat == CHAT
    )));

    assert!(robot.find_by_tag("checklist-toggle-1-1").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ToggleChecklistItem {
            chat,
            message_id: 1,
            item_id: 1,
            completed: false,
        } if *chat == CHAT
    )));

    assert!(robot.find_by_tag("checklist-append-open-1").click());
    robot.wait_for_motion();
    robot.find_by_tag("checklist-append-dialog").assert_exists();
    assert!(robot.find_by_tag("checklist-append-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Ship docs"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("checklist-append-submit").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::AppendChecklistItems {
            chat,
            message_id: 1,
            items,
        } if *chat == CHAT && items == &["Ship docs".to_owned()]
    )));

    assert!(robot.find_by_tag("checklist-edit-1").click());
    robot.wait_for_motion();
    robot.find_by_tag("checklist-edit-dialog").assert_exists();
    assert!(robot.find_by_tag("checklist-edit-submit").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditChecklist(draft)
            if draft.chat == CHAT && draft.message_id == 1 && draft.title == "Release checklist"
    )));
}

#[test]
fn readonly_incoming_checklist_hides_append_edit_and_blocks_toggles() {
    let mut snap = conversation();
    snap.active_messages[0].outgoing = false;
    snap.active_messages[0].attachment = Some(MessageAttachment::Checklist {
        title: "Locked list".into(),
        items: vec![ChecklistItemView {
            id: 1,
            title: "Private task".into(),
            completed: false,
            completed_by: None,
            completed_by_name: None,
            completed_date: None,
        }],
        others_can_append: false,
        others_can_complete: false,
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("checklist-card-1").assert_exists();
    assert!(!robot.find_by_tag("checklist-edit-1").exists());
    assert!(!robot.find_by_tag("checklist-append-open-1").exists());

    assert_checkbox(
        &mut robot,
        "checklist-toggle-1-1",
        Check {
            checked: false,
            enabled: false,
        },
    );
    let _ = robot.find_by_tag("checklist-toggle-1-1").click();
    let _ = robot.find_by_tag("checklist-item-1-1").click();
    robot.wait_for_motion();
    assert!(commands.borrow().is_empty());
}

#[test]
fn attach_sheet_checklist_composer_validates_and_dispatches_create() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-checklist").click());
    robot.wait_for_motion();

    robot
        .find_by_tag("checklist-composer-dialog")
        .assert_exists();
    robot
        .find_by_tag("checklist-validation-error")
        .assert_exists();

    assert!(robot.find_by_tag("checklist-title-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Sprint tasks"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("checklist-task-input-0").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Verify checklist"));
    robot.wait_for_motion();
    // Second row is still blank, so validation keeps submit blocked.
    robot
        .find_by_tag("checklist-validation-error")
        .assert_exists();
    assert!(robot.find_by_tag("checklist-task-input-1").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Ship release"));
    robot.wait_for_motion();

    assert!(robot.find_by_tag("checklist-create-submit").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::CreateChecklist(draft)
            if draft.chat == CHAT
                && draft.title == "Sprint tasks"
                && draft.items == ["Verify checklist", "Ship release"]
    )));
}
