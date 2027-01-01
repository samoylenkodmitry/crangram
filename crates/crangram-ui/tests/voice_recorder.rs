//! Headless UI tests for voice recording controls and round video note actions (`M14`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{ClientCommand, VoiceRecorderSnapshot, VoiceRecordingPhase};
use cranpose_services::{
    BytesContent, ContentFolderRef, ContentHandle, ContentMetadata, FilePicker, FilePickerError,
    FilePickerOptions, PickerFuture, clear_platform_file_picker, set_platform_file_picker,
};
use support::{CHAT, conversation, render};

struct RoundVideoPicker;

impl FilePicker for RoundVideoPicker {
    fn pick_file(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        Box::pin(async {
            let mut info = ContentMetadata::named("circle.mp4");
            info.mime_type = Some("video/mp4".into());
            Ok(Some(
                BytesContent::new(info, b"mp4-circle-bytes".to_vec()).handle(),
            ))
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
fn voice_recording_bar_exposes_lock_pause_resume_preview_seek_and_discard() {
    // Active Recording state -> Lock & Pause
    let mut recording_snap = conversation();
    recording_snap.recording_voice = true;
    recording_snap.recording_secs = 4;
    recording_snap.recording_level = 0.6;
    recording_snap.voice_recorder = VoiceRecorderSnapshot {
        phase: VoiceRecordingPhase::Recording,
        locked: false,
        has_cuts: false,
        audio_duration: std::time::Duration::from_secs(4),
        duration_secs: 4,
        trimmed_duration_secs: 4,
        trim_start: 0.0,
        trim_end: 1.0,
        level: 0.6,
        preview_progress: 0.0,
        waveform: vec![0.4; 32],
        has_audio: true,
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(recording_snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("voice-recording-bar").exists());
    assert!(robot.find_by_tag("voice-record-lock-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("voice-record-pause-btn").click());
    robot.wait_for_motion();

    {
        let recorded = cmds.borrow();
        assert!(
            recorded
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::LockVoiceRecording))
        );
        assert!(
            recorded
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::PauseVoiceRecording))
        );
    }
    drop(robot);

    // Paused state -> Resume, Preview, Scrubber Seek, Discard
    let mut paused_snap = conversation();
    paused_snap.recording_voice = true;
    paused_snap.recording_secs = 6;
    paused_snap.voice_recorder = VoiceRecorderSnapshot {
        phase: VoiceRecordingPhase::Paused,
        locked: true,
        has_cuts: true,
        audio_duration: std::time::Duration::from_secs(6),
        duration_secs: 6,
        trimmed_duration_secs: 6,
        trim_start: 0.0,
        trim_end: 1.0,
        level: 0.0,
        preview_progress: 0.25,
        waveform: vec![0.5; 32],
        has_audio: true,
    };

    let paused_cmds = Rc::new(RefCell::new(Vec::new()));
    let sink2 = Rc::clone(&paused_cmds);
    let mut robot2 = render(paused_snap, move |cmd| sink2.borrow_mut().push(cmd));
    robot2.set_viewport(390, 844);
    robot2.wait_for_motion();

    assert!(robot2.find_by_tag("voice-trim-reset").click());
    robot2.wait_for_motion();
    assert!(
        paused_cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ResetVoiceRecordingTrim))
    );
    assert!(robot2.find_by_tag("voice-record-resume-btn").click());
    robot2.wait_for_motion();
    assert!(robot2.find_by_tag("voice-record-preview-btn").click());
    robot2.wait_for_motion();
    assert!(robot2.find_by_tag("voice-record-scrubber").click());
    robot2.wait_for_motion();
    let scrubber = robot2
        .find_by_tag("voice-record-scrubber")
        .bounds()
        .expect("waveform");
    let mid = scrubber.y + scrubber.height * 0.5;
    let before_drag = paused_cmds.borrow().len();
    robot2.drag(
        scrubber.x + scrubber.width * 0.25,
        mid,
        scrubber.x + scrubber.width * 0.75,
        mid,
    );
    robot2.wait_for_motion();
    assert!(robot2.find_by_tag("voice-record-discard-btn").click());
    robot2.wait_for_motion();

    let recorded = paused_cmds.borrow();
    let seeks = recorded[before_drag..]
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::SeekVoiceRecordingPreview { fraction } => Some(*fraction),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(seeks.len(), 1);
    assert!((seeks[0] - 0.75).abs() < 0.02);
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ResumeVoiceRecording))
    );
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ToggleVoiceRecordingPreview))
    );
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SeekVoiceRecordingPreview { .. }))
    );
    assert!(
        recorded
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CancelVoiceRecording))
    );
}

#[test]
fn a_paused_recording_uses_the_picked_time_and_never_sends_on_picker_confirmation() {
    let mut snap = conversation();
    snap.recording_voice = true;
    snap.voice_recorder.phase = VoiceRecordingPhase::Paused;
    snap.voice_recorder.has_audio = true;
    snap.voice_recorder.locked = true;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();
    for tag in [
        "voice-record-schedule-btn",
        "schedule-next",
        "schedule-apply",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    robot
        .find_by_tag("composer-scheduled-banner")
        .assert_exists();
    assert!(!robot.find_by_tag("voice-ephemeral-toggle").exists());
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::StopAndSendVoiceRecording { .. } | ClientCommand::SendVoiceRecording { .. }
    )));
    assert!(robot.find_by_tag("voice-record-send-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::SendVoiceRecording {target, delivery: crangram_client::SendDeliveryMode::Scheduled(at), ..}
            if target.chat == CHAT && i64::from(*at) > crangram_client::schedule_now()
    )));
}

#[test]
fn attach_menu_picks_and_dispatches_round_video_note() {
    set_platform_file_picker(Rc::new(RoundVideoPicker));
    let _guard = PickerGuard;

    let snap = conversation();
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-round-video").click());
    robot.wait_for_motion();

    let sent = cmds.borrow();
    assert!(sent.iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendRoundVideo { target, video }
            if target.chat == CHAT && video.file_name == "circle.mp4" && video.bytes == b"mp4-circle-bytes"
    )));
}

#[test]
fn scheduling_changes_the_video_note_action_before_opening_the_picker() {
    set_platform_file_picker(Rc::new(RoundVideoPicker));
    let _guard = PickerGuard;
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();
    for tag in [
        "composer-attach-btn",
        "composer-schedule-1h",
        "composer-attach-btn",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert!(robot.find_by_text("Schedule video note").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::SendRoundVideo { target, video } if target.chat == CHAT && video.file_name == "circle.mp4"
        && matches!(video.delivery, crangram_client::SendDeliveryMode::Scheduled(at) if i64::from(at) > crangram_client::schedule_now())
    )));
}
