//! The incoming call animation must stop when the user accepts a call.

#![cfg(feature = "preview")]

mod support;

use std::rc::Rc;

use coroflow::{MutableStateFlow, TestScheduler};
#[path = "support/call.rs"]
mod call;
use call::incoming;
use crangram_ui::PreviewCommands;
use crangram_voip::protocol::{CallEndReason, CallId, CallState};
use cranpose::prelude::EdgeInsets;
use support::{conversation, render_commands};

// Check the public frame queues after the screen transition.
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
fn reducing_motion_during_a_ring_keeps_the_answer_action_and_retires_the_frame_clock() {
    let mut snap = conversation();
    snap.active_call = Some(incoming());
    let updates = MutableStateFlow::new(snap.clone());
    let observer = PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = render_commands(snap.clone(), observer, None);
    robot.find_by_tag("incoming-call-pulse").assert_exists();

    snap.appearance_prefs.reduce_motion = true;
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_text("Accept").assert_exists();
    assert!(!robot.find_by_tag("incoming-call-pulse").exists());
    assert!(comes_to_rest(&mut robot));

    snap.appearance_prefs.reduce_motion = false;
    updates.set(snap);
    robot.advance_time(0);
    robot.find_by_tag("incoming-call-pulse").assert_exists();
    robot.find_by_text("Accept").assert_exists();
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

#[test]
fn a_new_ring_replaces_the_old_banner_without_an_intermediate_empty_snapshot() {
    for insets in [
        EdgeInsets::default(),
        EdgeInsets::from_components(0.0, 47.0, 0.0, 34.0),
    ] {
        let mut snap = conversation();
        let mut call = incoming();
        call.call_id = Some(CallId(7));
        call.state = CallState::Active;
        snap.active_call = Some(call.clone());
        let updates = MutableStateFlow::new(snap.clone());
        let time = Rc::new(TestScheduler::new());
        let observer = PreviewCommands::default().with_snapshots(updates.as_state_flow());
        let mut robot =
            support::render_with_insets(snap.clone(), observer, Some(Rc::clone(&time)), insets);
        robot.set_viewport(320, 640);
        time.run_current();
        robot.wait_for_motion();
        assert!(robot.find_by_text("Minimize").click());
        time.run_current();
        robot.wait_for_motion();
        let banner = robot
            .find_by_text("Expand")
            .bounds()
            .expect("minimized call");
        assert!(banner.y >= insets.top);
        let header = robot.find_by_tag("chat-header-info").bounds();
        let header = header.expect("the chat header");
        assert!(header.y >= banner.y + banner.height, "{header:?}");

        call.state = CallState::Ended(CallEndReason::Hangup);
        call.end_reason = Some(CallEndReason::Hangup);
        snap.active_call = Some(call);
        updates.set(snap.clone());
        time.run_current();
        robot.wait_for_motion();

        // The same person calls back before the old status has disappeared.
        snap.active_call = Some(incoming());
        updates.set(snap.clone());
        time.run_current();
        robot.advance_time(0);
        robot.find_by_text("Accept").assert_exists();
        robot.find_by_text("Decline").assert_exists();
        assert!(!robot.find_by_text("Expand").exists());

        assert!(robot.find_by_text("Minimize").click());
        time.run_current();
        robot.wait_for_motion();
        let mut ringing = incoming();
        ringing.peer_name = "Updated name".into();
        snap.active_call = Some(ringing);
        updates.set(snap.clone());
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("Expand").assert_exists();
        assert!(!robot.find_by_text("Accept").exists());

        // The flow can also skip the entire end of the previous call.
        let mut callback = incoming();
        callback.call_id = Some(CallId(2));
        snap.active_call = Some(callback);
        updates.set(snap);
        time.run_current();
        robot.advance_time(0);
        robot.find_by_text("Accept").assert_exists();
    }
}

#[test]
fn the_server_id_keeps_a_pending_outgoing_call_minimized() {
    let mut snapshot = conversation();
    let mut call = incoming();
    call.call_id = None;
    call.state = CallState::RequestingDh;
    snapshot.active_call = Some(call.clone());
    let updates = MutableStateFlow::new(snapshot.clone());
    let time = Rc::new(TestScheduler::new());
    let observer = PreviewCommands::default().with_snapshots(updates.as_state_flow());
    let mut robot = render_commands(snapshot.clone(), observer, Some(Rc::clone(&time)));
    assert!(robot.find_by_text("Minimize").click());
    time.run_current();
    robot.wait_for_motion();
    call.call_id = Some(CallId(11));
    call.state = CallState::WaitingAccept;
    snapshot.active_call = Some(call);
    updates.set(snapshot);
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Expand").assert_exists();
    assert!(!robot.find_by_text("Minimize").exists());
}
