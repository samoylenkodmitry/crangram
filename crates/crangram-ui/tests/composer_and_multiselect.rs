//! Headless UI tests for composer Markdown, autocomplete, silent send, and multi-select bulk actions.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    ChatId, ChatMessage, ClientCommand, DeliveryState, SendDeliveryMode, TextSpan, TextStyleKind,
};
use cranpose::prelude::ImeAction;
use support::{CHAT, conversation, render};

fn sample_msg(id: i64, text: &str) -> ChatMessage {
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: None,
        sender_name: "You".into(),
        outgoing: true,
        text: text.into(),
        entities: vec![],
        date: 1_700_000_000 + (id as i32),
        time_label: format!("12:{:02}", id % 60),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: vec![],
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
    }
}

#[test]
fn composer_markdown_and_silent_send_dispatch_rich_entities_and_reset_silent() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Toggle silent send via attach/format strip.
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-silent-toggle").click());
    robot.wait_for_motion();
    robot.find_by_tag("composer-silent-banner").assert_exists();

    // Send formatted Markdown silently.
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("**bold** __ital__ `code`"));
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();

    // Silent resets to Normal after sending.
    assert!(!robot.find_by_tag("composer-silent-banner").exists());
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("normal follow-up"));
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();

    let sends: Vec<(String, Vec<TextSpan>, SendDeliveryMode)> = commands
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::SendText {
                chat,
                text,
                entities,
                delivery_mode,
                ..
            } if *chat == CHAT => Some((text.clone(), entities.clone(), *delivery_mode)),
            _ => None,
        })
        .collect();
    assert_eq!(sends.len(), 2);
    assert_eq!(sends[0].0, "bold ital code");
    assert_eq!(sends[0].2, SendDeliveryMode::Silent);
    assert!(sends[0].1.contains(&TextSpan {
        start: 0,
        end: 4,
        kind: TextStyleKind::Bold,
    }));
    assert!(sends[0].1.contains(&TextSpan {
        start: 5,
        end: 9,
        kind: TextStyleKind::Italic,
    }));
    assert!(sends[0].1.contains(&TextSpan {
        start: 10,
        end: 14,
        kind: TextStyleKind::Code,
    }));
    assert_eq!(sends[1].0, "normal follow-up");
    assert_eq!(sends[1].2, SendDeliveryMode::Normal);
}

#[test]
fn composer_autocomplete_replaces_emoji_shortcode_and_mention() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    snap.dialogs[0].username = Some("alice_dev".into());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("ship :rock"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-suggest-0").click());
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("@ali"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-suggest-0").click());
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();

    let sent_text = commands
        .borrow()
        .iter()
        .find_map(|cmd| match cmd {
            ClientCommand::SendText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .expect("expected SendText after autocomplete");
    assert_eq!(sent_text, "ship 🚀 @alice_dev");
}

#[test]
fn multi_select_forwards_and_deletes_multiple_messages() {
    let mut snap = conversation();
    let target = ChatId::User(99);
    let mut target_dialog = snap.dialogs[0].clone();
    target_dialog.id = target;
    target_dialog.title = "Target Chat".into();
    target_dialog.draft = None;
    snap.dialogs.push(target_dialog);
    snap.active_messages = vec![
        sample_msg(101, "First pick"),
        sample_msg(102, "Second pick"),
    ];
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Enter multi-select mode from message actions (click timestamp inside bubble).
    assert!(robot.find_by_text("12:41").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Select").click());
    robot.wait_for_motion();
    robot.find_by_text("1 selected").assert_exists();

    // Tap second message to add to selection.
    assert!(robot.find_by_text("12:42").click());
    robot.wait_for_motion();
    robot.find_by_text("2 selected").assert_exists();

    // Bulk forward both messages to Target Chat.
    assert!(robot.find_by_tag("selection-forward").click());
    robot.wait_for_motion();
    robot.find_by_text("Forward 2 messages").assert_exists();
    assert!(robot.find_by_text("Target Chat").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("confirm-forward").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ForwardMessages {
            source,
            message_ids,
            destination,
        } if *source == CHAT && *destination == target && message_ids == &[101, 102]
    )));

    // Re-enter multi-select and bulk delete both messages.
    assert!(robot.find_by_text("12:41").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Select").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("12:42").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("selection-delete").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteMessages {
            chat,
            message_ids,
        } if *chat == CHAT && message_ids == &[101, 102]
    )));

    let _: ChatId = target;
}
