//! Headless UI tests for one-time voice/video messages and view-once / timed photos (`M21`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    ChatMessage, ClientCommand, DeliveryState, EphemeralMediaKind, EphemeralMediaLifecycle,
    EphemeralMediaMode, EphemeralMediaSummary, EphemeralMediaViewer, MessageAttachment,
    SharedBytes,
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

#[test]
fn ephemeral_viewer_modal_dispatches_finish_playback_and_close() {
    let mut snap = conversation();
    snap.ephemeral_viewer = Some(EphemeralMediaViewer {
        chat: CHAT,
        message_id: 22,
        sender_name: "Alice".into(),
        kind: EphemeralMediaKind::Video { is_round: true },
        mode: EphemeralMediaMode::TimedSecs(10),
        loading: false,
        error: None,
        media_bytes: Some(SharedBytes::from(vec![1, 2, 3, 4])),
        mime_type: "video/mp4".into(),
        duration_secs: 9,
        waveform: Vec::new(),
        remaining_secs: Some(7),
        caption: "Quick check-in".into(),
        playback_progress: 0.4,
    });

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| record.borrow_mut().push(cmd));

    robot.find_by_tag("ephemeral-viewer-modal").assert_exists();
    robot.find_by_tag("ephemeral-viewer-badge").assert_exists();
    robot
        .find_by_tag("ephemeral-viewer-playback")
        .assert_exists();

    robot.find_by_tag("ephemeral-finish-playback").click();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::FinishEphemeralPlayback {
            chat,
            message_id: 22
        } if *chat == CHAT
    )));

    robot.find_by_tag("ephemeral-viewer-close").click();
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
