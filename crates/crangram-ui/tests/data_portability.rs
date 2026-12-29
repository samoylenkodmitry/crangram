//! Headless UI tests for Account Data Export & Message-History Import (`E10`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    AccountExportFormat, ClientCommand, DataPortabilityState, ExportJobPhase, HistoryImportPhase,
    HistoryImportPreview,
};
use crangram_ui::PreviewCommands;
use scroll::scroll_to;
use support::{CHAT, conversation, render, render_commands};

#[test]
fn data_portability_export_progress_cancel_and_history_import_dispatch_commands() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.data_portability = DataPortabilityState::default();

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-data-portability", 600.0);
    assert!(robot.find_by_tag("settings-data-portability").click());
    robot.wait_for_motion();

    robot.find_by_tag("data-portability-dialog").assert_exists();
    assert!(robot.find_by_tag("export-fmt-html").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("export-start-btn").click());
    robot.wait_for_motion();

    assert!(
        sent.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::StartAccountDataExport(opts)
                if opts.format == AccountExportFormat::Html && opts.include_messages
        )),
        "expected StartAccountDataExport(Html), got {:?}",
        sent.borrow()
    );

    // Push running export + ready-to-confirm history import state -> test cancel & confirm.
    let mut updated = snap;
    updated.data_portability = DataPortabilityState {
        export_phase: ExportJobPhase::Running {
            completed: 1,
            total: 4,
            current_label: "Exporting chats".into(),
        },
        import_phase: HistoryImportPhase::ReadyToConfirm(HistoryImportPreview {
            target_chat: CHAT,
            file_name: "_chat.txt".into(),
            supports_pm: true,
            supports_group: false,
            detected_title: Some("Alice".into()),
            confirm_text: Some("Import transcript into Alice?".into()),
        }),
        status_message: None,
        error: None,
    };
    snapshots.set(updated);
    robot.wait_for_motion();

    robot.find_by_tag("export-progress").assert_exists();
    assert!(robot.find_by_tag("export-cancel-btn").click());
    robot.wait_for_motion();

    let dialog = robot
        .find_by_tag("data-portability-dialog")
        .bounds()
        .expect("dialog bounds");
    scroll_to(
        &mut robot,
        "import-confirm-btn",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("import-confirm-btn").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::CancelAccountDataExport)),
        "expected CancelAccountDataExport, got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::ConfirmHistoryImport)),
        "expected ConfirmHistoryImport, got {cmds:?}"
    );
}

#[test]
fn data_portability_import_in_progress_cancel_dispatches_command() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.data_portability = DataPortabilityState {
        export_phase: ExportJobPhase::Idle,
        import_phase: HistoryImportPhase::Uploading { total_bytes: 2048 },
        status_message: None,
        error: None,
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-data-portability", 600.0);
    assert!(robot.find_by_tag("settings-data-portability").click());
    robot.wait_for_motion();

    let dialog = robot
        .find_by_tag("data-portability-dialog")
        .bounds()
        .expect("dialog bounds");
    scroll_to(
        &mut robot,
        "import-cancel-btn",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("import-cancel-btn").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::CancelHistoryImport)),
        "expected CancelHistoryImport, got {cmds:?}"
    );
}
