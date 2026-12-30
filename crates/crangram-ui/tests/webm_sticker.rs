//! Headless UI test for transparent WebM (`VP9` + alpha) video sticker playback (`README.md:523`).

#![cfg(feature = "preview")]

#[expect(
    dead_code,
    reason = "webm_sticker uses render_with_scheduler rather than support::render"
)]
mod support;

use std::{rc::Rc, time::Duration};

use coroflow::TestScheduler;
use crangram_client::{
    ChatMessage, DeliveryState, MessageAttachment, SharedBytes, decode_webm_sticker,
};
use support::{CHAT, conversation, render_with_scheduler};

const TRANSPARENT_STICKER_WEBM: &[u8] =
    include_bytes!("../../crangram-client/tests/fixtures/transparent_sticker.webm");

#[test]
fn transparent_webm_video_sticker_renders_live_canvas_without_static_fallback_badge() {
    let decoded = decode_webm_sticker(TRANSPARENT_STICKER_WEBM).expect("valid webm fixture");
    assert!(
        decoded.frames.len() >= 2,
        "fixture must contain multiple animated frames"
    );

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

    let time = Rc::new(TestScheduler::new());
    let mut robot = render_with_scheduler(snap, |_| {}, Some(Rc::clone(&time)));
    // Wait until background pool decodes the WebM VP9+alpha sticker into ImageBitmaps.
    robot.wait_until(Duration::from_secs(5), |r| {
        time.run_current();
        r.find_by_tag("animated-sticker-webm").exists()
    });

    robot.find_by_tag("animated-sticker-webm").assert_exists();
    assert!(
        !robot.find_by_text("ANIMATED").exists(),
        "live WebM video sticker must replace the static ANIMATED fallback badge"
    );

    // Advance virtual time across a full cycle of the fixture's real frame durations.
    for frame in &decoded.frames {
        time.advance_time_by(Duration::from_millis(u64::from(frame.duration_ms.max(16))));
        robot.wait_for_idle();
        robot.find_by_tag("animated-sticker-webm").assert_exists();
    }
}
