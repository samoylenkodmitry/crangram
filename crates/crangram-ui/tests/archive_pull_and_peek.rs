//! Headless UI tests for pull-down hidden archive reveal (`README.md:197`) and scrollable
//! read-only chat peek preview without marking read (`README.md:198`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    AppSnapshot, ChatId, ChatMessage, ChatPeekState, ClientCommand, DeliveryState, DialogSummary,
    FolderTab, TextSpan, TextStyleKind,
};
use cranpose::prelude::PointerSource;
use support::{CHAT, conversation, render};

fn archive_snapshot() -> AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.active_folder_id = 0;
    snap.folders = vec![
        FolderTab {
            id: 0,
            title: "All Chats".into(),
            unread_count: 2,
        },
        FolderTab {
            id: 1,
            title: "Archived".into(),
            unread_count: 4,
        },
    ];
    let base = snap.dialogs[0].clone();
    snap.dialogs = (1..=10)
        .map(|id| DialogSummary {
            id: ChatId::User(id),
            title: format!("Chat {id}"),
            unread_count: if id == 1 { 3 } else { 0 },
            draft: None,
            ..base.clone()
        })
        .collect();
    snap
}

fn sample_messages(count: i64) -> Vec<ChatMessage> {
    (1..=count)
        .map(|id| ChatMessage {
            id,
            sender_id: Some(CHAT),
            sender_name: "Alice".into(),
            outgoing: id % 3 == 0,
            text: format!("Preview line {id}"),
            entities: vec![],
            date: 100 + id as i32,
            time_label: "12:00".into(),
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
            protected: false,
            comments: None,
            fact_check: None,
        })
        .collect()
}

#[test]
fn pull_down_reveals_hidden_archive_banner_and_deeper_pull_opens_archive() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(archive_snapshot(), move |cmd| sink.borrow_mut().push(cmd));

    // Archive banner starts visible; hiding it tucks it above All Chats.
    robot.find_by_tag("archived-chats-banner").assert_exists();
    assert!(robot.find_by_tag("archived-chats-hide-btn").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("archived-chats-banner").exists());

    // Pulling down at the top of All Chats reveals the hidden archive banner via NestedScroll.
    let first_row = robot.find_by_text("Chat 1").center().expect("first row");
    robot.drag(first_row.x, first_row.y, first_row.x, first_row.y + 120.0);
    robot.wait_for_motion();
    robot.find_by_tag("archived-chats-banner").assert_exists();

    // Pulling further down past the open threshold while visible opens the Archive folder.
    let anchor = robot
        .find_by_tag("archived-chats-banner")
        .center()
        .expect("archive banner");
    robot.drag(anchor.x, anchor.y, anchor.x, anchor.y + 180.0);
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SelectFolder(1))),
        "first_row={first_row:?} anchor={anchor:?} banner_bounds={:?} pull_indicator_exists={} cmds={:?}",
        robot.find_by_tag("archived-chats-banner").bounds(),
        robot.find_by_tag("archive-pull-indicator").exists(),
        *commands.borrow()
    );
}

#[test]
fn chat_peek_opens_from_avatar_and_menu_and_scrolls_without_marking_read() {
    // 1. Long-pressing a chat avatar dispatches PeekChat without OpenChat or MarkRead.
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(archive_snapshot(), move |cmd| sink.borrow_mut().push(cmd));
    robot.shell_mut().set_pointer_source(PointerSource::Touch);
    assert!(
        robot
            .find_by_tag(&format!("dialog-avatar-{}", CHAT.stable_key()))
            .long_press()
    );
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::PeekChat(Some(CHAT))))
    );
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenChat(Some(_))
            | ClientCommand::MarkRead { .. }
            | ClientCommand::MarkDialogRead(_)
    )));

    // 2. Long-pressing the chat row opens actions and choosing "Preview chat" dispatches PeekChat.
    commands.borrow_mut().clear();
    assert!(robot.find_by_text("Chat 1").long_press());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("dialog-action-preview").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::PeekChat(Some(CHAT))))
    );
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenChat(Some(_))
            | ClientCommand::MarkRead { .. }
            | ClientCommand::MarkDialogRead(_)
    )));
    drop(robot);

    // 3. Rendered ChatPeekDialog masks text spoilers, scrolls, and dismisses without marking read.
    let mut peek_snap = archive_snapshot();
    let mut messages = sample_messages(18);
    let spoiler_text = "Visible secret ending here";
    let spoiler_start = "Visible ".len();
    let spoiler_end = spoiler_start + "secret ending".len();
    messages[0].text = spoiler_text.into();
    messages[0].entities = vec![TextSpan {
        start: spoiler_start,
        end: spoiler_end,
        kind: TextStyleKind::Spoiler,
    }];
    peek_snap.chat_peek = Some(ChatPeekState {
        chat: CHAT,
        messages,
        loading: false,
        error: None,
    });
    let peek_cmds = Rc::new(RefCell::new(Vec::new()));
    let peek_sink = Rc::clone(&peek_cmds);
    let mut peek_robot = render(peek_snap, move |cmd| peek_sink.borrow_mut().push(cmd));
    peek_robot.find_by_tag("chat-peek-modal").assert_exists();
    peek_robot.find_by_text("Preview line 2").assert_exists();
    peek_robot
        .find_by_text("Visible •••••• •••••• here")
        .assert_exists();
    assert!(!peek_robot.find_by_text("secret ending").exists());

    let list_bounds = peek_robot
        .find_by_tag("chat-peek-messages")
        .bounds()
        .expect("peek messages");
    peek_robot.drag(
        list_bounds.x + list_bounds.width * 0.5,
        list_bounds.y + list_bounds.height - 20.0,
        list_bounds.x + list_bounds.width * 0.5,
        list_bounds.y + 20.0,
    );
    peek_robot.wait_for_motion();
    assert!(!peek_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenChat(Some(_))
            | ClientCommand::MarkRead { .. }
            | ClientCommand::MarkDialogRead(_)
    )));

    assert!(peek_robot.find_by_tag("chat-peek-close").click());
    peek_robot.wait_for_motion();
    assert!(
        peek_cmds
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::PeekChat(None)))
    );
    assert!(!peek_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::MarkRead { .. } | ClientCommand::MarkDialogRead(_)
    )));
}
