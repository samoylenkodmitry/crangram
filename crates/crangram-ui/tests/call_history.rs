//! Headless UI tests for 1:1 call history, All/Missed filter, redial,
//! active call audio route + network handoff controls, and post-call feedback dialog (`C03`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/call.rs"]
mod call;
#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    AccountProfile, CallAudioRoute, CallDebugConsent, CallDirectionKind, CallHistoryEntry,
    CallHistoryFilter, CallHistoryPage, CallHistoryState, ChatId, ClientCommand,
    PendingCallFeedback,
};
use crangram_voip::protocol::{CallEndReason, CallMedia, CallState};
use scroll::scroll_to;
use support::{conversation, render};

#[test]
fn settings_call_history_filters_missed_and_redials() {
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
    snap.call_history = CallHistoryState {
        filter: CallHistoryFilter::All,
        loading: false,
        loaded: true,
        has_more: true,
        entries: vec![CallHistoryEntry {
            message_id: 301,
            call_id: 9101,
            peer_chat: ChatId::User(501),
            peer_name: "Maya".into(),
            direction: CallDirectionKind::Missed,
            is_video: true,
            duration_secs: None,
            date: 1_700_000_301,
            time_label: "14:20".into(),
            reason: CallEndReason::Missed,
        }],
        pending_feedback: None,
        error: None,
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-call-history", 700.0);
    assert!(robot.find_by_tag("settings-call-history").click());
    robot.wait_for_motion();

    robot.find_by_tag("call-history-dialog").assert_exists();
    robot.find_by_tag("call-history-entry-301").assert_exists();

    // Switch to Missed filter.
    assert!(robot.find_by_tag("call-history-tab-missed").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadCallHistory {
            filter: CallHistoryFilter::Missed,
            page: CallHistoryPage::Initial,
        }
    )));

    // Load older page.
    assert!(robot.find_by_tag("call-history-load-more").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadCallHistory {
            filter: CallHistoryFilter::All,
            page: CallHistoryPage::Older,
        }
    )));

    // Redial video call directly from history entry.
    assert!(robot.find_by_tag("call-history-redial-video-301").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::StartCall {
            user_id: 501,
            media: CallMedia::Video,
            ..
        }
    )));
}

#[test]
fn active_call_switches_audio_route_and_triggers_handoff_and_feedback_dialog_submits() {
    // 1. Active call route & network handoff buttons.
    let mut snap = conversation();
    let mut active = call::incoming();
    active.state = CallState::Active;
    active.duration_secs = 42;
    snap.active_call = Some(active);

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("call-route-bluetooth").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetCallAudioRoute(CallAudioRoute::Bluetooth)
    )));

    assert!(robot.find_by_tag("call-network-handoff").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::TriggerCallNetworkHandoff))
    );
    drop(robot);

    // 2. Post-call quality rating & optional debug log consent dialog.
    let mut fb_snap = conversation();
    fb_snap.call_history.pending_feedback = Some(PendingCallFeedback {
        call_id: 77_001,
        access_hash: 88_002,
        peer_name: "Alice".into(),
        is_video: false,
        duration_secs: 94,
        need_rating: true,
        need_debug: true,
        debug_json: Some("{\"rtt_ms\":24.0}".into()),
        submitting: false,
        submitted: false,
        error: None,
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(fb_snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("call-feedback-dialog").assert_exists();
    assert!(robot.find_by_tag("call-feedback-star-3").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("call-feedback-debug-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("call-feedback-submit").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SubmitCallFeedback {
            rating: 3,
            include_debug: CallDebugConsent::Omit,
            ..
        }
    )));
}
