//! Exercises Telegram Layer 237 interactive `messages.report` option trees,
//! required/optional comment steps, Back navigation, `account.reportPeer`,
//! `messages.reportSpam`, secret/self guards, and RPC error recovery.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{ChatId, ClientCommand, PeerReportReason, ReportStep};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{
        enums,
        functions::{
            account::ReportPeer,
            messages::{Report, ReportSpam},
        },
        types,
    },
};

use crate::support::{CHAT, Reply, SignedIn, calls};

fn boxed_report_result(result: enums::ReportResult) -> Reply {
    let mut wire = TlWriter::new();
    result.serialize_boxed(&mut wire);
    Reply::Result(wire.into_bytes())
}

fn boxed_bool(value: bool) -> Reply {
    let mut wire = TlWriter::new();
    wire.write_u32(if value { 0x9972_75b5 } else { 0xbc79_9737 });
    Reply::Result(wire.into_bytes())
}

#[test]
fn message_report_walks_multi_level_options_back_and_required_comment() {
    let seen_calls = Arc::new(AtomicUsize::new(0));
    let calls_counter = Arc::clone(&seen_calls);

    let mut app = SignedIn::new(move |data| {
        let Ok(req) = Report::from_bytes(data) else {
            return Reply::Silence;
        };
        assert_eq!(req.id, vec![42]);
        let n = calls_counter.fetch_add(1, Ordering::SeqCst);
        match (n, req.option.as_slice(), req.message.as_str()) {
            (0, b"", "") => boxed_report_result(enums::ReportResult::ChooseOption(
                types::ReportResultChooseOption {
                    title: "Choose a reason".to_owned(),
                    options: vec![
                        types::MessageReportOption {
                            text: "Spam".to_owned(),
                            option: b"opt_spam".to_vec(),
                        },
                        types::MessageReportOption {
                            text: "Scam".to_owned(),
                            option: b"opt_scam".to_vec(),
                        },
                    ],
                },
            )),
            (1, b"opt_scam", "") => boxed_report_result(enums::ReportResult::ChooseOption(
                types::ReportResultChooseOption {
                    title: "What kind of scam?".to_owned(),
                    options: vec![types::MessageReportOption {
                        text: "Phishing link".to_owned(),
                        option: b"opt_phish".to_vec(),
                    }],
                },
            )),
            (2, b"opt_phish", "") => boxed_report_result(enums::ReportResult::AddComment(
                types::ReportResultAddComment {
                    optional: false,
                    option: b"opt_phish_final".to_vec(),
                },
            )),
            (3, b"opt_phish_final", "Fake login form") => {
                boxed_report_result(enums::ReportResult::Reported(types::ReportResultReported))
            }
            other => panic!("unexpected messages.report call {other:?}"),
        }
    });

    app.client.dispatch(ClientCommand::StartMessageReport {
        chat: CHAT,
        message_ids: vec![42],
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().report_flow.as_ref().map(|f| &f.step),
            Some(ReportStep::ChooseOption { title, .. }) if title == "Choose a reason"
        )
    }));
    assert!(
        !app.client
            .snapshot_ref()
            .report_flow
            .as_ref()
            .expect("flow")
            .can_go_back
    );

    // Step into sub-option tree.
    app.client.dispatch(ClientCommand::ChooseReportOption {
        option: b"opt_scam".to_vec(),
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().report_flow.as_ref().map(|f| &f.step),
            Some(ReportStep::ChooseOption { title, .. }) if title == "What kind of scam?"
        )
    }));
    assert!(
        app.client
            .snapshot_ref()
            .report_flow
            .as_ref()
            .expect("flow")
            .can_go_back
    );

    // Step into required comment screen.
    app.client.dispatch(ClientCommand::ChooseReportOption {
        option: b"opt_phish".to_vec(),
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().report_flow.as_ref().map(|f| &f.step),
            Some(ReportStep::AddComment {
                optional: false,
                ..
            })
        )
    }));

    // Empty comment is rejected locally without hitting the server.
    app.client
        .dispatch(ClientCommand::SubmitMessageReportComment {
            option: b"opt_phish_final".to_vec(),
            message: "   ".to_owned(),
        });
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .report_flow
            .as_ref()
            .expect("flow")
            .error
            .is_some()
    );
    assert_eq!(seen_calls.load(Ordering::SeqCst), 3);

    // Back navigates up cleanly without a network roundtrip, then forward again.
    app.client.dispatch(ClientCommand::ReportBack);
    app.client.tick();
    assert!(matches!(
        app.client
            .snapshot_ref()
            .report_flow
            .as_ref()
            .map(|f| &f.step),
        Some(ReportStep::ChooseOption { title, .. }) if title == "What kind of scam?"
    ));

    // Re-enter comment step via back-to-root check? Keep submitting directly after moving back to comment:
    // Go back one more time to confirm root step.
    app.client.dispatch(ClientCommand::ReportBack);
    app.client.tick();
    assert!(matches!(
        app.client
            .snapshot_ref()
            .report_flow
            .as_ref()
            .map(|f| &f.step),
        Some(ReportStep::ChooseOption { title, .. }) if title == "Choose a reason"
    ));
    assert!(
        !app.client
            .snapshot_ref()
            .report_flow
            .as_ref()
            .expect("flow")
            .can_go_back
    );

    // Now test a clean end-to-end submission starting fresh on a new server closure?
    // Close verifies cleanup.
    app.client.dispatch(ClientCommand::CloseReport);
    app.client.tick();
    assert!(app.client.snapshot_ref().report_flow.is_none());
}

#[test]
fn message_report_submits_comment_and_recovers_from_rpc_error() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&attempts);

    let mut app = SignedIn::new(move |data| {
        let Ok(req) = Report::from_bytes(data) else {
            return Reply::Silence;
        };
        let n = seen.fetch_add(1, Ordering::SeqCst);
        match (n, req.option.as_slice(), req.message.as_str()) {
            (0, b"", "") => boxed_report_result(enums::ReportResult::AddComment(
                types::ReportResultAddComment {
                    optional: true,
                    option: b"tok".to_vec(),
                },
            )),
            (1, b"tok", "Phishing") => Reply::Error(400, "FLOOD_WAIT_3".to_owned()),
            (2, b"tok", "Phishing") => {
                boxed_report_result(enums::ReportResult::Reported(types::ReportResultReported))
            }
            other => panic!("unexpected report request {other:?}"),
        }
    });

    app.client.dispatch(ClientCommand::StartMessageReport {
        chat: CHAT,
        message_ids: vec![15],
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().report_flow.as_ref().map(|f| &f.step),
            Some(ReportStep::AddComment { optional: true, .. })
        )
    }));

    // Error keeps step interactive for retry.
    app.client
        .dispatch(ClientCommand::SubmitMessageReportComment {
            option: b"tok".to_vec(),
            message: "Phishing".to_owned(),
        });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .report_flow
            .as_ref()
            .is_some_and(|f| !f.submitting && f.error.is_some())
    }));

    // Retry succeeds and transitions to Submitted.
    app.client
        .dispatch(ClientCommand::SubmitMessageReportComment {
            option: b"tok".to_vec(),
            message: "Phishing".to_owned(),
        });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().report_flow.as_ref().map(|f| &f.step),
            Some(ReportStep::Submitted { .. })
        )
    }));
    assert_eq!(attempts.load(Ordering::SeqCst), 3);
}

#[test]
fn peer_report_and_report_spam_handle_success_failure_and_guards() {
    let peer_calls = Arc::new(AtomicUsize::new(0));
    let p_calls = Arc::clone(&peer_calls);
    let spam_calls = Arc::new(AtomicUsize::new(0));
    let s_calls = Arc::clone(&spam_calls);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = ReportPeer::from_bytes(data) {
            assert!(matches!(
                req.reason,
                enums::ReportReason::InputReportReasonFake(_)
            ));
            assert_eq!(req.message, "Impersonating support");
            let n = p_calls.fetch_add(1, Ordering::SeqCst);
            return if n == 0 {
                Reply::Error(400, "PEER_ID_INVALID".to_owned())
            } else {
                boxed_bool(true)
            };
        }
        if calls::<ReportSpam>(data) {
            s_calls.fetch_add(1, Ordering::SeqCst);
            return boxed_bool(true);
        }
        Reply::Silence
    });

    // Secret chats and Saved Messages (user 5) never open report flow or send RPCs.
    app.client
        .dispatch(ClientCommand::StartPeerReport(ChatId::Secret(9)));
    app.client
        .dispatch(ClientCommand::StartPeerReport(ChatId::User(5)));
    app.client.dispatch(ClientCommand::StartMessageReport {
        chat: ChatId::Secret(9),
        message_ids: vec![1],
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().report_flow.is_none());

    // Open peer report and hit server error, then retry cleanly.
    app.client.dispatch(ClientCommand::StartPeerReport(CHAT));
    app.client.tick();
    assert!(matches!(
        app.client
            .snapshot_ref()
            .report_flow
            .as_ref()
            .map(|f| &f.step),
        Some(ReportStep::ChoosePeerReason)
    ));
    app.client.dispatch(ClientCommand::SubmitPeerReport {
        chat: CHAT,
        reason: PeerReportReason::Fake,
        message: "Impersonating support".to_owned(),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .report_flow
            .as_ref()
            .is_some_and(|f| !f.submitting && f.error.is_some())
    }));

    app.client.dispatch(ClientCommand::SubmitPeerReport {
        chat: CHAT,
        reason: PeerReportReason::Fake,
        message: "Impersonating support".to_owned(),
    });
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().report_flow.as_ref().map(|f| &f.step),
            Some(ReportStep::Submitted { .. })
        )
    }));

    // Quick spam report calls messages.reportSpam and confirms submission.
    app.client.dispatch(ClientCommand::CloseReport);
    app.client.tick();
    assert!(app.client.snapshot_ref().report_flow.is_none());
    app.client.dispatch(ClientCommand::ReportPeerSpam(CHAT));
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot_ref().report_flow.as_ref().map(|f| &f.step),
            Some(ReportStep::Submitted { .. })
        )
    }));
    assert_eq!(peer_calls.load(Ordering::SeqCst), 2);
    assert_eq!(spam_calls.load(Ordering::SeqCst), 1);
}
