//! Verify the narrow composer via the same Cranpose controls as typing and sending.

#![cfg(feature = "preview")]

mod support;
use std::{cell::RefCell, rc::Rc};

use crangram_client::{ClientCommand, LinkPreview, PreviewLayout, PreviewSize};
use cranpose::prelude::ImeAction;
use support::{CHAT, DRAFT, conversation, render};

#[test]
fn the_composer_offers_a_choice_between_labeled_links_and_plain_urls() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_ime_set_selection(0, DRAFT.len()));
    assert!(
        robot
            .shell_mut()
            .on_paste("🦀 [Guide](https://guide.example) and https://roadmap.example.")
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("preview-options").click());
    robot.wait_for_motion();
    robot.find_by_text("https://guide.example").assert_exists();
    robot.find_by_text("Small").assert_exists();
    robot.find_by_tag("preview-menu").assert_exists();
    assert!(robot.find_by_tag("preview-url-1").click());
    robot.wait_for_motion();
    robot.find_by_tag("preview-menu").assert_exists();
    robot.wait_for_motion();
    robot.find_by_text("Small").assert_exists();
    assert!(robot.find_by_text("Small").click());
    robot.wait_for_motion();
    robot.find_by_text("Above").assert_exists();
    assert!(robot.find_by_text("Above").click());
    robot.wait_for_motion();
    robot.find_by_text("Done").assert_exists();
    assert!(robot.find_by_text("Done").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendText { chat: CHAT, preview:LinkPreview::Selected{url,layout:PreviewLayout{above:true,size:PreviewSize::Small}},text,.. } if url=="https://roadmap.example" && text=="🦀 Guide and https://roadmap.example."))
    );
}
