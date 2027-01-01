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
#[path = "support/ready_player.rs"]
mod ready_player;

#[cfg(feature = "video")]
mod session {
    use std::time::Duration;

    use cranpose_services::{PlaybackState, current_media_item, playback_progress, playback_state};

    use super::*;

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
            let suffix = if expected == PlaybackState::Playing {
                " · Playing"
            } else {
                " · Paused"
            };
            assert!(
                robot
                    .get_all_text()
                    .iter()
                    .any(|text| text.ends_with(suffix)),
                "stale message card after {command:?}"
            );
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
    let backend = ready_player::install();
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
    #[cfg(feature = "video")]
    session::check_transport(&mut robot);
    assert!(robot.find_by_tag("audio-bar-queue-btn").click());
    robot.wait_for_motion();
    robot.find_by_text("Queue (2)").assert_exists();

    assert!(robot.find_by_tag("audio-bar-shuffle-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Shuffle").exists());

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

    #[cfg(feature = "video")]
    {
        // Repeat All wraps once. Reusing the previous item's Ended value skips the first track.
        backend
            .get()
            .expect("music player")
            .set_playback_state(cranpose_services::PlayerState::Ended);
        robot.wait_for_idle();
        session::check_track("First Symphony");
        assert_eq!(
            cranpose_services::playback_state(),
            cranpose_services::PlaybackState::Playing
        );
    }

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

#[cfg(feature = "video")]
#[test]
fn a_private_note_takes_over_only_when_ready_and_keeps_the_music_queue() {
    use crangram_client::{
        EphemeralMediaKind, EphemeralMediaMode, EphemeralMediaViewer, SharedBytes,
    };
    use cranpose_services::current_media_item;

    let _session = MEDIA_SESSION.lock().expect("system media session");
    ready_player::install();
    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    snap.active_messages = vec![audio_msg(17, "Harbor"), audio_msg(18, "Sunrise")];
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    assert!(robot.find_by_text("Harbor").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("audio-bar-queue-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("audio-bar-repeat-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("audio-queue-close").click());
    robot.wait_for_motion();

    let mut note = EphemeralMediaViewer {
        chat: CHAT,
        message_id: 22,
        sender_name: "Alice".into(),
        kind: EphemeralMediaKind::VoiceNote,
        mode: EphemeralMediaMode::ViewOnce,
        loading: true,
        error: None,
        media_bytes: None,
        mime_type: "audio/ogg".into(),
        duration_secs: 9,
        waveform: Vec::new(),
        remaining_secs: None,
        caption: String::new(),
        playback_progress: 0.0,
    };
    snap.ephemeral_viewer = Some(note.clone());
    updates.set(snap.clone());
    robot.wait_for_motion();
    session::check_track("Harbor");

    note.loading = false;
    note.media_bytes = Some(SharedBytes::from(vec![1, 2, 3]));
    snap.ephemeral_viewer = Some(note);
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot
        .find_by_tag("ephemeral-viewer-playback")
        .assert_exists();
    assert!(!robot.find_by_tag("global-audio-bar").exists());
    assert!(current_media_item().is_none());
    publish_media_command(MediaCommand::Next);
    robot.wait_for_idle();
    assert!(current_media_item().is_none());

    snap.ephemeral_viewer = None;
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("global-audio-bar").exists());
    assert!(robot.find_by_text("Harbor").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("audio-bar-queue-btn").click());
    robot.wait_for_motion();
    robot.find_by_text("Queue (2)").assert_exists();
    robot.find_by_text("Repeat: All").assert_exists();
}

#[test]
fn a_protection_change_revokes_both_save_buttons_without_stopping_playback() {
    let _session = MEDIA_SESSION.lock().expect("system media session");
    #[cfg(feature = "video")]
    ready_player::install();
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

#[test]
fn tapping_the_playing_title_follows_the_track_across_chats_and_skips() {
    use std::{cell::RefCell, rc::Rc};

    use crangram_client::{ChatId, ClientCommand};

    let _session = MEDIA_SESSION.lock().expect("system media session");
    #[cfg(feature = "video")]
    ready_player::install();
    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    snap.active_messages = vec![audio_msg(16, "Island"), audio_msg(17, "Harbor")];
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&commands);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::OpenAudioSource { chat, message_id } = cmd {
            seen.borrow_mut().push((chat, message_id));
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    assert!(robot.find_by_text("Island").click());
    robot.wait_for_motion();
    snap.active_chat = Some(ChatId::User(82));
    snap.active_messages = vec![audio_msg(16, "Elsewhere")];
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("global-audio-bar").assert_exists();
    assert!(robot.find_by_tag("audio-bar-queue-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("audio-queue-close").click());
    robot.wait_for_motion();
    assert!(commands.borrow().is_empty());
    for (title, id) in [("Island", 16), ("Harbor", 17)] {
        if id == 17 {
            publish_media_command(MediaCommand::Next);
            robot.wait_for_motion();
        }
        #[cfg(feature = "video")]
        assert!(robot.find_by_text(&format!("{title} — CranArtist")).click());
        #[cfg(not(feature = "video"))]
        assert!(robot.find_by_tag("global-audio-bar-title").click());
        robot.wait_for_motion();
        assert_eq!(commands.take(), [(CHAT, id)], "open {title}");
        #[cfg(feature = "video")]
        session::check_track(title);
        robot.find_by_tag("global-audio-bar").assert_exists();
    }
    publish_media_command(MediaCommand::Stop);
    robot.wait_for_motion();
}
