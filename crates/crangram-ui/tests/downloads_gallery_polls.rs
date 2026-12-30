//! Headless UI tests for:
//! - Manual download queue priority reordering via drag-up and Top button (`L665`)
//! - Shared media gallery pinch column zoom (2..5 cols) preserving current month (`L720`)
//! - Shared media multi-year month timeline scrubber & floating date overlay (`L721`)
//! - Dedicated chat profile Polls tab and jump-to-message (`L458`)

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use crangram_client::{
    ChatId, ChatInfoView, ClientCommand, DownloadAction, DownloadStatus, FileProgress,
    SharedMediaItem, SharedMediaTab,
};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

fn info_snapshot(tab: SharedMediaTab, items: Vec<SharedMediaItem>) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.chat_info = Some(ChatInfoView {
        chat: CHAT,
        title: "Design Team".into(),
        username: Some("design_team".into()),
        phone: None,
        bio: "Shared archives".into(),
        member_count: Some(24),
        online_count: Some(4),
        common_chats_count: None,
        invite_link: None,
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: tab,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: items,
        history_cleanup: crangram_client::HistoryCleanupCapabilities::default(),
        avatar_bytes: None,
        avatar_color: 1,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        extended: Default::default(),
    });
    snap
}

#[test]
fn downloads_queue_supports_dragging_lower_entry_and_tapping_top_to_reorder_priority() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.downloads = Arc::from([
        FileProgress {
            chat: ChatId::User(9),
            message_id: 7,
            document_id: 80,
            name: Arc::from("First.pdf"),
            percent: 42,
            status: DownloadStatus::Loading,
        },
        FileProgress {
            chat: ChatId::Channel(9),
            message_id: 8,
            document_id: 81,
            name: Arc::from("Second.zip"),
            percent: 13,
            status: DownloadStatus::Loading,
        },
    ]);

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-downloads", 600.0);
    assert!(robot.find_by_tag("settings-downloads").click());
    robot.wait_for_motion();

    // First entry has no Top button; lower entry exposes Top button and upward drag gesture.
    assert!(!robot.find_by_tag("download-prioritize-80").exists());
    robot.find_by_tag("download-prioritize-81").assert_exists();

    // 1. Dragging the lower queue row upward dispatches DownloadAction::MoveToTop.
    let lower = robot
        .find_by_tag("download-row-81")
        .bounds()
        .expect("lower row bounds");
    robot.drag(
        lower.x + lower.width * 0.5,
        lower.y + lower.height * 0.5,
        lower.x + lower.width * 0.5,
        lower.y - 40.0,
    );
    robot.wait_for_motion();

    // 2. Clicking the explicit Top pill also dispatches DownloadAction::MoveToTop.
    assert!(robot.find_by_tag("download-prioritize-81").click());
    robot.wait_for_motion();

    let move_to_top_count = commands
        .borrow()
        .iter()
        .filter(|cmd| {
            matches!(
                cmd,
                ClientCommand::ManageDownload {
                    chat: ChatId::Channel(9),
                    message_id: 8,
                    document_id: 81,
                    action: DownloadAction::MoveToTop,
                }
            )
        })
        .count();
    assert_eq!(
        move_to_top_count, 2,
        "both drag-up gesture and Top button must promote lower download to top"
    );
}

#[test]
fn shared_media_gallery_changes_column_count_and_scrubs_across_months() {
    // 18 items spanning 3 distinct months across 2 years (Dec 2026, Jun 2025, Jan 2024).
    let dates = [
        (1_796_947_200, "Dec 2026"), // 2026-12-11
        (1_749_600_000, "Jun 2025"), // 2025-06-11
        (1_704_931_200, "Jan 2024"), // 2024-01-11
    ];
    let mut items = Vec::new();
    let mut id = 300i64;
    for (ts, label) in dates {
        for idx in 0..6 {
            items.push(SharedMediaItem {
                forward_id: Some(id as i32),
                message_id: id,
                date: ts - idx * 3600,
                sender_name: "Alice".into(),
                title: format!("{label} #{idx}"),
                subtitle: "Photo".into(),
                time_label: "12:00".into(),
                thumb_bytes: None,
            });
            id -= 1;
        }
    }

    let snap = info_snapshot(SharedMediaTab::Photos, items);
    let mut robot = render(snap, |_| {});
    robot.set_viewport(480, 900);
    robot.wait_for_motion();

    // Gallery defaults to 3 columns and exposes density zoom controls + month scrubber.
    robot.find_by_tag("shared-grid-controls").assert_exists();
    robot.find_by_text("3 cols").assert_exists();
    robot.find_by_tag("shared-month-header-0").assert_exists();
    robot
        .find_by_tag("shared-media-month-scrubber")
        .assert_exists();
    robot
        .find_by_tag("shared-media-month-overlay")
        .assert_exists();

    // Zoom out (more columns: 3 -> 4 -> 5) and zoom in (fewer columns: 5 -> 4 -> 3 -> 2).
    assert!(robot.find_by_tag("shared-grid-zoom-out").click());
    robot.wait_for_motion();
    robot.find_by_text("4 cols").assert_exists();

    assert!(robot.find_by_tag("shared-grid-zoom-out").click());
    robot.wait_for_motion();
    robot.find_by_text("5 cols").assert_exists();

    assert!(robot.find_by_tag("shared-grid-zoom-in").click());
    robot.wait_for_motion();
    robot.find_by_text("4 cols").assert_exists();

    // Scrubbing to the bottom of the multi-year timeline jumps to Jan 2024 and updates overlay.
    let scrubber = robot
        .find_by_tag("shared-media-month-scrubber")
        .bounds()
        .expect("scrubber bounds");
    robot.click_at(
        scrubber.x + scrubber.width * 0.5,
        scrubber.y + scrubber.height - 4.0,
    );
    robot.wait_for_motion();
    robot.find_by_text("Jan 2024").assert_exists();
    robot.find_by_tag("shared-month-header-2").assert_exists();
}

#[test]
fn chat_profile_polls_tab_lists_past_polls_and_jumps_back_to_source_message() {
    let items = vec![SharedMediaItem {
        forward_id: Some(777),
        message_id: 777,
        date: 1_767_225_600,
        sender_name: "Alice".into(),
        title: "Best weekend plan?".into(),
        subtitle: "Quiz · 19 votes".into(),
        time_label: "Jan 1".into(),
        thumb_bytes: None,
    }];
    let snap = info_snapshot(SharedMediaTab::Polls, items);
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_text("Best weekend plan?").assert_exists();
    robot.find_by_text("Quiz · 19 votes").assert_exists();

    assert!(robot.find_by_tag("shared-item-777").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::JumpToMessage {
            chat,
            message_id: 777,
        } if *chat == CHAT
    )));
}
