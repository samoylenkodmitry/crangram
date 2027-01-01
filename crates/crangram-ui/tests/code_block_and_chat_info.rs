//! Headless UI verification for syntax-highlighted fenced code blocks (`messageEntityPre`)
//! with per-block Copy headers and single-line non-wrapping channel profile action buttons.

#![cfg(feature = "preview")]

#[path = "support/selection.rs"]
mod selection;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{ChatId, ChatInfoView, ChatMessage, ClientCommand, TextSpan, TextStyleKind};
use cranpose::prelude::ImeAction;
use cranpose_testing::create_headless_robot_test;
use support::{conversation, render};

#[test]
fn fenced_code_blocks_render_language_header_copy_button_and_respect_spoilers_and_protection() {
    let body = "Solution:\nfn main() {\n    println!(\"hi\");\n}\nDone";
    let code_start = body.find("fn main").expect("code start");
    let code_end = body.find("\nDone").expect("code end");

    let mut snap = conversation();
    snap.active_messages[0] = ChatMessage {
        id: 10,
        text: body.into(),
        entities: vec![TextSpan {
            start: code_start,
            end: code_end,
            kind: TextStyleKind::Pre {
                language: "rust".into(),
            },
        }],
        ..snap.active_messages[0].clone()
    };

    let mut robot = render(snap.clone(), |_| {});
    let block_tag = format!("code-block-10-{code_start}");
    let lang_tag = format!("code-block-lang-10-{code_start}");
    let copy_tag = format!("copy-code-10-{code_start}");

    robot.find_by_tag(&block_tag).assert_exists();
    robot.find_by_tag(&lang_tag).assert_exists();
    robot.find_by_text("RUST").assert_exists();
    robot.find_by_tag(&copy_tag).assert_exists();
    robot.find_by_text("Copy").assert_exists();

    assert!(robot.find_by_tag(&copy_tag).click());
    robot.wait_for_motion();
    robot.find_by_text("Copied").assert_exists();
    drop(robot);

    // Protected messages must omit both the Copy button and text selection container.
    let mut protected_snap = snap.clone();
    protected_snap.active_messages[0].protected = true;
    let mut protected_robot = render(protected_snap, |_| {});
    protected_robot.find_by_tag(&block_tag).assert_exists();
    assert!(
        !protected_robot.find_by_tag(&copy_tag).exists(),
        "protected messages must not expose a Copy button on code blocks"
    );
    assert!(
        !protected_robot
            .find_by_tag(&format!("message-text-10-{code_start}"))
            .exists(),
        "protected code blocks must not mount a selection container"
    );
    drop(protected_robot);

    // Spoiler-covered code stays hidden behind the animated text spoiler until tapped.
    let mut spoiler_snap = snap;
    spoiler_snap.active_messages[0].entities.push(TextSpan {
        start: code_start,
        end: code_end,
        kind: TextStyleKind::Spoiler,
    });
    let spoiler_store = cranpose_coroflow::ViewModelStore::default();
    spoiler_store.put((), crangram_ui::PreviewCommands::new(|_| {}));
    let mut spoiler_robot = create_headless_robot_test(480, 800, move || {
        cranpose_coroflow::ProvideViewModelStore(spoiler_store.clone(), || {
            crangram_ui::CrangramPreview(
                spoiler_snap.clone(),
                crangram_ui::PreviewOverlays::default(),
            );
        });
    });
    spoiler_robot.wait_for_idle();
    assert!(
        !spoiler_robot.find_by_tag(&block_tag).exists(),
        "code inside an unrevealed spoiler must not render an uncovered code card"
    );
}

#[test]
fn selecting_inside_highlighted_code_block_quotes_with_utf16_emoji_offset() {
    let code_line = "fn compute_answer(x: i32)";
    let body = format!("🦀 Note:\n{code_line}");
    let code_start = body.find(code_line).expect("code start");
    let code_end = code_start + code_line.len();

    let mut snap = conversation();
    snap.active_messages[0] = ChatMessage {
        id: 1,
        text: body.clone(),
        entities: vec![TextSpan {
            start: code_start,
            end: code_end,
            kind: TextStyleKind::Pre {
                language: "rust".into(),
            },
        }],
        ..snap.active_messages[0].clone()
    };

    let sends = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&sends);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SendText {
            reply_to_id, quote, ..
        } = cmd
        {
            record.borrow_mut().push((reply_to_id, quote));
        }
    });

    robot
        .find_by_tag(&format!("message-text-1-{code_start}"))
        .assert_exists();
    selection::hold_message(&mut robot, code_line);
    assert!(robot.find_by_text("Quote").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();

    let sent = sends.borrow();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, Some(1));
    let quote = sent[0].1.as_ref().expect("quoted code slice");
    assert!(
        code_line.contains(quote.text()),
        "expected quoted text inside code block, got {:?}",
        quote.text()
    );
    let byte_pos = body.find(quote.text()).expect("quote in body");
    let expected_utf16 = body[..byte_pos].encode_utf16().count();
    assert_eq!(
        usize::try_from(quote.offset()).expect("non-negative offset"),
        expected_utf16,
        "UTF-16 quote offset must account for preceding surrogate-pair emoji"
    );
}

#[test]
fn narrow_channel_chat_info_keeps_action_labels_on_single_line() {
    use crangram_client::SharedMediaTab;

    let channel = ChatId::Channel(505);
    let mut snap = conversation();
    snap.active_chat = Some(channel);
    snap.dialogs[0].id = channel;
    snap.dialogs[0].title = "Leetcode_daily".into();
    snap.dialogs[0].is_channel = true;
    snap.chat_info = Some(ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat: channel,
        title: "Leetcode_daily".into(),
        username: Some("leetcode_daily".into()),
        phone: None,
        bio: "Daily algorithm solutions".into(),
        member_count: Some(1_600),
        online_count: None,
        common_chats_count: None,
        invite_link: Some("https://t.me/leetcode_daily".into()),
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel: true,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        avatar_bytes: None,
        avatar_color: 2,
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |command| sink.borrow_mut().push(command));
    robot.set_viewport(320, 760);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("chat-info-manage").click());
    robot.wait_for_motion();
    for scale in [1.0, 1.3] {
        robot.shell_mut().set_font_scale(scale);
        robot.wait_for_motion();
        for (label, tag) in [
            ("Statistics", "chat-info-stats-btn"),
            ("Welcome message", "chat-info-welcome-ephemeral-btn"),
            ("Administrators", "manage-administrators"),
            ("Admin log", "chat-info-admin-log"),
        ] {
            let button = robot.find_by_tag(tag).bounds().expect("profile action");
            let bounds = robot
                .find_by_text(label)
                .bounds()
                .unwrap_or_else(|| panic!("expected visible action label '{label}'"));
            assert!(
                bounds.height < 22.0 * scale,
                "{label} wrapped at {scale}: {bounds:?}"
            );
            assert!(
                button.x >= 0.0 && button.x + button.width <= 320.0,
                "{label}: {button:?}"
            );
            assert!(
                button.height >= 44.0 && button.width >= 44.0,
                "{label}: {button:?}"
            );
        }
    }
    assert!(robot.find_by_tag("chat-info-admin-log").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|command| matches!(
        command, ClientCommand::OpenAdminLog {chat, ..} if *chat == channel
    )));
}
