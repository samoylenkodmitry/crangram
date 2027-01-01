//! Headless UI tests for chat list media mini-thumbnails (`README.md:196`) and configurable
//! per-row swipe quick actions (`README.md:199`) coexisting with folder swipes.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{ChatId, ClientCommand, FolderTab, SharedBytes};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

fn tiny_png() -> SharedBytes {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer
        .write_image_data(&[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
        ])
        .expect("png data");
    drop(writer);
    SharedBytes::from(out)
}

#[test]
fn chat_row_shows_media_preview_thumbnail_and_dispatches_default_swipe_actions() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.folders = vec![FolderTab {
        id: 0,
        title: "All Chats".into(),
        unread_count: 1,
    }];
    snap.dialogs[0].draft = None;
    snap.dialogs[0].preview = "Photo".into();
    snap.dialogs[0].unread_count = 2;
    snap.dialogs[0].preview_thumb_bytes = Some(tiny_png());

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.wait_for_motion();

    // 1. Inline media preview thumbnail renders beside the chat preview text.
    let thumb_tag = format!("dialog-preview-thumb-{}", CHAT.stable_key());
    robot.find_by_tag(&thumb_tag).assert_exists();
    robot.find_by_text("Photo").assert_exists();

    // 2. Swiping right on the chat row pulls the menu out and leaves the chat alone.
    let row = robot
        .find_by_tag(&format!("dialog-swipe-{}", CHAT.stable_key()))
        .bounds()
        .expect("chat row bounds");
    let mid_y = row.y + row.height * 0.5;
    robot.drag(row.x + 24.0, mid_y, row.x + row.width * 0.65, mid_y);
    robot.wait_for_motion();
    robot.find_by_tag("side-drawer").assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::MarkDialogRead(_))),
        "the menu swipe sent {:?}",
        commands.borrow()
    );
    assert!(robot.find_by_tag("side-drawer-close").click());
    robot.wait_for_motion();

    // 3. Swiping left on the chat row triggers default Archive action (ToggleArchiveChat).
    commands.borrow_mut().clear();
    robot.drag(
        row.x + row.width - 24.0,
        mid_y,
        row.x + row.width * 0.30,
        mid_y,
    );
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| {
            matches!(
                cmd,
                ClientCommand::ArchiveDialog {
                    chat,
                    archived: true
                } if *chat == CHAT
            )
        }),
        "swiping left must dispatch ArchiveDialog, got: {:?}",
        commands.borrow()
    );
}

#[test]
fn configuring_chat_row_swipe_actions_in_appearance_updates_gesture_behavior() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.folders = vec![FolderTab {
        id: 0,
        title: "All Chats".into(),
        unread_count: 0,
    }];
    snap.dialogs[0].draft = None;
    snap.dialogs[0].preview = "Hello".into();

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.wait_for_motion();

    // Open Settings -> Appearance & Accessibility and switch left-swipe to Mute and right-swipe to Pin.
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-appearance-prefs", 600.0);
    assert!(robot.find_by_tag("settings-appearance-prefs").click());
    robot.wait_for_motion();
    robot.find_by_tag("appearance-prefs-dialog").assert_exists();
    let dialog = robot
        .find_by_tag("appearance-prefs-dialog")
        .bounds()
        .expect("dialog bounds");
    let limit = dialog.y + dialog.height - 16.0;
    scroll_to(&mut robot, "chat-swipe-right-pin", limit);
    robot
        .find_by_tag("chat-swipe-settings-section")
        .assert_exists();

    assert!(robot.find_by_tag("chat-swipe-right-pin").click());
    scroll_to(&mut robot, "chat-swipe-left-mute", limit);
    assert!(robot.find_by_tag("chat-swipe-left-mute").click());
    robot.wait_for_motion();

    assert!(
        robot
            .shell_mut()
            .on_key_event(&cranpose::KeyEvent::key_down(
                cranpose::prelude::Key::Escape,
                "Escape"
            ))
    );
    robot.wait_for_motion();
    assert!(
        robot
            .shell_mut()
            .on_key_event(&cranpose::KeyEvent::key_down(
                cranpose::prelude::Key::Escape,
                "Escape"
            ))
    );
    robot.wait_for_motion();

    let row = robot
        .find_by_tag(&format!("dialog-swipe-{}", CHAT.stable_key()))
        .bounds()
        .expect("chat row bounds");
    let mid_y = row.y + row.height * 0.5;
    commands.borrow_mut().clear();

    robot.drag(row.x + 24.0, mid_y, row.x + row.width * 0.65, mid_y);
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| {
            matches!(
                cmd,
                ClientCommand::PinDialog { chat, pinned: true } if *chat == CHAT
            )
        }),
        "configured right-swipe Pin must dispatch PinDialog, got: {:?}",
        commands.borrow()
    );

    commands.borrow_mut().clear();
    robot.drag(
        row.x + row.width - 24.0,
        mid_y,
        row.x + row.width * 0.30,
        mid_y,
    );
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| {
            matches!(
                cmd,
                ClientCommand::MuteDialog { chat, muted: true } if *chat == CHAT
            )
        }),
        "configured left-swipe Mute must dispatch MuteDialog, got: {:?}",
        commands.borrow()
    );
}

#[test]
fn the_first_of_many_folders_swipes_right_for_the_menu_and_left_for_the_next_folder() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.folders = vec![
        FolderTab {
            id: 0,
            title: "All Chats".into(),
            unread_count: 0,
        },
        FolderTab {
            id: 2,
            title: "Work".into(),
            unread_count: 0,
        },
    ];
    snap.dialogs[0].id = ChatId::User(42);
    snap.dialogs[0].draft = None;
    snap.dialogs[0].preview = "Unread toggle check".into();

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.wait_for_motion();

    let photo = robot
        .find_by_tag(&format!("dialog-avatar-{}", ChatId::User(42).stable_key()))
        .bounds()
        .expect("the photo of the row");
    let mid_y = photo.y + photo.height * 0.5;
    let far = robot.viewport_size().0 as f32 * 0.65;

    // On folder 0 with a next folder, swiping right still pulls the menu out.
    robot.drag(24.0, mid_y, far, mid_y);
    robot.wait_for_motion();
    robot.find_by_tag("side-drawer").assert_exists();
    assert!(robot.find_by_tag("side-drawer-close").click());
    robot.wait_for_motion();

    // Swiping left on folder 0 yields to the HorizontalPager and switches to folder 2 instead of archiving!
    commands.borrow_mut().clear();
    robot.drag(far, mid_y, 24.0, mid_y);
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ArchiveDialog { .. })),
        "left swipe toward next folder must not trigger row ArchiveDialog: {:?}",
        commands.borrow()
    );
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SelectFolder(2))),
        "left swipe on folder 0 must yield to HorizontalPager and select folder 2: {:?}",
        commands.borrow()
    );
}
