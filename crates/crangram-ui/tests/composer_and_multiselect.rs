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
        fact_check: None,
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

    assert!(robot.shell_mut().on_paste("@ali"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-suggest-0").click());
    robot.wait_for_motion();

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
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteMessages { .. } | ClientCommand::DeleteMessagesForMe { .. }
    )));
    assert!(robot.find_by_tag("delete-for-me").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteMessagesForMe {
            chat,
            message_ids,
        } if *chat == CHAT && message_ids == &[101, 102]
    )));

    let _: ChatId = target;
}

fn move_left(robot: &mut support::Robot, suffix: &str, mods: cranpose::Modifiers) {
    use cranpose::prelude::{Key, KeyEvent};
    for _ in suffix.chars() {
        assert!(
            robot
                .shell_mut()
                .on_key_event(&KeyEvent::key_down_with_modifiers(
                    Key::DirectionLeft,
                    "",
                    mods
                ))
        );
    }
    robot.wait_for_idle();
}

#[test]
fn a_display_name_is_never_invented_as_a_telegram_username() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    snap.active_messages[0].sender_name = "Project Lead".into();
    snap.active_messages[0].sender_id = Some(ChatId::User(12));
    snap.active_messages[0].outgoing = false;
    let mut robot = render(snap, |_| {});
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("@proj"));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("composer-suggest-0").exists());
}

#[test]
fn a_contact_mention_at_the_caret_preserves_the_rest_of_the_draft() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    snap.contacts.push(crangram_client::ContactSummary {
        user_id: 12,
        username: Some("real_handle".into()),
        name: "Ольга".into(),
        phone: None,
        online: false,
        access_hash: 1,
    });
    let mut robot = render(snap, |_| {});
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("Hi 👋 @оль tomorrow"));
    move_left(&mut robot, " tomorrow", cranpose::Modifiers::NONE);
    assert!(robot.find_by_tag("composer-suggest-0").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("composer-autocomplete").exists());
    assert!(robot.shell_mut().on_paste("early "));
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("draft").text,
        "Hi 👋 @real_handle early tomorrow"
    );
}

#[test]
fn formatting_a_reverse_selection_wraps_only_the_selected_text() {
    use cranpose::prelude::{Key, KeyEvent, Modifiers};
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    let mut robot = render(snap, |_| {});
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("Hi 👋 до встречи!"));
    move_left(&mut robot, "!", Modifiers::NONE);
    move_left(
        &mut robot,
        "до встречи",
        Modifiers {
            shift: true,
            ..Modifiers::NONE
        },
    );
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down_with_modifiers(
                Key::B,
                "",
                Modifiers {
                    ctrl: true,
                    ..Modifiers::NONE
                }
            ))
    );
    robot.wait_for_idle();
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("draft").text,
        "Hi 👋 **до встречи**!"
    );
    for expected in ["Hi 👋 **<u>до встречи</u>**!", "Hi 👋 **до встречи**!"]
    {
        assert!(
            robot
                .shell_mut()
                .on_key_event(&KeyEvent::key_down_with_modifiers(
                    Key::U,
                    "",
                    Modifiers {
                        ctrl: true,
                        ..Modifiers::NONE
                    }
                ))
        );
        robot.wait_for_idle();
        assert_eq!(
            robot.shell_mut().ime_editor_state().expect("draft").text,
            expected
        );
    }
}

#[test]
fn suggestions_keep_a_single_touch_row_and_scroll_to_later_matches() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    for index in 1..=6 {
        snap.contacts.push(crangram_client::ContactSummary {
            user_id: index,
            username: Some(format!("editor_{index}")),
            name: format!("Editor number {index}"),
            phone: None,
            online: false,
            access_hash: 1,
        });
    }
    let mut robot = render(snap, |_| {});
    robot.shell_mut().set_buffer_size(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste("@edit"));
    robot.wait_for_motion();
    let first = robot
        .find_by_tag("composer-suggest-0")
        .bounds()
        .expect("first");
    let second = robot
        .find_by_tag("composer-suggest-1")
        .bounds()
        .expect("second");
    assert_eq!(first.y, second.y);
    assert!(first.height >= 44.0);
    let row = robot
        .find_by_tag("composer-autocomplete")
        .bounds()
        .expect("strip");
    let y = first.y + first.height * 0.5;
    robot.drag(row.x + row.width * 0.9, y, row.x + row.width * 0.1, y);
    robot.wait_for_motion();
    let moved = robot
        .find_by_tag("composer-suggest-1")
        .bounds()
        .expect("scrolled");
    assert!(moved.x < second.x);
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("draft").text,
        "@edit"
    );
}

#[test]
fn selected_messages_copy_link_destinations_in_timeline_order() {
    let mut snap = conversation();
    let mut labeled = sample_msg(101, "Plan");
    labeled.entities.push(TextSpan {
        start: 0,
        end: 4,
        kind: TextStyleKind::Link("https://example.org/plan".into()),
    });
    snap.active_messages = vec![labeled, sample_msg(102, "Tomorrow")];
    let mut robot = render(snap, |_| {});
    for text in ["12:42", "Select", "12:41"] {
        assert!(robot.find_by_text(text).click(), "{text}");
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag("selection-copy").click());
    robot.wait_for_motion();
    let copied = robot
        .shell_mut()
        .app_context()
        .enter(cranpose::clipboard_session::clipboard_read_text);
    assert_eq!(
        copied.as_deref(),
        Some("You: Plan (https://example.org/plan)\n\nYou: Tomorrow")
    );
}
