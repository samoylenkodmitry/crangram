//! Headless UI tests for persistent audio queue, shuffle, repeat, and lock-screen actions (`C04`).

#![cfg(feature = "preview")]

mod support;

use crangram_client::{ChatMessage, DeliveryState, MessageAttachment};
use cranpose_services::{MediaCommand, publish_media_command};
use support::{CHAT, Robot, conversation, render};

// Cranpose publishes one system media session per process.
static MEDIA_SESSION: std::sync::Mutex<()> = std::sync::Mutex::new(());

// A ready backend makes the public player deterministic without advancing an arbitrary clock.
#[cfg(feature = "video")]
mod session {
    use std::{sync::Arc, time::Duration};

    use cranpose_services::{
        AudioRole, LoadControl, MediaItem, PlaybackParameters, PlaybackState, PlayerBackend,
        PlayerBackendFactory, PlayerError, PlayerSink, PlayerState, TrackSelectionParameters,
        current_media_item, playback_progress, playback_state, set_platform_player_factory,
    };

    use super::*;

    struct Factory;
    struct Output(PlayerSink);

    impl PlayerBackendFactory for Factory {
        fn create(
            &self,
            sink: PlayerSink,
            _: LoadControl,
            _: AudioRole,
        ) -> Result<Arc<dyn PlayerBackend>, PlayerError> {
            Ok(Arc::new(Output(sink)))
        }
    }

    impl PlayerBackend for Output {
        fn open(&self, _: &MediaItem, _: Duration) {
            self.0.set_playback_state(PlayerState::Ready);
        }
        fn play(&self) {}
        fn pause(&self) {}
        fn stop(&self) {}
        fn seek_to(&self, position: Duration) {
            self.0.set_progress(position, position);
        }
        fn set_volume(&self, _: f32) {}
        fn set_playback_parameters(&self, _: PlaybackParameters) {}
        fn set_track_selection(&self, _: &TrackSelectionParameters) {}
        fn release(&self) {}
    }

    pub(super) fn install() {
        set_platform_player_factory(Arc::new(Factory));
    }

    pub(super) fn check_track(title: &str) {
        let item = current_media_item().expect("active queue item");
        assert_eq!(item.metadata.title, title);
        assert_eq!(item.metadata.artist, "CranArtist");
        assert_eq!(item.metadata.duration, Some(Duration::from_secs(185)));
    }

    pub(super) fn check_transport(robot: &mut Robot) {
        assert_eq!(playback_state(), PlaybackState::Playing);
        for (command, expected) in [
            (MediaCommand::Pause, PlaybackState::Paused),
            (MediaCommand::Pause, PlaybackState::Paused),
            (MediaCommand::Play, PlaybackState::Playing),
            (MediaCommand::Play, PlaybackState::Playing),
            (MediaCommand::TogglePlayPause, PlaybackState::Paused),
        ] {
            publish_media_command(command);
            robot.wait_for_idle();
            assert_eq!(playback_state(), expected, "after {command:?}");
        }
        let position = Duration::from_secs(43);
        publish_media_command(MediaCommand::SeekTo(position));
        robot.wait_for_idle();
        assert_eq!(playback_progress().position, position);
        assert_eq!(playback_state(), PlaybackState::Paused);
        check_track("First Symphony");
    }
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
    let _session = MEDIA_SESSION.lock().expect("system media session");
    #[cfg(feature = "video")]
    session::install();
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
    robot.wait_for_motion();

    assert!(robot.find_by_tag("global-audio-bar").exists());
    assert!(!robot.find_by_tag("audio-queue-controls").exists());
    assert!(robot.find_by_tag("audio-bar-queue-btn").click());
    robot.wait_for_motion();
    robot.find_by_text("Queue (2)").assert_exists();
    #[cfg(feature = "video")]
    session::check_transport(&mut robot);

    assert!(robot.find_by_tag("audio-bar-shuffle-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Shuffle: On").exists());

    assert!(robot.find_by_tag("audio-bar-repeat-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Repeat: All").exists());

    assert!(robot.find_by_tag("audio-queue-panel").exists());
    assert!(robot.find_by_tag("audio-queue-item-0").exists());
    assert!(robot.find_by_tag("audio-queue-item-1").exists());

    assert!(robot.find_by_tag("audio-queue-close").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("audio-queue-panel").exists());
    // Lock-screen Next command advances to Second Nocturne.
    publish_media_command(MediaCommand::Next);
    robot.wait_for_motion();
    let advanced = robot.find_by_text("Second Nocturne").exists()
        || robot
            .find_by_text("Second Nocturne — CranArtist · 03:05")
            .exists();
    assert!(advanced, "lock-screen Next must advance the active track");

    #[cfg(feature = "video")]
    session::check_track("Second Nocturne");

    // Lock-screen Stop dismisses the global audio bar cleanly.
    publish_media_command(MediaCommand::Stop);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("global-audio-bar").exists());
    drop(robot);
    check_long_queue();
}

fn check_long_queue() {
    let mut snap = conversation();
    snap.active_messages = (1..=12)
        .map(|i| audio_msg(i, &format!("Recording {i}")))
        .collect();
    let mut robot = render(snap, |_| {});
    robot.set_viewport(320, 480);
    robot.wait_for_motion();
    assert!(robot.find_by_text("Recording 12").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("audio-queue-controls").exists());
    assert!(robot.find_by_tag("audio-bar-queue-btn").click());
    robot.wait_for_motion();
    robot.find_by_text("Queue (12)").assert_exists();
    let list = robot
        .find_by_tag("audio-queue-list")
        .bounds()
        .expect("track list");
    let x = list.x + list.width * 0.5;
    robot.drag(x, list.y + list.height * 0.9, x, list.y + list.height * 0.1);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("audio-queue-remove-11").click());
    robot.wait_for_motion();
    robot.find_by_text("Queue (11)").assert_exists();
    assert!(robot.find_by_tag("audio-queue-item-10").click());
    robot.wait_for_motion();
    #[cfg(feature = "video")]
    session::check_track("Recording 11");
    assert!(robot.find_by_tag("audio-queue-close").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("audio-queue-panel").exists());
    robot.find_by_tag("global-audio-bar").assert_exists();
    publish_media_command(MediaCommand::Stop);
    robot.wait_for_motion();
}

#[test]
fn a_protection_change_revokes_both_save_buttons_without_stopping_playback() {
    let _session = MEDIA_SESSION.lock().expect("system media session");
    #[cfg(feature = "video")]
    session::install();
    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    snap.active_messages = vec![audio_msg(17, "Harbor")];
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(
            cmd,
            crangram_client::ClientCommand::RequestExportMedia { .. }
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    robot.find_by_tag("audio-save-17").assert_exists();
    assert!(robot.find_by_text("Harbor").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("audio-bar-queue-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("audio-queue-download").assert_exists();
    snap.active_messages[0].protected = true;
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_tag("audio-queue-panel").assert_exists();
    assert!(!robot.find_by_tag("audio-queue-download").exists());
    assert!(robot.find_by_tag("audio-queue-close").click());
    robot.wait_for_motion();
    robot.find_by_tag("global-audio-bar").assert_exists();
    assert!(!robot.find_by_tag("audio-save-17").exists());
    snap.active_messages[0].protected = false;
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("audio-save-17").assert_exists();
    #[cfg(feature = "video")]
    session::check_track("Harbor");
    publish_media_command(MediaCommand::Stop);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("global-audio-bar").exists());
}
