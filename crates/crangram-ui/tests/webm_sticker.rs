//! Headless UI test for transparent WebM (`VP9` + alpha) video sticker playback (`README.md:523`).

#![cfg(feature = "preview")]

mod support;

use std::time::{Duration, Instant};

use crangram_client::{ChatMessage, DeliveryState, MessageAttachment, SharedBytes};
use support::{CHAT, conversation, render};

const TRANSPARENT_STICKER_WEBM: &[u8] =
    include_bytes!("../../crangram-client/tests/fixtures/transparent_sticker.webm");

#[test]
fn transparent_webm_video_sticker_renders_live_canvas_without_static_fallback_badge() {
    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    snap.active_messages = vec![ChatMessage {
        protected: false,
        comments: None,
        id: 701,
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
        attachment: Some(MessageAttachment::Sticker {
            alt: "✨".into(),
            animated: true,
            bytes: Some(SharedBytes::from(TRANSPARENT_STICKER_WEBM.to_vec())),
        }),
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }];

    let mut robot = render(snap, |_| {});
    // Wait until background pool decodes the WebM VP9+alpha sticker into ImageBitmaps.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        robot.advance_time(16_666_667);
        robot.wait_for_idle();
        if robot.find_by_tag("animated-sticker-webm").exists() {
            break;
        }
        std::thread::yield_now();
    }

    robot.find_by_tag("animated-sticker-webm").assert_exists();
    assert!(
        !robot.find_by_text("ANIMATED").exists(),
        "live WebM video sticker must replace the static ANIMATED fallback badge"
    );

    // Advance across multiple frame intervals (100 ms each) to ensure smooth looping.
    for _ in 0..16 {
        robot.advance_time(16_666_667);
    }
    robot.wait_for_idle();
    robot.find_by_tag("animated-sticker-webm").assert_exists();
}
