//! Headless UI tests for Account Data Export & Message-History Import (`E10`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use coroflow::MutableStateFlow;
use crangram_client::{
    AccountExportFormat, ClientCommand, DataPortabilityState, ExportJobPhase, HistoryImportPhase,
    HistoryImportPreview,
};
use crangram_ui::PreviewCommands;
use cranpose_services::{
    BytesContent, ContentFolderRef, ContentHandle, ContentMetadata, FilePicker, FilePickerError,
    FilePickerOptions, PickerFuture, clear_platform_file_picker, set_platform_file_picker,
};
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
        last_export_json: None,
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
        last_export_json: None,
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

struct JsonExportPicker(Vec<u8>);

impl FilePicker for JsonExportPicker {
    fn pick_file(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        let bytes = self.0.clone();
        Box::pin(async move {
            let mut info = ContentMetadata::named("crangram-export.json");
            info.mime_type = Some("application/json".into());
            Ok(Some(BytesContent::new(info, bytes).handle()))
        })
    }

    fn pick_folder(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentFolderRef>, FilePickerError>> {
        Box::pin(async { Ok(None) })
    }
}

struct PickerGuard;
impl Drop for PickerGuard {
    fn drop(&mut self) {
        clear_platform_file_picker();
    }
}

#[test]
fn data_portability_offline_archive_browser_opens_json_switches_chats_and_searches() {
    let sample_json = br#"{
        "profile": {"user_id": 1, "name": "Owner", "username": "owner", "phone": "+1000"},
        "contacts": [{"id": 2, "name": "Alice", "username": "alice"}],
        "chats": [
            {
                "chat_id": 2,
                "title": "Alice",
                "messages": [
                    {"id": 1, "date": 1770000000, "sender": "Alice", "text": "Hello from archive"}
                ]
            },
            {
                "chat_id": 3,
                "title": "Rust Club",
                "messages": [
                    {"id": 2, "date": 1770000100, "sender": "Bob", "text": "Zero unsafe Cranpose", "attachment": "Photo"}
                ]
            }
        ]
    }"#;
    set_platform_file_picker(Rc::new(JsonExportPicker(sample_json.to_vec())));
    let _guard = PickerGuard;

    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render(snap, |_| {});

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
        "offline-export-open-btn",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("offline-export-open-btn").click());

    let deadline = Instant::now() + Duration::from_secs(5);
    while !robot.find_by_tag("offline-export-viewer").exists() && Instant::now() < deadline {
        robot.advance_time(16_666_667);
        robot.wait_for_idle();
        std::thread::yield_now();
    }
    robot.find_by_tag("offline-export-viewer").assert_exists();
    robot.find_by_tag("offline-export-profile").assert_exists();

    scroll_to(
        &mut robot,
        "offline-export-chat-1",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("offline-export-chat-1").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("offline-export-active-chat-title")
        .assert_exists();
    robot.find_by_tag("offline-export-msg-0").assert_exists();

    scroll_to(
        &mut robot,
        "offline-export-search-input",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("offline-export-search-input").click());
    assert!(robot.shell_mut().on_paste("Cranpose"));
    robot.wait_for_motion();
    robot.find_by_tag("offline-export-hit-0").assert_exists();
}
