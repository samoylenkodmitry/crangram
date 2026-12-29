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
    robot.shell_mut().set_buffer_size(320, 640);
    robot.wait_for_motion();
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

#[test]
fn removal_and_restore_apply_to_one_draft_and_never_delete_the_link() {
    const URL: &str = "https://guide.example/plan";
    let mut snapshot = conversation();
    snapshot.dialogs[0].draft = Some(URL.into());
    let previews = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&previews);
    let mut robot = render(snapshot, move |cmd| {
        if let ClientCommand::SendText { text, preview, .. } = cmd {
            assert_eq!(text, URL);
            sink.borrow_mut().push(preview);
        }
    });
    assert!(robot.find_by_tag("preview-remove").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("preview-restore").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("preview-remove").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("preview-options").exists());
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_paste(URL));
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert_eq!(
        &*previews.borrow(),
        &[LinkPreview::Hidden, LinkPreview::Automatic]
    );
}

#[test]
fn received_cards_follow_message_placement() {
    for above in [false, true] {
        let mut snapshot = conversation();
        snapshot.active_messages[0].attachment =
            Some(crangram_client::MessageAttachment::WebPage {
                url: "https://guide.example/plan".into(),
                page_id: 7,
                layout: PreviewLayout {
                    above,
                    size: PreviewSize::Automatic,
                },
                site_name: None,
                title: Some("Preview title".into()),
                description: None,
                photo_bytes: None,
                has_instant_view: false,
            });
        let mut robot = render(snapshot, |_| {});
        let body = robot.find_by_text(support::SENT).center().expect("body");
        let title = robot.find_by_text("Preview title").center().expect("card");
        assert_eq!(title.y < body.y, above);
    }
}

#[test]
fn canceling_an_edit_restores_the_independent_preview_choice() {
    use cranpose::prelude::{Key, KeyEvent};
    let mut snapshot = conversation();
    snapshot.dialogs[0].draft = Some("https://draft.example".into());
    snapshot.active_messages[0].text = "https://post.example".into();
    let mut robot = render(snapshot, |_| {});
    assert!(robot.find_by_tag("preview-remove").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Edit").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("preview-restore").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("preview-remove").exists());
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    robot.find_by_tag("preview-restore").assert_exists();
    robot.find_by_text("https://draft.example").assert_exists();
}
