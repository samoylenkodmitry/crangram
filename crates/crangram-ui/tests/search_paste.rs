//! A platform paste may carry an attachment independently of the focused text field.

#![cfg(feature = "preview")]

mod support;

use std::{cell::Cell, rc::Rc, sync::Arc};

use coroflow::TestScheduler;
use crangram_client::ClientCommand;
use cranpose::{
    Modifiers,
    prelude::{Key, KeyEvent},
};
use cranpose_services::{
    ClipboardBackend, ClipboardCapabilities, ClipboardData, ClipboardError, IncomingContent,
    clear_platform_clipboard_service, publish_clipboard_paste, set_platform_clipboard_service,
};

struct Clipboard;

impl ClipboardBackend for Clipboard {
    fn capabilities(&self) -> ClipboardCapabilities {
        ClipboardCapabilities::full_sync()
    }

    fn read(&self) -> Result<ClipboardData, ClipboardError> {
        Ok(attachment())
    }
}

fn attachment() -> ClipboardData {
    ClipboardData::from_items(vec![IncomingContent::from_bytes(b"sample".to_vec())])
}

struct Host;

impl Drop for Host {
    fn drop(&mut self) {
        clear_platform_clipboard_service();
    }
}

#[test]
fn search_ignores_pasted_files_and_the_visible_composer_accepts_them_once() {
    set_platform_clipboard_service(Arc::new(Clipboard));
    let _host = Host;
    let time = Rc::new(TestScheduler::new());
    let sent = Rc::new(Cell::new(0));
    let sink = Rc::clone(&sent);
    let mut robot = support::render_with_scheduler(
        support::conversation(),
        move |cmd| {
            if matches!(cmd, ClientCommand::SendAttachment { .. }) {
                sink.set(sink.get() + 1);
            }
        },
        Some(Rc::clone(&time)),
    );
    assert!(robot.find_by_tag("chat-search-btn").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("in-chat-search-input").click());
    assert!(robot.shell_mut().on_paste("sheep"));
    let shortcut = KeyEvent::key_down_with_modifiers(
        Key::V,
        "",
        Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        },
    );
    robot.shell_mut().on_key_event(&shortcut);
    publish_clipboard_paste(attachment());
    robot.wait_for_motion();
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(sent.get(), 0, "search routed a file to the hidden composer");
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("query").text,
        "sheep"
    );
    assert!(robot.find_by_tag("in-chat-search-close").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer").click());
    publish_clipboard_paste(attachment());
    robot.wait_for_motion();
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(sent.get(), 1);
    assert!(robot.shell_mut().on_key_event(&shortcut));
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(sent.get(), 2);
}
