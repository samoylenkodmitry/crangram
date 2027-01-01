//! Headless UI tests for scheduled messages, Saved Messages quick-jump, and multi-choice/quiz polls.

#![cfg(feature = "preview")]

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

mod support;

use crangram_client::{
    AccountProfile, ChatId, ClientCommand, MessageAttachment, PollOptionView, PollVoterEntry,
    PollVotersState, SendDeliveryMode, TextSpan, TextStyleKind, model::PollEmbeddedMedia,
};
use cranpose::prelude::ImeAction;
use cranpose_services::{
    BytesContent, ContentFolderRef, ContentHandle, ContentMetadata, FilePicker, FilePickerError,
    FilePickerOptions, PickerFuture, clear_platform_file_picker, set_platform_file_picker,
};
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
        question_entities: vec![],
        options: vec![
            PollOptionView {
                text: "Rust".into(),
                entities: vec![TextSpan {
                    start: 0,
                    end: 4,
                    kind: TextStyleKind::Bold,
                }],
                option: b"0".to_vec(),
                voters: None,
                chosen: false,
                correct: false,
                media: None,
            },
            PollOptionView {
                text: "WGSL".into(),
                entities: vec![],
                option: b"1".to_vec(),
                voters: None,
                chosen: false,
                correct: false,
                media: None,
            },
        ],
        total_voters: 0,
        closed: false,
        public_voters: true,
        quiz: false,
        multiple_choice: true,
        revoting_disabled: false,
        hide_results_until_close: false,
        open_answers: false,
        creator: true,
        poll_hash: 42,
        solution: None,
        solution_entities: vec![],
        attached_media: None,
        solution_media: None,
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
        question_entities: vec![],
        options: vec![PollOptionView {
            text: "4".into(),
            entities: vec![],
            option: b"0".to_vec(),
            voters: Some(5),
            chosen: true,
            correct: true,
            media: None,
        }],
        total_voters: 5,
        closed: false,
        public_voters: true,
        quiz: true,
        multiple_choice: false,
        revoting_disabled: false,
        hide_results_until_close: false,
        open_answers: false,
        creator: true,
        poll_hash: 55,
        solution: Some("Basic arithmetic!".into()),
        solution_entities: vec![TextSpan {
            start: 0,
            end: 5,
            kind: TextStyleKind::Bold,
        }],
        attached_media: None,
        solution_media: None,
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut quiz_robot = render(quiz_snap, move |cmd| sink.borrow_mut().push(cmd));
    quiz_robot.find_by_tag("poll-quiz-solution").assert_exists();
    quiz_robot.find_by_text("Basic arithmetic!").assert_exists();
    assert!(!quiz_robot.find_by_tag("poll-retract-vote").exists());
    assert!(quiz_robot.find_by_tag("poll-voters-btn").click());
    quiz_robot.wait_for_motion();
    assert!(quiz_robot.find_by_tag("poll-refresh-btn").click());
    quiz_robot.wait_for_motion();
    // First tap on Stop poll asks for confirmation without dispatching ClosePoll.
    assert!(quiz_robot.find_by_tag("poll-close-btn").click());
    quiz_robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ClosePoll { .. }))
    );
    assert!(quiz_robot.find_by_tag("poll-close-cancel-btn").click());
    quiz_robot.wait_for_motion();
    assert!(quiz_robot.find_by_tag("poll-close-btn").click());
    quiz_robot.wait_for_motion();
    assert!(quiz_robot.find_by_tag("poll-close-confirm-btn").click());
    quiz_robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenPollVoters {
            chat,
            message_id: 1,
            option: None,
        } if *chat == CHAT
    )));
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::RefreshPollResults {
            chat,
            message_id: 1,
        } if *chat == CHAT
    )));
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ClosePoll {
            chat,
            message_id: 1,
        } if *chat == CHAT
    )));
}

#[test]
fn poll_composer_validates_and_creates_quiz_from_attach_tray_on_narrow_screen() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    // Other commands, such as saving a draft, can arrive during this dialog.
    let mut robot = render(conversation(), move |cmd| {
        if let ClientCommand::CreatePoll(draft) = cmd {
            sink.borrow_mut().push(draft);
        }
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-poll").click());
    robot.wait_for_motion();
    robot.find_by_tag("poll-composer-dialog").assert_exists();

    // Tapping disabled submit with empty question must neither submit nor dismiss modal.
    assert_poll_submit(&mut robot, false);
    let _ = robot.find_by_tag("poll-create-submit").click();
    robot.wait_for_motion();
    assert!(commands.borrow().is_empty());
    robot.find_by_tag("poll-composer-dialog").assert_exists();

    // Fill question, description, two options, toggle public + quiz mode, mark both options as
    // correct, then scroll the narrow 320x640 form body to configure Polls 2.0 controls & explanation.
    assert!(robot.find_by_tag("poll-question-input").click());
    assert!(robot.shell_mut().on_paste("Best UI toolkit?"));
    assert!(robot.find_by_tag("poll-description-input").click());
    assert!(robot.shell_mut().on_paste("Choose every Rust option"));
    assert!(robot.find_by_tag("poll-option-input-0").click());
    assert!(robot.shell_mut().on_paste("Other"));
    assert!(robot.find_by_tag("poll-option-input-1").click());
    assert!(robot.shell_mut().on_paste("**Cranpose**"));
    robot.drag(160.0, 480.0, 160.0, 180.0);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-toggle-anonymous").click());
    assert!(robot.find_by_tag("poll-toggle-open-answers").click());
    assert!(robot.find_by_tag("poll-toggle-quiz").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("poll-toggle-multiple").exists());
    assert!(!robot.find_by_tag("poll-toggle-open-answers").exists());
    assert!(robot.find_by_tag("poll-toggle-shuffle").click());
    assert!(robot.find_by_tag("poll-toggle-no-revote").click());
    assert!(robot.find_by_tag("poll-toggle-hide-results").click());
    robot.drag(160.0, 480.0, 160.0, 120.0);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-timer-300").click());
    assert!(robot.find_by_tag("poll-solution-input").click());
    assert!(robot.shell_mut().on_paste("Pure Rust!"));
    robot.drag(160.0, 180.0, 160.0, 520.0);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-correct-0").click());
    assert!(robot.find_by_tag("poll-correct-1").click());
    robot.wait_for_motion();

    assert_poll_submit(&mut robot, true);
    assert!(robot.find_by_tag("poll-create-submit").click());
    robot.wait_for_motion();

    let submitted = commands.borrow();
    let [draft] = submitted.as_slice() else {
        panic!("expected exactly one poll submission");
    };
    assert_eq!(draft.chat, CHAT);
    assert_eq!(draft.question, "Best UI toolkit?");
    assert_eq!(draft.description, "Choose every Rust option");
    assert_eq!(draft.options, ["Other", "**Cranpose**"]);
    assert!(!draft.anonymous);
    assert!(draft.quiz);
    assert!(!draft.multiple_choice);
    assert!(!draft.open_answers);
    assert!(draft.shuffle_answers);
    assert!(draft.revoting_disabled);
    assert!(draft.hide_results_until_close);
    assert_eq!(draft.close_period_secs, Some(300));
    assert_eq!(draft.correct_options, vec![0, 1]);
    assert_eq!(draft.solution, "Pure Rust!");
}

fn assert_poll_submit(robot: &mut support::Robot, enabled: bool) {
    let tree = cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("screen");
    let submit = tree
        .find_by_tag("poll-create-submit")
        .expect("submit button");
    assert_eq!(submit.enabled, enabled);
    assert_eq!(submit.clickable, enabled);
    assert_eq!(
        submit.widget_role,
        Some(cranpose::SemanticsWidgetRole::Button)
    );
}

#[test]
fn poll_voters_dialog_filters_paginates_and_opens_voter_profile() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.poll_voters = Some(PollVotersState {
        chat: CHAT,
        message_id: 9,
        poll_id: 99,
        question: "Ship tonight?".into(),
        options: vec![
            PollOptionView {
                text: "Yes".into(),
                entities: vec![],
                option: b"0".to_vec(),
                voters: Some(2),
                chosen: true,
                correct: false,
                media: None,
            },
            PollOptionView {
                text: "Later".into(),
                entities: vec![],
                option: b"1".to_vec(),
                voters: Some(1),
                chosen: false,
                correct: false,
                media: None,
            },
        ],
        selected_option: None,
        total_count: 3,
        voters: vec![PollVoterEntry {
            chat: ChatId::User(501),
            name: "Alice".into(),
            username: Some("alice".into()),
            option_labels: vec!["Yes".into()],
            date_label: "12:05".into(),
            avatar_color: 1,
            avatar_bytes: None,
        }],
        next_offset: Some("cur-2".into()),
        loading: false,
        error: None,
    });

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();

    robot.find_by_tag("poll-voters-dialog").assert_exists();
    robot.find_by_text("@alice · Yes · 12:05").assert_exists();
    assert!(robot.find_by_tag("poll-voters-filter-1").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-voters-load-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-voter-row-0").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenPollVoters {
            chat,
            message_id: 9,
            option: Some(tok),
        } if *chat == CHAT && tok == b"1"
    )));
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadMorePollVoters))
    );
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChatInfo(ChatId::User(501))))
    );
}

#[test]
fn settings_saved_messages_opens_self_chat() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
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

    support::open_settings(&mut robot);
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

#[test]
fn multi_correct_quiz_selects_multiple_answers_before_submitting() {
    let mut snap = conversation();
    snap.active_messages[0].attachment = Some(MessageAttachment::Poll {
        poll_id: 79,
        question: "Which numbers are prime?".into(),
        question_entities: vec![],
        options: vec![
            PollOptionView {
                text: "2".into(),
                entities: vec![],
                option: b"0".to_vec(),
                voters: None,
                chosen: false,
                correct: false,
                media: None,
            },
            PollOptionView {
                text: "4".into(),
                entities: vec![],
                option: b"1".to_vec(),
                voters: None,
                chosen: false,
                correct: false,
                media: None,
            },
            PollOptionView {
                text: "5".into(),
                entities: vec![],
                option: b"2".to_vec(),
                voters: None,
                chosen: false,
                correct: false,
                media: None,
            },
        ],
        total_voters: 0,
        closed: false,
        public_voters: false,
        quiz: true,
        multiple_choice: true,
        revoting_disabled: false,
        hide_results_until_close: false,
        open_answers: false,
        creator: false,
        poll_hash: 88,
        solution: None,
        solution_entities: vec![],
        attached_media: None,
        solution_media: None,
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Selecting the first option must stage it instead of locking the quiz on first tap.
    assert!(robot.find_by_tag("poll-opt-0").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::VotePoll { .. })),
        "multi-correct quiz must not submit on first option tap"
    );

    assert!(robot.find_by_tag("poll-opt-2").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-submit-vote").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::VotePoll {
            chat,
            message_id: 1,
            options,
        } if *chat == CHAT && options == &[b"0".to_vec(), b"2".to_vec()]
    )));
}

#[test]
fn revoting_disabled_and_hide_results_until_close_enforce_poll_policies() {
    let mut open_snap = conversation();
    open_snap.active_messages[0].attachment = Some(MessageAttachment::Poll {
        poll_id: 80,
        question: "Locked blind poll".into(),
        question_entities: vec![],
        options: vec![
            PollOptionView {
                text: "Yes".into(),
                entities: vec![],
                option: b"0".to_vec(),
                voters: Some(3),
                chosen: true,
                correct: false,
                media: None,
            },
            PollOptionView {
                text: "No".into(),
                entities: vec![],
                option: b"1".to_vec(),
                voters: Some(1),
                chosen: false,
                correct: false,
                media: None,
            },
        ],
        total_voters: 4,
        closed: false,
        public_voters: true,
        quiz: false,
        multiple_choice: false,
        revoting_disabled: true,
        hide_results_until_close: true,
        open_answers: false,
        creator: false,
        poll_hash: 91,
        solution: None,
        solution_entities: vec![],
        attached_media: None,
        solution_media: None,
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut open_robot = render(open_snap.clone(), move |cmd| sink.borrow_mut().push(cmd));

    // Open poll with revoting disabled & hidden results: no Retract, no Voters, no % counts, no re-vote tap.
    assert!(!open_robot.find_by_tag("poll-retract-vote").exists());
    assert!(!open_robot.find_by_tag("poll-voters-btn").exists());
    assert!(!open_robot.find_by_text("75%").exists());
    assert!(
        open_robot
            .find_by_text("Public poll · Results hidden until close")
            .exists()
    );
    let _ = open_robot.find_by_tag("poll-opt-1").click();
    open_robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::VotePoll { .. })),
        "revoting_disabled poll must ignore option taps once voted"
    );
    drop(open_robot);

    // Once closed, percentages and public voter inspection become visible.
    let mut closed_snap = open_snap;
    if let Some(MessageAttachment::Poll { closed, .. }) =
        &mut closed_snap.active_messages[0].attachment
    {
        *closed = true;
    }
    let mut closed_robot = render(closed_snap, |_| {});
    assert!(closed_robot.find_by_text("75%").exists());
    assert!(closed_robot.find_by_tag("poll-voters-btn").exists());
    assert!(!closed_robot.find_by_tag("poll-retract-vote").exists());
}

struct SequenceMediaPicker {
    files: Vec<(&'static str, &'static str, Vec<u8>)>,
    next: AtomicUsize,
}

impl FilePicker for SequenceMediaPicker {
    fn pick_file(
        &self,
        options: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        assert!(options.mime_types().iter().any(|mime| mime == "video/mp4"));
        let idx = self.next.fetch_add(1, Ordering::Relaxed);
        let entry = self.files.get(idx).cloned();
        Box::pin(async move {
            let Some((name, mime, bytes)) = entry else {
                return Ok(None);
            };
            let mut meta = ContentMetadata::named(name);
            meta.mime_type = Some(mime.to_owned());
            Ok(Some(BytesContent::new(meta, bytes).handle()))
        })
    }

    fn pick_folder(
        &self,
        _options: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentFolderRef>, FilePickerError>> {
        Box::pin(async { Ok(None) })
    }
}

static PICKER_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn poll_composer_attaches_question_option_and_explanation_media_and_poll_card_renders_them() {
    let _guard = PICKER_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    set_platform_file_picker(Rc::new(SequenceMediaPicker {
        files: vec![
            ("empty.png", "image/png", Vec::new()),
            ("question.png", "image/png", vec![0x89, b'P', b'N', b'G']),
            ("choice0.mp4", "application/octet-stream", vec![0, 0, 0, 1]),
            ("explain.jpg", "image/jpeg", vec![0xFF, 0xD8, 0xFF, 0xD9]),
        ],
        next: AtomicUsize::new(0),
    }));

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let first_try = std::cell::Cell::new(true);
    let preview = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_feedback(move |cmd| {
            use crangram_client::client::DispatchFeedback;
            if matches!(cmd, ClientCommand::CreatePoll(_)) && first_try.replace(false) {
                DispatchFeedback::KeepDraft
            } else {
                DispatchFeedback::Handled
            }
        });
    let mut robot = support::render_commands(conversation(), preview, None);
    robot.set_viewport(600, 960);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-poll").click());
    robot.wait_for_motion();

    assert!(robot.find_by_tag("poll-question-input").click());
    assert!(robot.shell_mut().on_paste("Pick the clip"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-attach-question-media").click());
    robot.wait_for_motion();
    robot.find_by_tag("poll-attachment-status").assert_exists();
    assert!(!robot.find_by_tag("poll-question-media-chip").exists());
    assert!(robot.find_by_tag("poll-attach-question-media").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("poll-attachment-status").exists());
    robot
        .find_by_tag("poll-question-media-chip")
        .assert_exists();

    assert!(robot.find_by_tag("poll-option-input-0").click());
    assert!(robot.shell_mut().on_paste("Clip A"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-attach-option-media-0").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("poll-option-media-chip-0")
        .assert_exists();

    assert!(robot.find_by_tag("poll-option-input-1").click());
    assert!(robot.shell_mut().on_paste("Clip B"));
    robot.wait_for_motion();

    assert!(robot.find_by_tag("poll-toggle-quiz").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-correct-0").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-attach-solution-media").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("poll-solution-media-chip")
        .assert_exists();

    assert!(robot.find_by_tag("poll-create-submit").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("poll-question-media-chip")
        .assert_exists();
    assert!(robot.find_by_tag("poll-create-submit").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("poll-question-media-chip").exists());
    clear_platform_file_picker();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::CreatePoll(draft)
            if draft.question_media.as_ref().is_some_and(|m| m.file_name == "question.png")
                && draft.option_media.first().and_then(Option::as_ref).is_some_and(|m| m.file_name == "choice0.mp4" && m.mime_type == "video/mp4")
                && draft.solution_media.as_ref().is_some_and(|m| m.file_name == "explain.jpg")
    )));
    drop(robot);

    // Verify rendered poll card displays question media, per-option media, and quiz explanation media.
    let mut snap = conversation();
    snap.active_messages[0].attachment = Some(MessageAttachment::Poll {
        poll_id: 91,
        question: "Pick the clip".into(),
        question_entities: vec![],
        options: vec![
            PollOptionView {
                text: "Clip A".into(),
                entities: vec![],
                option: b"0".to_vec(),
                voters: Some(3),
                chosen: true,
                correct: true,
                media: Some(PollEmbeddedMedia {
                    kind_label: "Video".into(),
                    file_name: Some("choice0.mp4".into()),
                    mime_type: Some("video/mp4".into()),
                    preview_bytes: None,
                    width: 320,
                    height: 240,
                }),
            },
            PollOptionView {
                text: "Clip B".into(),
                entities: vec![],
                option: b"1".to_vec(),
                voters: Some(1),
                chosen: false,
                correct: false,
                media: None,
            },
        ],
        total_voters: 4,
        closed: false,
        public_voters: false,
        quiz: true,
        multiple_choice: false,
        revoting_disabled: false,
        hide_results_until_close: false,
        open_answers: false,
        creator: true,
        poll_hash: 1,
        solution: Some("Clip A wins.".into()),
        solution_entities: vec![],
        attached_media: Some(Box::new(PollEmbeddedMedia {
            kind_label: "Photo".into(),
            file_name: Some("question.png".into()),
            mime_type: Some("image/png".into()),
            preview_bytes: None,
            width: 640,
            height: 480,
        })),
        solution_media: Some(Box::new(PollEmbeddedMedia {
            kind_label: "Photo".into(),
            file_name: Some("explain.jpg".into()),
            mime_type: Some("image/jpeg".into()),
            preview_bytes: None,
            width: 640,
            height: 480,
        })),
    });
    let mut view_robot = render(snap, |_| {});
    view_robot
        .find_by_tag("poll-attached-media")
        .assert_exists();
    view_robot
        .find_by_tag("poll-option-media-0")
        .assert_exists();
    view_robot
        .find_by_tag("poll-solution-media")
        .assert_exists();
}

#[test]
fn open_answers_poll_allows_adding_new_choice_from_poll_card() {
    let mut snap = conversation();
    snap.active_messages[0].text.clear();
    snap.active_messages[0].attachment = Some(MessageAttachment::Poll {
        poll_id: 909,
        question: "Favorite language?".into(),
        question_entities: vec![],
        options: vec![
            PollOptionView {
                text: "Rust".into(),
                entities: vec![],
                option: b"0".to_vec(),
                voters: None,
                chosen: false,
                correct: false,
                media: None,
            },
            PollOptionView {
                text: "Gleam".into(),
                entities: vec![],
                option: b"1".to_vec(),
                voters: None,
                chosen: false,
                correct: false,
                media: None,
            },
        ],
        total_voters: 0,
        closed: false,
        public_voters: true,
        quiz: false,
        multiple_choice: false,
        revoting_disabled: false,
        hide_results_until_close: false,
        open_answers: true,
        creator: false,
        poll_hash: 1,
        solution: None,
        solution_entities: vec![],
        attached_media: None,
        solution_media: None,
    });

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("poll-add-option-row").assert_exists();
    assert!(robot.find_by_tag("poll-add-option-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Zig"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("poll-add-option-btn").click());
    robot.wait_for_motion();

    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::AddPollAnswer {
            chat: CHAT,
            message_id: 1,
            text,
        } if text == "Zig"
    )));
}
