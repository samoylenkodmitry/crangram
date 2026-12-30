//! The chat list fills the screen: its rows, the header over them and the row of folders.

#![cfg(feature = "preview")]

#[path = "support/header_blur.rs"]
mod header_blur;
#[path = "support/search.rs"]
mod search;
mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    AppSnapshot, ChatId, ClientCommand, ConnectionStatus, DialogSummary, FolderPage, FolderTab,
};
use crangram_ui::PreviewCommands;
use cranpose::{LayoutBox, execute_draw_commands};
use cranpose_ui_graphics::{Brush, Color, DrawPrimitive, Size};
use search::open_search;
use support::{Robot, conversation, render, render_commands};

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
    settle(&mut robot);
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
fn large_text_keeps_the_centered_name_clear_of_the_search_button() {
    for connection in [ConnectionStatus::Connected, ConnectionStatus::Connecting] {
        let mut snapshot = many_chats();
        snapshot.connection = connection;
        snapshot.appearance_prefs.text_scale_percent = 130;
        let mut robot = render(snapshot, |_| {});
        robot.set_viewport(320, 568);
        robot.wait_for_motion();
        let name = robot
            .find_by_tag("dialog-list-title")
            .bounds()
            .expect("name");
        let search = robot
            .find_by_tag("open-search-btn")
            .bounds()
            .expect("search");
        assert!(
            name.x >= search.x + search.width,
            "title {name:?} overlaps search {search:?}"
        );
        assert!((name.x + name.width * 0.5 - 160.0).abs() < 1.0);
        assert!(robot.find_by_tag("open-search-btn").click());
        robot.wait_for_motion();
        robot.find_by_tag("close-search-btn").assert_exists();
    }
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

// The colours of the strips over the page, from the edge of the screen to where each strip ends.
fn fades(node: &LayoutBox, found: &mut Vec<(f32, Vec<Color>)>) {
    let size = Size::new(node.rect.width, node.rect.height);
    let slices = node.node_data.modifier_slices();
    for primitive in execute_draw_commands(slices.draw_commands(), size) {
        if let DrawPrimitive::Rect {
            brush: Brush::LinearGradient { colors, .. },
            ..
        } = primitive
            && size.width >= 480.0
        {
            found.push((node.rect.y, colors.to_vec()));
        }
    }
    for child in &node.children {
        fades(child, found);
    }
}

#[test]
fn the_rows_fade_into_the_page_under_the_title_and_the_composer() {
    let pages = [
        (true, Color::from_rgb_u8(0x02, 0x0E, 0x22)),
        (false, Color::from_rgb_u8(0xD2, 0xE7, 0xF7)),
    ];
    for (dark, page) in pages {
        for (mut snapshot, strips_expected) in [(many_chats(), 1), (conversation(), 2)] {
            snapshot.dark_theme_override = Some(dark);
            let mut robot = render(snapshot, |_| {});
            let mut strips = Vec::new();
            robot.shell_mut().with_layout_tree(|tree| {
                fades(tree.expect("a laid out screen").root(), &mut strips);
            });
            assert_eq!(strips.len(), strips_expected, "a strip per covered edge");
            assert_eq!(strips[0].0, 0.0, "the first one starts at the top");
            for (_, colors) in strips {
                let (edge, end) = (colors[0], colors[colors.len() - 1]);
                assert_eq!(edge.with_alpha(1.0), page, "the colour of the page");
                assert!(edge.a() > 0.8, "the page hides the rows at the edge");
                assert_eq!(end.a(), 0.0, "the strip ends without a line");
            }
        }
    }
}

fn chat_like(chat: &DialogSummary, id: i64, title: String) -> DialogSummary {
    DialogSummary {
        id: ChatId::User(id),
        title,
        draft: None,
        ..chat.clone()
    }
}

// Every folder beside the first one holds 40 chats with its number.
fn full_folders() -> AppSnapshot {
    let mut snapshot = many_chats();
    let chat = snapshot.dialogs[0].clone();
    snapshot.folder_pages = snapshot.folders[1..]
        .iter()
        .map(|tab| FolderPage {
            folder_id: tab.id,
            dialogs: (1..=40)
                .map(|n| {
                    let id = i64::from(tab.id) * 100 + n;
                    chat_like(&chat, id, format!("Row {n} of {}", tab.id))
                })
                .collect(),
        })
        .collect();
    snapshot
}

// The client as the pane sees it: a chosen folder becomes active and a chosen chat opens.
fn act(snapshot: &mut AppSnapshot, command: &ClientCommand) {
    match command {
        ClientCommand::OpenChat(chat) => snapshot.active_chat = *chat,
        ClientCommand::SelectFolder(id) => {
            let page = snapshot
                .folder_pages
                .iter()
                .position(|page| page.folder_id == *id);
            if let Some(page) = page {
                let page = snapshot.folder_pages.remove(page);
                snapshot.folder_pages.push(FolderPage {
                    folder_id: snapshot.active_folder_id,
                    dialogs: snapshot.dialogs.clone().into(),
                });
                snapshot.active_folder_id = *id;
                snapshot.dialogs = page.dialogs.to_vec();
            }
        }
        _ => {}
    }
}

// The second value holds the chosen folders.
fn live(snapshot: AppSnapshot) -> (Robot, Rc<RefCell<Vec<i32>>>) {
    let updates = MutableStateFlow::new(snapshot.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let (sink, client) = (Rc::clone(&sent), updates.clone());
    let commands = PreviewCommands::new(move |command| {
        let mut snapshot = client.value();
        act(&mut snapshot, &command);
        client.set(snapshot);
        if let ClientCommand::SelectFolder(id) = command {
            sink.borrow_mut().push(id);
        }
    })
    .with_snapshots(updates.as_state_flow());
    (render_commands(snapshot, commands, None), sent)
}

fn on_screen(robot: &mut Robot, title: &str) -> bool {
    let place = robot.find_by_text(title).bounds();
    place.is_some_and(|row| row.x >= 0.0 && row.x < 480.0 && row.y > 0.0 && row.y < 800.0)
}

fn lens_middle(robot: &mut Robot) -> f32 {
    let lens = robot.find_by_tag("tab-lens").bounds().expect("a lens");
    lens.x + lens.width * 0.5
}

fn press_and_move(robot: &mut Robot, from: f32, to: f32) {
    robot.mouse_move(from, 500.0);
    robot.mouse_down();
    for step in 1..=10_u8 {
        let x = from + (to - from) * f32::from(step) / 10.0;
        robot.mouse_move(x, 500.0);
        robot.advance_time(16_666_667);
    }
}

#[test]
fn a_swipe_turns_to_the_next_folder_and_back() {
    let (mut robot, chosen) = live(full_folders());
    let before = lens_middle(&mut robot);
    let next = robot.find_by_text("Personal").center().expect("a tab").x;

    press_and_move(&mut robot, 400.0, 200.0);
    let under_way = lens_middle(&mut robot);
    assert!(
        under_way > before + 10.0 && under_way < next - 10.0,
        "the lens follows the finger: {before} {under_way} {next}"
    );
    assert!(chosen.borrow().is_empty(), "the finger has not chosen yet");
    press_and_move(&mut robot, 200.0, 60.0);
    robot.mouse_up();
    robot.wait_for_motion();
    settle(&mut robot);
    assert_eq!(*chosen.borrow(), [2]);
    assert!(on_screen(&mut robot, "Row 1 of 2"));
    assert!(!on_screen(&mut robot, "Chat 1"));
    assert!(off_centre(&mut robot, "Personal") < 1.0);

    robot.drag(60.0, 500.0, 420.0, 500.0);
    settle(&mut robot);
    assert_eq!(*chosen.borrow(), [2, 0]);
    assert!(on_screen(&mut robot, "Chat 1"));
}

#[test]
fn the_last_selected_folder_stays_visible_when_its_title_and_badge_grow() {
    let snapshot = folders(9);
    let updates = MutableStateFlow::new(snapshot.clone());
    let commands = PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = render_commands(snapshot, commands, None);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_text("Work").assert_exists();

    let mut next = updates.value();
    let last = next.folders.last_mut().expect("last folder");
    last.title = "Research updates".into();
    last.unread_count = 23;
    updates.set(next);
    robot.wait_for_motion();
    robot.find_by_text("Research updates").assert_exists();
    let tab = robot
        .find_by_tag("folder-tab-9")
        .bounds()
        .expect("last folder");
    assert!(tab.x >= 0.0 && tab.x + tab.width <= 320.0, "folder {tab:?}");
}

#[test]
fn the_last_selected_folder_stays_visible_after_resizing_with_large_text() {
    let mut snapshot = folders(9);
    snapshot.appearance_prefs.text_scale_percent = 130;
    let last = snapshot.folders.last_mut().expect("last folder");
    last.title = "Research updates".into();
    last.unread_count = 23;
    let mut robot = render(snapshot, |_| {});
    for (width, height) in [(320, 568), (568, 320), (320, 568)] {
        robot.set_viewport(width, height);
        robot.wait_for_motion();
        let tab = robot
            .find_by_tag("folder-tab-9")
            .bounds()
            .expect("last folder");
        let title = robot
            .find_by_text("Research updates")
            .bounds()
            .expect("selected title");
        assert!(
            tab.x >= 0.0 && tab.x + tab.width <= width as f32,
            "folder {tab:?} at {width}"
        );
        assert!(
            title.x >= tab.x && title.x + title.width <= tab.x + tab.width,
            "title {title:?} in {tab:?}"
        );
        assert!(robot.find_by_text("Research updates").click());
    }
}

#[test]
fn a_tapped_tab_brings_its_folder_near_or_far() {
    let (mut robot, _) = live(full_folders());
    for (title, id) in [("Personal", 2), ("Vacancies", 6), ("Unread", 3)] {
        assert!(robot.find_by_text(title).click(), "the tab {title}");
        robot.wait_for_motion();
        settle(&mut robot);
        assert!(on_screen(&mut robot, &format!("Row 1 of {id}")), "{title}");
        let off = off_centre(&mut robot, title);
        assert!(off < 1.0, "the lens lies {off} dp beside {title}");
    }
}

// A row in the middle of the screen and its place. The name of a row with one digit is a part of
// other names.
fn middle_row(robot: &mut Robot, name: impl Fn(i32) -> String) -> (String, f32) {
    (10..=40)
        .find_map(|n| {
            let row = robot.find_by_text(&name(n)).bounds()?;
            (300.0..500.0).contains(&row.y).then(|| (name(n), row.y))
        })
        .expect("a row in the middle of the screen")
}

#[test]
fn every_folder_comes_back_to_its_place_after_a_chat() {
    let (mut robot, _) = live(full_folders());
    robot.drag(240.0, 700.0, 240.0, 500.0);
    // A fling takes longer than a turn of the page.
    (0..4).for_each(|_| settle(&mut robot));
    let (all, all_y) = middle_row(&mut robot, |n| format!("Chat {n}"));
    robot.drag(420.0, 500.0, 60.0, 500.0);
    settle(&mut robot);
    robot.drag(240.0, 700.0, 240.0, 450.0);
    (0..4).for_each(|_| settle(&mut robot));
    let (row, row_y) = middle_row(&mut robot, |n| format!("Row {n} of 2"));
    assert!(!on_screen(&mut robot, "Row 1 of 2"), "the list is scrolled");

    assert!(robot.find_by_text(&row).click());
    robot.wait_for_motion();
    settle(&mut robot);
    assert!(!on_screen(&mut robot, "Row 15 of 2"), "the chat is open");
    assert!(robot.find_by_tag("chat-back").click());
    robot.wait_for_motion();
    settle(&mut robot);
    let back = robot.find_by_text(&row).bounds();
    assert_eq!(back.expect("the same chat").y, row_y);

    robot.drag(60.0, 500.0, 420.0, 500.0);
    settle(&mut robot);
    let back = robot.find_by_text(&all).bounds();
    assert_eq!(back.expect("the same chat").y, all_y);
}

#[test]
fn the_search_is_a_round_button_until_it_is_asked_for() {
    let mut robot = render(many_chats(), |_| {});
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("dialog-search-input").exists());
    let button = robot.find_by_tag("open-search-btn").bounds();
    let button = button.expect("the search button");
    assert_eq!(button.width, button.height, "the button is round");

    open_search(&mut robot);
    let field = robot.find_by_tag("dialog-search-input").bounds();
    let field = field.expect("the field");
    assert!(field.width > 380.0, "the field is as wide as the header");
    let close = robot.find_by_tag("close-search-btn").bounds();
    let close = close.expect("the close button");
    assert!(
        close.x >= field.x + field.width,
        "the close button stands after the field"
    );
    assert!(!robot.find_by_tag("dialog-list-title").exists());
    assert!(robot.shell_mut().on_paste("Chat 7"), "the field has focus");
    robot.wait_for_motion();
    assert!(!on_screen(&mut robot, "Chat 1"));

    assert!(robot.find_by_tag("close-search-btn").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("dialog-search-input").exists());
    robot.find_by_tag("open-search-btn").assert_exists();
    assert!(on_screen(&mut robot, "Chat 1"), "all the chats are back");
}

#[test]
fn scrolling_chats_stay_blurred_behind_the_folder_tabs() {
    for insets in header_blur::insets() {
        let mut robot =
            support::render_with_insets(many_chats(), PreviewCommands::default(), None, insets);
        robot.set_viewport(320, 640);
        robot.wait_for_motion();
        let from = robot.find_by_text("Chat 6").center().expect("sixth row");
        let to = robot.find_by_text("Chat 1").center().expect("first row");
        robot.drag(from.x, from.y, to.x, to.y);
        header_blur::check_header(&mut robot, "tab-lens", insets.top);
    }
}

#[test]
fn a_long_press_opens_chat_actions_without_entering_the_chat() {
    for (count, mark) in [(0, false), (0, true), (2, false), (2, true)] {
        let mut snap = folders(0);
        snap.dialogs[0].unread_count = count;
        snap.dialogs[0].unread_mark = mark;
        let commands = Rc::new(RefCell::new(Vec::new()));
        let captured = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| captured.borrow_mut().push(cmd));
        robot.set_viewport(320, 640);
        robot.wait_for_motion();
        assert_eq!(
            robot.find_by_tag("dialog-unread-mark").exists(),
            mark && count == 0
        );
        robot
            .shell_mut()
            .set_pointer_source(cranpose::prelude::PointerSource::Touch);
        assert!(robot.find_by_text("Chat").long_press());
        robot.wait_for_motion();
        let menu = robot
            .find_by_tag("row-action-menu")
            .bounds()
            .expect("row menu");
        assert!(
            menu.x > 0.0 && menu.x + menu.width < 320.0,
            "menu fits inside the narrow screen: {menu:?}"
        );
        let read = count > 0 || mark;
        let action = if read {
            "Mark as read"
        } else {
            "Mark as unread"
        };
        assert!(robot.find_by_text(action).click(), "{action}");
        robot.wait_for_motion();
        assert!(!robot.find_by_text(action).exists());
        let recorded = commands.borrow();
        assert!(
            !recorded
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::OpenChat(Some(_))))
        );
        let updates: Vec<_> = recorded
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::MarkDialogRead(support::CHAT) => Some(true),
                ClientCommand::MarkDialogUnread(support::CHAT) => Some(false),
                _ => None,
            })
            .collect();
        assert_eq!(updates, [read]);
    }
}
