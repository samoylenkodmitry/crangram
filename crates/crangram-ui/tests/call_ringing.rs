//! The incoming call animation must stop when the user accepts a call.

#![cfg(feature = "preview")]

mod support;

use coroflow::MutableStateFlow;
use crangram_client::VoipCallView;
use crangram_ui::PreviewCommands;
use crangram_voip::protocol::{CallMedia, CallState};
use support::{conversation, render_commands};

fn incoming() -> VoipCallView {
    VoipCallView {
        peer_name: "Caller".into(),
        peer_user_id: 1,
        state: CallState::IncomingRinging,
        media: CallMedia::Audio,
        duration_secs: 0,
        rtt_ms: 0.0,
        loss_rate: 0.0,
        jitter_ms: 0.0,
        bitrate_bps: 0,
        mic_level: 0.0,
        muted: false,
        speaker: false,
        peer_muted: false,
        local_video_active: false,
        peer_video_active: false,
        peer_video_rotation_deg: 0,
        remote_video: None,
        emojis: None,
        active_endpoint: None,
        end_reason: None,
    }
}

// An endless animation runs at every frame. The slow drift of the wallpaper wakes the app for one
// frame at a time, so one busy frame proves nothing.
fn comes_to_rest(robot: &mut support::Robot) -> bool {
    (0..20).any(|_| {
        robot.advance_time(16_666_667);
        let shell = robot.shell_mut();
        !shell.has_active_animations() && !shell.has_transient_frame_callbacks()
    })
}

#[test]
fn cranpose_animates_the_call_only_while_ringing() {
    let mut snap = conversation();
    let updates = MutableStateFlow::new(snap.clone());
    let observer = PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = render_commands(snap.clone(), observer, None);
    let mut call = incoming();
    snap.active_call = Some(call.clone());
    updates.set(snap.clone());
    robot.advance_time(0);
    robot.find_by_text("Incoming voice call").assert_exists();
    robot.find_by_tag("incoming-call-pulse").assert_exists();
    assert!(!comes_to_rest(&mut robot));
    call.state = CallState::Accepting;
    snap.active_call = Some(call);
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_text("Exchanging keys…").assert_exists();
    assert!(!robot.find_by_tag("incoming-call-pulse").exists());
    assert!(comes_to_rest(&mut robot));
}

#[test]
fn active_call_replaces_ringing_actions_with_audio_controls() {
    let mut snap = conversation();
    let mut call = incoming();
    call.state = CallState::Active;
    call.duration_secs = 75;
    snap.active_call = Some(call);
    let mut robot = support::render(snap, |_| {});
    robot.find_by_text("Mute").assert_exists();
    assert!(!robot.find_by_text("Accept").exists());
    assert!(!robot.find_by_tag("incoming-call-pulse").exists());
}
