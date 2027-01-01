//! Headless UI tests for one-time voice/video messages and view-once / timed photos (`M21`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[cfg(feature = "video")]
#[path = "support/ready_player.rs"]
mod ready_player;
mod support;

use crangram_client::{
    ChatMessage, ClientCommand, DeliveryState, EphemeralMediaKind, EphemeralMediaLifecycle,
    EphemeralMediaMode, EphemeralMediaSummary, EphemeralMediaViewer, MessageAttachment,
};
use support::{CHAT, conversation, render};

fn ephemeral_message(
    id: i64,
    outgoing: bool,
    kind: EphemeralMediaKind,
    mode: EphemeralMediaMode,
    lifecycle: EphemeralMediaLifecycle,
) -> ChatMessage {
    ChatMessage {
        protected: true,
        comments: None,
        id,
        sender_id: Some(CHAT),
        sender_name: if outgoing {
            "You".into()
        } else {
            "Alice".into()
        },
        outgoing,
        text: String::new(),
        entities: Vec::new(),
        date: 1_700_000_100,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: Vec::new(),
        attachment: Some(MessageAttachment::EphemeralMedia(EphemeralMediaSummary {
            kind,
            mode,
            lifecycle,
            duration_secs: 14,
            waveform: vec![0.3, 0.7, 0.5, 0.9],
            mime_type: match kind {
                EphemeralMediaKind::Photo => "image/jpeg".into(),
                EphemeralMediaKind::VoiceNote => "audio/ogg".into(),
                EphemeralMediaKind::Video { .. } => "video/mp4".into(),
            },
            opened_by_recipient: outgoing && lifecycle == EphemeralMediaLifecycle::Expired,
            caption: String::new(),
        })),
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
fn ephemeral_card_opens_viewer_and_expired_card_cannot_reopen() {
    let mut snap = conversation();
    snap.active_messages = vec![
        ephemeral_message(
            10,
            false,
            EphemeralMediaKind::Photo,
            EphemeralMediaMode::ViewOnce,
            EphemeralMediaLifecycle::Unopened,
        ),
        ephemeral_message(
            11,
            false,
            EphemeralMediaKind::VoiceNote,
            EphemeralMediaMode::ViewOnce,
            EphemeralMediaLifecycle::Expired,
        ),
    ];

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));

    robot.find_by_tag("ephemeral-card-10").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::OpenEphemeralMedia {
            chat,
            message_id: 10
        } if *chat == CHAT
    )));

    let count_before = sent.borrow().len();
    robot.find_by_tag("ephemeral-expired-11").assert_exists();
    robot.find_by_tag("ephemeral-expired-11").click();
    assert_eq!(sent.borrow().len(), count_before);
}

#[cfg(feature = "video")]
#[test]
fn one_time_playback_ends_on_the_player_event_and_has_no_manual_expiry_button() {
    for kind in [
        EphemeralMediaKind::VoiceNote,
        EphemeralMediaKind::Video { is_round: true },
        EphemeralMediaKind::Video { is_round: false },
    ] {
        let backend = ready_player::install();
        let mut snap = conversation();
        let video = matches!(kind, EphemeralMediaKind::Video { .. });
        snap.ephemeral_viewer = Some(EphemeralMediaViewer {
            chat: CHAT,
            message_id: 22,
            sender_name: "Alice".into(),
            kind,
            mode: EphemeralMediaMode::ViewOnce,
            loading: false,
            error: None,
            media_bytes: Some(crangram_client::SharedBytes::from(vec![1, 2, 3, 4])),
            mime_type: if video { "video/mp4" } else { "audio/ogg" }.into(),
            duration_secs: 9,
            waveform: Vec::new(),
            remaining_secs: None,
            caption: "Quick check-in".into(),
            playback_progress: 0.0,
        });

        let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
        let record = Rc::clone(&sent);
        let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));
        robot.wait_for_motion();
        robot
            .find_by_tag("ephemeral-viewer-playback")
            .assert_exists();
        assert_eq!(robot.find_by_tag("ephemeral-video-frame").exists(), video);
        assert!(!robot.find_by_tag("ephemeral-finish-playback").exists());
        let finishes = || {
            sent.borrow().iter().filter(|cmd| matches!(
            cmd, ClientCommand::FinishEphemeralPlayback {chat, message_id: 22} if *chat == CHAT
        )).count()
        };
        assert!(robot.find_by_tag("ephemeral-pause-resume").click());
        robot.wait_for_idle();
        robot.find_by_text("Resume").assert_exists();
        assert!(robot.find_by_tag("ephemeral-pause-resume").click());
        robot.wait_for_idle();
        assert_eq!(finishes(), 0);
        backend
            .get()
            .expect("one-time player")
            .set_playback_state(cranpose_services::PlayerState::Ended);
        robot.wait_for_idle();
        assert_eq!(finishes(), 1);
        assert!(!robot.find_by_tag("ephemeral-pause-resume").exists());
    }
}

#[cfg(not(feature = "video"))]
#[test]
fn a_build_without_a_decoder_leaves_one_time_notes_unopened() {
    let mut snap = conversation();
    snap.active_messages = vec![ephemeral_message(
        12,
        false,
        EphemeralMediaKind::VoiceNote,
        EphemeralMediaMode::ViewOnce,
        EphemeralMediaLifecycle::Unopened,
    )];
    let mut robot = render(snap, |cmd| {
        assert!(!matches!(cmd, ClientCommand::OpenEphemeralMedia { .. }))
    });
    robot
        .find_by_text("Playback unavailable in this build · Unopened")
        .assert_exists();
    robot.find_by_tag("ephemeral-card-12").click();
}

fn loading_viewer() -> EphemeralMediaViewer {
    EphemeralMediaViewer {
        chat: CHAT,
        message_id: 22,
        sender_name: "Alice".into(),
        kind: EphemeralMediaKind::Video { is_round: true },
        mode: EphemeralMediaMode::TimedSecs(10),
        loading: true,
        error: None,
        media_bytes: None,
        mime_type: "video/mp4".into(),
        duration_secs: 9,
        waveform: Vec::new(),
        remaining_secs: Some(7),
        caption: "Quick check-in".into(),
        playback_progress: 0.0,
    }
}

#[test]
fn a_failed_one_time_download_offers_retry_for_only_that_message() {
    let mut snap = conversation();
    snap.ephemeral_viewer = Some(EphemeralMediaViewer {
        loading: false,
        error: Some("Download interrupted".into()),
        ..loading_viewer()
    });
    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("ephemeral-viewer-retry").click());
    robot.wait_for_idle();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenEphemeralMedia {
            chat: CHAT,
            message_id: 22
        }
    )));
    assert!(!sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::FinishEphemeralPlayback { .. } | ClientCommand::CloseEphemeralMedia
    )));
}

#[test]
fn ephemeral_viewer_can_close_while_loading_without_finishing_playback() {
    let mut snap = conversation();
    snap.ephemeral_viewer = Some(loading_viewer());

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));

    robot.wait_for_motion();
    robot.find_by_tag("ephemeral-viewer-modal").assert_exists();
    robot.find_by_tag("ephemeral-viewer-badge").assert_exists();
    assert!(robot.find_by_tag("ephemeral-viewer-close").click());
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::FinishEphemeralPlayback { .. }))
    );
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::CloseEphemeralMedia))
    );
}

#[test]
fn voice_recording_ephemeral_toggle_sends_one_time_voice_in_private_chat() {
    let mut snap = conversation();
    snap.recording_voice = true;
    snap.recording_secs = 4;
    snap.recording_level = 0.6;

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("voice-ephemeral-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("voice-record-send-btn").click());
    robot.wait_for_motion();
    let commands = sent.borrow();
    assert!(commands.iter().any(|cmd| matches!(
        cmd,
        ClientCommand::StopAndSendEphemeralVoiceRecording {
            chat: CHAT,
            mode: EphemeralMediaMode::ViewOnce,
        }
    )));
    assert!(
        !commands
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::StopAndSendVoiceRecording { .. }))
    );
}

#[test]
fn saved_messages_and_bots_have_no_disappearing_media_controls() {
    let crangram_client::ChatId::User(user_id) = CHAT else {
        panic!("private chat")
    };
    for saved in [true, false] {
        let mut snap = conversation();
        if saved {
            snap.profile = Some(crangram_client::AccountProfile {
                user_id,
                ..Default::default()
            });
        } else {
            snap.bot_chat.is_bot_chat = true;
        }
        let mut robot = render(snap.clone(), |_| {});
        assert!(robot.find_by_tag("composer-attach-btn").click());
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("composer-ephemeral-toggle").exists());
        assert!(!robot.find_by_tag("composer-photo-timer").exists());
        if saved {
            assert!(!robot.find_by_tag("composer-silent-toggle").exists());
            robot.find_by_text("Set reminder").assert_exists();
        }
        drop(robot);
        snap.recording_voice = true;
        snap.recording_secs = 4;
        let mut robot = render(snap, |_| {});
        robot.find_by_tag("voice-record-send-btn").assert_exists();
        assert!(!robot.find_by_tag("voice-ephemeral-toggle").exists());
    }
}
