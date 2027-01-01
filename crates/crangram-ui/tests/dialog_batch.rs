//! Headless UI verification for pinned dialog reordering, multi-select batch actions with
//! two-step clear confirmation, and partial-failure outcome banner (`D03`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ChatId, ClientCommand, DialogBatchAction, DialogBatchFailure, DialogBatchSummary,
    DialogSummary, FolderTab,
};
use cranpose::prelude::PointerSource;
use support::{conversation, render};

fn dialog_row(id: ChatId, title: &str, pinned: bool, unread_count: u32) -> DialogSummary {
    let mut base = conversation().dialogs.remove(0);
    base.id = id;
    base.title = title.into();
    base.pinned = pinned;
    base.unread_count = unread_count;
    base.draft = None;
    base
}

#[test]
fn pin_menu_in_a_custom_folder_targets_the_filter() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let alice = ChatId::User(10);
    let bob = ChatId::User(20);
    let mut snap = conversation();
    snap.active_chat = None;
    snap.active_folder_id = 3;
    snap.folders = vec![FolderTab {
        id: 3,
        title: "Work".into(),
        unread_count: 0,
    }];
    snap.dialogs = vec![
        dialog_row(alice, "Alice", true, 0),
        dialog_row(bob, "Bob", true, 0),
    ];
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.shell_mut().set_pointer_source(PointerSource::Touch);
    assert!(robot.find_by_text("Alice").long_press());
    robot.wait_for_motion();
    robot.find_by_tag("dialog-action-pin-down").assert_exists();
    assert!(robot.find_by_text("Unpin from folder").click());
    robot.wait_for_idle();
    assert!(commands.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::SetFolderPin {folder_id: 3, chat, pinned: false} if *chat == alice
    )));
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::PinDialog { .. }))
    );
}

#[test]
fn pinned_dialog_reorder_and_batch_multi_select_flow() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let alice = ChatId::User(10);
    let bob = ChatId::User(20);
    let carol = ChatId::User(30);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.folders = vec![FolderTab {
        id: 0,
        title: "All Chats".into(),
        unread_count: 3,
    }];
    snap.dialogs = vec![
        dialog_row(alice, "Alice", true, 1),
        dialog_row(bob, "Bob", true, 2),
        dialog_row(carol, "Carol", false, 0),
    ];

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.shell_mut().set_pointer_source(PointerSource::Touch);

    // 1. Long-press first pinned chat -> Move pin down dispatches ReorderPinnedDialogs([bob, alice]).
    assert!(robot.find_by_text("Alice").long_press());
    robot.wait_for_motion();
    robot.find_by_tag("dialog-action-pin-down").assert_exists();
    assert!(robot.find_by_tag("dialog-action-pin-down").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ReorderPinnedDialogs { folder_id: 0, order }
            if order == &[bob, alice]
    )));

    // 2. Enter multi-select via quick actions -> select Alice and Bob -> verify 2-step Clear.
    assert!(robot.find_by_text("Alice").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("dialog-action-select").click());
    robot.wait_for_motion();
    robot.find_by_tag("dialog-batch-bar").assert_exists();

    assert!(robot.find_by_text("Bob").click());
    robot.wait_for_motion();
    robot.find_by_text("2 selected").assert_exists();

    // First click on Clear asks for confirmation without dispatching BatchDialogs yet.
    assert!(robot.find_by_tag("dialog-batch-clear").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::BatchDialogs { .. }))
    );
    assert!(robot.find_by_tag("dialog-batch-clear-confirm").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::BatchDialogs {
            action: DialogBatchAction::ClearHistory,
            chats,
        } if chats == &[alice, bob]
    )));
}

#[test]
fn batch_partial_failure_summary_renders_reasons_and_dismisses() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.dialog_batch = Some(DialogBatchSummary {
        action: DialogBatchAction::Archive,
        total: 2,
        succeeded: 1,
        failed: vec![DialogBatchFailure {
            chat_id: ChatId::Secret(99),
            title: "Secret Note".into(),
            reason: "Secret chats cannot be archived on Telegram".into(),
        }],
        in_progress: false,
    });

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_tag("dialog-batch-summary").assert_exists();
    robot
        .find_by_text("Archived 1 of 2 chats (1 failed)")
        .assert_exists();
    robot.find_by_tag("dialog-batch-failures").assert_exists();
    robot
        .find_by_text("Secret Note: Secret chats cannot be archived on Telegram")
        .assert_exists();

    assert!(robot.find_by_tag("dialog-batch-dismiss").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DismissDialogBatchSummary))
    );
}

#[test]
fn swapping_selection_resets_clear_confirmation_even_at_same_count() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let alice = ChatId::User(10);
    let bob = ChatId::User(20);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.folders = vec![FolderTab {
        id: 0,
        title: "All Chats".into(),
        unread_count: 0,
    }];
    snap.dialogs = vec![
        dialog_row(alice, "Alice", false, 0),
        dialog_row(bob, "Bob", false, 0),
    ];

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Enter multi-select with Alice selected (count = 1), arm Clear confirmation.
    assert!(robot.find_by_text("Alice").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("dialog-action-select").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("dialog-batch-clear").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("dialog-batch-clear-confirm")
        .assert_exists();

    // Swap selection from {Alice} to {Bob} (same selection size 1 -> 2 -> 1):
    // confirmation must reset so Bob cannot inherit Alice's Clear confirmation.
    assert!(robot.find_by_text("Bob").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Alice").click());
    robot.wait_for_motion();
    robot.find_by_text("1 selected").assert_exists();
    assert!(!robot.find_by_tag("dialog-batch-clear-confirm").exists());
    robot.find_by_tag("dialog-batch-clear").assert_exists();

    // Arming Clear on Bob now requires a fresh click before confirmation appears.
    assert!(robot.find_by_tag("dialog-batch-clear").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::BatchDialogs { .. }))
    );
    assert!(robot.find_by_tag("dialog-batch-clear-confirm").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::BatchDialogs {
            action: DialogBatchAction::ClearHistory,
            chats,
        } if chats == &[bob]
    )));
}
