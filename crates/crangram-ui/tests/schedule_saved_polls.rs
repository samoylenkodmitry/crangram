//! Headless UI tests for scheduled messages, Saved Messages quick-jump, and multi-choice/quiz polls.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    AccountProfile, ChatId, ClientCommand, MessageAttachment, PollOptionView, SendDeliveryMode,
};
use cranpose::prelude::ImeAction;
use support::{CHAT, conversation, render};

#[test]
fn composer_schedule_preset_dispatches_scheduled_send_and_resets() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let server = updates.clone();
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if matches!(cmd, ClientCommand::SendText { .. }) {
            server.update(|snapshot| {
                let mut updated = snapshot.clone();
                updated.scheduled_send = crangram_client::ScheduledSend::Confirmed;
                updated
            });
        }
        sink.borrow_mut().push(cmd);
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, observer, None);

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-schedule-1h").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("composer-scheduled-banner")
        .assert_exists();

    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("ping in an hour"));
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();

    assert!(!robot.find_by_tag("composer-scheduled-banner").exists());
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendText {
            chat,
            text,
            delivery_mode: SendDeliveryMode::Scheduled(ts),
            ..
        } if *chat == CHAT && text == "ping in an hour" && *ts > 0
    )));
}

#[test]
fn multi_choice_poll_submits_all_picked_options_and_quiz_shows_explanation() {
    let mut snap = conversation();
    snap.active_messages[0].attachment = Some(MessageAttachment::Poll {
        poll_id: 77,
        question: "Pick languages".into(),
        options: vec![
            PollOptionView {
                text: "Rust".into(),
                option: b"0".to_vec(),
                voters: None,
                chosen: false,
                correct: false,
            },
            PollOptionView {
                text: "WGSL".into(),
                option: b"1".to_vec(),
                voters: None,
                chosen: false,
                correct: false,
            },
        ],
        total_voters: 0,
        closed: false,
        quiz: false,
        multiple_choice: true,
        solution: None,
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("poll-opt-0").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-opt-1").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-submit-vote").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::VotePoll {
            chat,
            message_id: 1,
            options,
        } if *chat == CHAT && options == &[b"0".to_vec(), b"1".to_vec()]
    )));
}

#[test]
fn answered_quiz_shows_explanation_and_hides_retract() {
    let mut quiz_snap = conversation();
    quiz_snap.active_messages[0].attachment = Some(MessageAttachment::Poll {
        poll_id: 78,
        question: "2 + 2?".into(),
        options: vec![PollOptionView {
            text: "4".into(),
            option: b"0".to_vec(),
            voters: Some(5),
            chosen: true,
            correct: true,
        }],
        total_voters: 5,
        closed: false,
        quiz: true,
        multiple_choice: false,
        solution: Some("Basic arithmetic!".into()),
    });
    let mut quiz_robot = render(quiz_snap, |_| {});
    quiz_robot.find_by_tag("poll-quiz-solution").assert_exists();
    quiz_robot.find_by_text("Basic arithmetic!").assert_exists();
    assert!(!quiz_robot.find_by_tag("poll-retract-vote").exists());
}

#[test]
fn settings_saved_messages_opens_self_chat() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        user_id: 4242,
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
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("settings-saved-messages").click());
    robot.wait_for_motion();

    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChat(Some(ChatId::User(4242)))))
    );
}
