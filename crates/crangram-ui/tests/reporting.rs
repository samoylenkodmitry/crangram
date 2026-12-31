//! Exercises message reporting option trees, required comment validation, peer reporting,
//! spam reporting, and narrow viewport layout.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "reporting/sponsored.rs"]
mod sponsored;
mod support;

use crangram_client::{
    ChatId, ChatInfoView, ClientCommand, PeerReportReason, ReportFlow, ReportOption, ReportStep,
    ReportTarget, SharedMediaTab,
};
use support::{CHAT, conversation, render};

#[test]
fn incoming_message_actions_start_message_report_while_outgoing_hides_it() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.active_messages[0].outgoing = true;

    let mut robot = render(snap.clone(), move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("msg-action-report").exists());
    drop(robot);

    let commands_in = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink_in = Rc::clone(&commands_in);
    snap.active_messages[0].outgoing = false;
    snap.active_messages[0].id = 42;
    let mut robot_in = render(snap, move |cmd| sink_in.borrow_mut().push(cmd));
    assert!(robot_in.find_by_text("12:00").click());
    robot_in.wait_for_motion();
    assert!(robot_in.find_by_tag("msg-action-report").click());
    robot_in.wait_for_motion();

    assert!(
        commands_in.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::StartMessageReport {
                chat: CHAT,
                message_ids,
            } if message_ids == &[42]
        )),
        "expected StartMessageReport([42]), got: {:?}",
        commands_in.borrow()
    );
}

#[test]
fn report_dialog_walks_server_options_required_comment_and_done_on_narrow_screen() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.report_flow = Some(ReportFlow {
        target: ReportTarget::Messages {
            chat: CHAT,
            message_ids: vec![42],
        },
        title: "Scammer".into(),
        step: ReportStep::ChooseOption {
            title: "Why are you reporting this?".into(),
            options: vec![
                ReportOption {
                    text: "Spam".into(),
                    token: b"spam_tok".to_vec(),
                },
                ReportOption {
                    text: "Scam or phishing".into(),
                    token: b"scam_tok".to_vec(),
                },
            ],
        },
        can_go_back: false,
        submitting: false,
        error: None,
    });

    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();

    robot.find_by_tag("report-dialog").assert_exists();
    robot.find_by_tag("report-prompt-title").assert_exists();
    let opt_bounds = robot
        .find_by_tag("report-option-1")
        .bounds()
        .expect("option bounds");
    assert!(
        opt_bounds.x >= 0.0
            && opt_bounds.x + opt_bounds.width <= 320.0
            && opt_bounds.y + opt_bounds.height <= 640.0,
        "report option clipped: {opt_bounds:?}"
    );
    assert!(robot.find_by_tag("report-option-1").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ChooseReportOption { option } if option == b"scam_tok"
        )),
        "expected ChooseReportOption(scam_tok), got: {:?}",
        commands.borrow()
    );

    // Move to required comment step.
    snap.report_flow = Some(ReportFlow {
        target: ReportTarget::Messages {
            chat: CHAT,
            message_ids: vec![42],
        },
        title: "Scammer".into(),
        step: ReportStep::AddComment {
            optional: false,
            option: b"final_tok".to_vec(),
        },
        can_go_back: true,
        submitting: false,
        error: None,
    });
    updates.set(snap.clone());
    robot.wait_for_motion();

    // Back button is available on nested steps.
    assert!(robot.find_by_tag("report-back-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ReportBack))
    );

    // Disabled submit with empty required comment dispatches nothing.
    let before_count = commands.borrow().len();
    let _ = robot.find_by_tag("report-submit-comment").click();
    robot.wait_for_motion();
    assert_eq!(commands.borrow().len(), before_count);

    // Entering comment enables submit and sends SubmitMessageReportComment.
    assert!(robot.find_by_tag("report-comment-input").click());
    assert!(robot.shell_mut().on_paste("Phishing URL"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("report-submit-comment").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SubmitMessageReportComment { option, message }
                if option == b"final_tok" && message == "Phishing URL"
        )),
        "expected SubmitMessageReportComment, got: {:?}",
        commands.borrow()
    );

    // Confirmation step closes cleanly on Done.
    snap.report_flow = Some(ReportFlow {
        target: ReportTarget::Messages {
            chat: CHAT,
            message_ids: vec![42],
        },
        title: "Scammer".into(),
        step: ReportStep::Submitted {
            summary: "Report submitted to Telegram.".into(),
        },
        can_go_back: false,
        submitting: false,
        error: None,
    });
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("report-submitted").assert_exists();
    assert!(robot.find_by_tag("report-done-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CloseReport))
    );
}

#[test]
fn peer_report_modal_supports_quick_spam_and_reason_submission_and_info_entry() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.chat_info = Some(ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat: CHAT,
        title: "Suspicious".into(),
        username: Some("suspicious".into()),
        phone: None,
        bio: String::new(),
        member_count: None,
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        avatar_color: 0,
        avatar_bytes: None,
    });

    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);

    // Open expanded actions in ChatInfo and click Report.
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-report-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::StartPeerReport(ChatId::User(1)))),
        "expected StartPeerReport(CHAT), got: {:?}",
        commands.borrow()
    );

    // Render peer report modal and test both Quick Spam and reason submit.
    snap.chat_info = None;
    snap.report_flow = Some(ReportFlow {
        target: ReportTarget::Peer { chat: CHAT },
        title: "Suspicious".into(),
        step: ReportStep::ChoosePeerReason,
        can_go_back: false,
        submitting: false,
        error: None,
    });
    updates.set(snap);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("report-spam-quick-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ReportPeerSpam(CHAT)))
    );

    assert!(robot.find_by_tag("report-reason-fake").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("report-peer-comment-input").click());
    assert!(robot.shell_mut().on_paste("Impersonator"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("report-submit-peer-btn").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SubmitPeerReport {
                chat: CHAT,
                reason: PeerReportReason::Fake,
                message,
            } if message == "Impersonator"
        )),
        "expected SubmitPeerReport(Fake, Impersonator), got: {:?}",
        commands.borrow()
    );
}
