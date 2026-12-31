//! Headless UI tests for video player rotation, captions toggle, source quality choices,
//! and Picture-in-Picture mini-player transitions (`C05`).

#![cfg(feature = "preview")]

mod support;

use crangram_client::{ChatMessage, DeliveryState, MessageAttachment};
use support::{CHAT, conversation, render};

fn video_msg(id: i64, name: &str) -> ChatMessage {
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: None,
        sender_name: "Alice".into(),
        outgoing: false,
        text: String::new(),
        entities: vec![],
        date: 1_760_000_000,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Sent,
        reactions: vec![],
        attachment: Some(MessageAttachment::Video {
            file_name: name.into(),
            mime_type: "video/mp4".into(),
            duration_secs: 45,
            width: 1280,
            height: 720,
            is_gif: false,
            is_round: false,
            size_bytes: 512_000,
            thumb_bytes: None,
            downloaded: true,
            downloading: false,
            spoiler: false,
        }),
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }
}

#[test]
fn video_player_rotates_and_hides_quality_for_a_single_source() {
    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    snap.active_messages = vec![video_msg(91, "conference.mp4")];

    let mut robot = render(snap, |_| {});
    robot.wait_for_motion();

    assert!(robot.find_by_tag("video-card-91").click());
    robot.wait_for_idle();

    assert!(robot.find_by_tag("video-player-modal").exists());
    assert!(robot.find_by_tag("video-controls-bar").exists());
    assert!(robot.find_by_text("Rotate 0°").exists());
    assert!(robot.find_by_text("CC: On").exists());
    assert!(!robot.find_by_tag("video-quality-btn").exists());

    // Rotate 0 -> 90 -> 180.
    assert!(robot.find_by_tag("video-rotate-btn").click());
    robot.wait_for_idle();
    assert!(robot.find_by_text("Rotate 90°").exists());
    assert!(robot.find_by_tag("video-rotate-btn").click());
    robot.wait_for_idle();
    assert!(robot.find_by_text("Rotate 180°").exists());

    // Toggle captions off and back on.
    assert!(robot.find_by_tag("video-captions-btn").click());
    robot.wait_for_idle();
    assert!(robot.find_by_text("CC: Off").exists());
    assert!(robot.find_by_tag("video-captions-btn").click());
    robot.wait_for_idle();
    assert!(robot.find_by_text("CC: On").exists());

    // Enter Picture-in-Picture mini-player, expand back preserving settings, then close from PiP.
    assert!(robot.find_by_tag("video-pip-btn").click());
    robot.wait_for_idle();
    assert!(!robot.find_by_tag("video-player-modal").exists());
    assert!(robot.find_by_tag("video-pip-overlay").exists());

    assert!(robot.find_by_tag("video-pip-expand-btn").click());
    robot.wait_for_idle();
    assert!(robot.find_by_tag("video-player-modal").exists());
    assert!(robot.find_by_text("Rotate 180°").exists());
    assert!(!robot.find_by_tag("video-quality-btn").exists());

    assert!(robot.find_by_tag("video-pip-btn").click());
    robot.wait_for_idle();
    assert!(robot.find_by_tag("video-pip-close-btn").click());
    robot.wait_for_idle();
    assert!(!robot.find_by_tag("video-pip-overlay").exists());
    assert!(!robot.find_by_tag("video-player-modal").exists());
}

#[cfg(feature = "video")]
#[test]
fn video_player_supports_pinch_zoom_and_reset_pill() {
    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    snap.active_messages = vec![video_msg(92, "zoomable.mp4")];

    let mut robot = render(snap, |_| {});
    robot.wait_for_motion();

    assert!(robot.find_by_tag("video-card-92").click());
    robot.wait_for_idle();
    robot.find_by_tag("video-player-modal").assert_exists();
    assert!(!robot.find_by_text("2.0\u{d7}").exists());

    let modal = robot
        .find_by_tag("video-player-modal")
        .bounds()
        .expect("video modal bounds");
    robot.mouse_move(modal.x + modal.width * 0.5, modal.y + modal.height * 0.5);
    assert!(
        robot.shell_mut().pointer_zoomed(2.0),
        "video surface must handle pinch/ctrl-wheel zoom"
    );
    robot.wait_for_idle();
    robot.find_by_text("2.0\u{d7}").assert_exists();

    assert!(robot.find_by_text("2.0\u{d7}").click());
    robot.wait_for_idle();
    assert!(
        !robot.find_by_text("2.0\u{d7}").exists(),
        "tapping zoom pill resets video scale back to 1x"
    );
}
