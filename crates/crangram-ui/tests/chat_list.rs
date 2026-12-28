//! The chat list fills the screen: its rows, the header over them and the row of folders.

#![cfg(feature = "preview")]

mod support;

use crangram_client::{AppSnapshot, ChatId, ConnectionStatus, DialogSummary, FolderTab};
use support::{Robot, conversation, render};

const TITLES: [&str; 9] = [
    "All Chats",
    "Personal",
    "Unread",
    "Travel",
    "Blogs",
    "Vacancies",
    "Science",
    "Music",
    "Work",
];

fn folders(selected: i32) -> AppSnapshot {
    let mut snapshot = conversation();
    snapshot.active_chat = None;
    snapshot.active_folder_id = selected;
    snapshot.folders = TITLES
        .iter()
        .zip(0..)
        .map(|(title, id)| FolderTab {
            id: if id == 0 { 0 } else { id + 1 },
            title: (*title).into(),
            unread_count: 0,
        })
        .collect();
    snapshot
}

fn many_chats() -> AppSnapshot {
    let mut snapshot = folders(0);
    let chat = snapshot.dialogs[0].clone();
    snapshot.dialogs = (1..=30)
        .map(|id| DialogSummary {
            id: ChatId::User(id),
            title: format!("Chat {id}"),
            draft: None,
            ..chat.clone()
        })
        .collect();
    snapshot
}

// A drag stirs the wallpaper for longer than the list moves.
fn settle(robot: &mut Robot) {
    for _ in 0..60 {
        robot.advance_time(16_666_667);
    }
}

fn off_centre(robot: &mut Robot, title: &str) -> f32 {
    let label = robot.find_by_text(title).center().expect("a tab");
    let lens = robot.find_by_tag("tab-lens").bounds().expect("a lens");
    (lens.x + lens.width * 0.5 - label.x).abs()
}

#[test]
fn the_lens_stays_under_its_tab_when_the_row_scrolls() {
    let mut robot = render(folders(4), |_| {});
    robot.wait_for_motion();
    assert!(off_centre(&mut robot, "Travel") < 1.0);
    let row = robot.find_by_text("Travel").center().expect("a tab");
    let before = row.x;
    robot.drag(row.x + 100.0, row.y, row.x, row.y);
    settle(&mut robot);
    let after = robot.find_by_text("Travel").center().expect("a tab").x;
    assert!(
        before - after > 60.0,
        "the row did not scroll: {before} {after}"
    );
    let off = off_centre(&mut robot, "Travel");
    assert!(off < 1.0, "the lens lies {off} dp beside its tab");
}

#[test]
fn the_rows_run_under_the_header_and_to_the_bottom_of_the_screen() {
    let mut robot = render(many_chats(), |_| {});
    robot.wait_for_motion();
    let folders = robot.find_by_text("Travel").bounds().expect("a tab");
    let first = robot.find_by_text("Chat 1").bounds().expect("a chat");
    assert!(
        first.y > folders.y + folders.height,
        "the first row is free"
    );
    robot.drag(240.0, 600.0, 240.0, 500.0);
    settle(&mut robot);
    let rows: Vec<_> = (1..=30)
        .filter_map(|id| robot.find_by_text(&format!("Chat {id}")).bounds())
        .collect();
    assert!(
        rows.iter().any(|row| row.y < folders.y + folders.height),
        "no row passes under the header"
    );
    assert!(
        rows.iter().any(|row| row.y > 740.0),
        "no row reaches the bottom of the screen"
    );
}

#[test]
fn the_name_lies_in_the_middle_of_the_header() {
    for connection in [ConnectionStatus::Connected, ConnectionStatus::Connecting] {
        let mut snapshot = many_chats();
        snapshot.connection = connection;
        let mut robot = render(snapshot, |_| {});
        let name = robot.find_by_tag("dialog-list-title").center();
        let off = name.expect("a name").x - 240.0;
        assert!(off.abs() < 1.0, "the name lies {off} dp beside the middle");
    }
}
