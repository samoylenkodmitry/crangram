//! Headless UI tests for persistent audio queue, shuffle, repeat, and lock-screen actions (`C04`).

#![cfg(feature = "preview")]

mod support;

use crangram_client::{ChatMessage, DeliveryState, MessageAttachment};
use cranpose_services::{MediaCommand, publish_media_command};
use support::{CHAT, Robot, conversation, render};

// Under `--features video`, AudioPlayerBar's waiting spinner stays active, so advance a fixed span.
fn settle_audio_bar(robot: &mut Robot) {
    for _ in 0..30 {
        robot.advance_time(16_666_667);
    }
    robot.wait_for_idle();
}

fn audio_msg(id: i64, title: &str) -> ChatMessage {
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: None,
        sender_name: "DJ".into(),
        outgoing: false,
        text: String::new(),
        entities: vec![],
        date: 1_700_000_000 + id as i32,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Sent,
        reactions: vec![],
        attachment: Some(MessageAttachment::Audio {
            title: title.to_owned(),
            performer: Some("CranArtist".to_owned()),
            mime_type: "audio/mpeg".to_owned(),
            duration_secs: 185,
            size_bytes: 200_000,
            downloaded: true,
            downloading: false,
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
fn global_audio_bar_builds_queue_toggles_shuffle_repeat_and_responds_to_lock_screen_commands() {
    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    snap.active_messages = vec![
        audio_msg(10, "First Symphony"),
        audio_msg(11, "Second Nocturne"),
    ];

    let mut robot = render(snap, |_| {});
    robot.set_viewport(420, 844);
    robot.wait_for_motion();

    assert!(robot.find_by_text("First Symphony").click());
    settle_audio_bar(&mut robot);

    assert!(robot.find_by_tag("global-audio-bar").exists());
    assert!(robot.find_by_text("Queue (2)").exists());

    assert!(robot.find_by_tag("audio-bar-shuffle-btn").click());
    settle_audio_bar(&mut robot);
    assert!(robot.find_by_text("Shuffle: On").exists());

    assert!(robot.find_by_tag("audio-bar-repeat-btn").click());
    settle_audio_bar(&mut robot);
    assert!(robot.find_by_text("Repeat: All").exists());

    // Open expandable queue drawer and verify both tracks appear.
    assert!(robot.find_by_tag("audio-bar-queue-btn").click());
    settle_audio_bar(&mut robot);
    assert!(robot.find_by_tag("audio-queue-panel").exists());
    assert!(robot.find_by_tag("audio-queue-item-0").exists());
    assert!(robot.find_by_tag("audio-queue-item-1").exists());

    // Lock-screen Next command advances to Second Nocturne.
    publish_media_command(MediaCommand::Next);
    settle_audio_bar(&mut robot);
    let advanced = robot.find_by_text("Second Nocturne").exists()
        || robot
            .find_by_text("Second Nocturne — CranArtist · 03:05")
            .exists();
    assert!(advanced, "lock-screen Next must advance the active track");

    // Lock-screen Stop dismisses the global audio bar cleanly.
    publish_media_command(MediaCommand::Stop);
    settle_audio_bar(&mut robot);
    assert!(!robot.find_by_tag("global-audio-bar").exists());
}
