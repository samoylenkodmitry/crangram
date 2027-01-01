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
fn preview_changes_sync_without_another_keystroke() {
    use crangram_client::{DraftPreviewPreference as Preference, client::DraftTarget};

    let mut snapshot = conversation();
    snapshot.dialogs[0].draft = Some("https://example.org/guide".into());
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&changes);
    let mut robot = render(snapshot, move |cmd| {
        if let ClientCommand::SetDraftPreviewPreference { target, preference } = cmd {
            assert_eq!(
                target,
                DraftTarget {
                    chat: CHAT,
                    topic_id: None
                }
            );
            log.borrow_mut().push(preference);
        }
    });
    assert!(robot.find_by_tag("preview-remove").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("preview-restore").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("preview-options").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Above").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Below").click());
    robot.wait_for_motion();
    assert_eq!(
        *changes.borrow(),
        [
            Preference::Disabled,
            Preference::Automatic,
            Preference::MediaAbove,
            Preference::Automatic
        ]
    );
}

#[test]
fn a_cloud_change_to_only_the_preview_updates_the_open_draft_without_echo() {
    use crangram_client::DraftPreviewPreference as Preference;

    let mut snapshot = conversation();
    snapshot.dialogs[0].draft = Some("https://example.org/guide".into());
    snapshot.active_draft_preview = Preference::Disabled;
    let updates = coroflow::MutableStateFlow::new(snapshot.clone());
    let observer = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::SetDraftPreviewPreference { .. }
                | ClientCommand::SaveDraft { .. }
                | ClientCommand::SendTyping { .. }
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snapshot, observer, Some(Rc::clone(&time)));
    time.advance_until_idle();
    robot.wait_for_motion();
    robot.find_by_tag("preview-restore").assert_exists();
    for (preference, caption) in [
        (Preference::MediaAbove, "Preview above"),
        (Preference::Automatic, "Link preview"),
        (Preference::Disabled, "Preview removed"),
    ] {
        let mut next = updates.value();
        next.active_draft_preview = preference;
        updates.set(next);
        time.advance_until_idle();
        robot.wait_for_motion();
        robot.find_by_text(caption).assert_exists();
    }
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
                video: crangram_client::PreviewVideo::Unavailable,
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
    let mut robot = render(snapshot, |cmd| {
        if let ClientCommand::SetDraftPreviewPreference { preference, .. } = cmd {
            assert_eq!(
                preference,
                crangram_client::DraftPreviewPreference::Disabled,
                "an edit cannot restore the draft preview"
            );
        }
    });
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

fn draft_card(content: crangram_client::CardContent) -> crangram_client::ComposerCard {
    crangram_client::ComposerCard {
        target: crangram_client::PreviewTarget::Chat(crangram_client::client::DraftTarget {
            chat: CHAT,
            topic_id: None,
        }),
        url: "https://guide.example".into(),
        content,
    }
}

#[test]
fn live_preview_follows_the_selected_link_and_reuses_the_photo_for_layout_changes() {
    use crangram_client::{CardContent, PageSummary};
    let mut snapshot = conversation();
    snapshot.dialogs[0].draft =
        Some("Private draft https://guide.example https://roadmap.example".into());
    let updates = coroflow::MutableStateFlow::new(snapshot.clone());
    let requests = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&requests);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::PreviewLink { target, url } = cmd {
            assert_eq!(target, draft_card(CardContent::Loading).target);
            sink.borrow_mut().push(url);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snapshot, observer, Some(Rc::clone(&time)));
    robot.shell_mut().set_buffer_size(320, 640);
    robot.wait_for_motion();
    time.advance_until_idle();
    assert_eq!(
        *requests.borrow(),
        [Some("https://guide.example".to_owned())]
    );
    let mut next = updates.value();
    next.composer_card = Some(draft_card(CardContent::Ready(PageSummary {
        site: Some("Docs".into()),
        title: Some("Getting started".into()),
        description: Some("Read the guide".into()),
        thumbnail: Some(
            include_bytes!("../../crangram-client/tests/fixtures/sticker_photo.jpg")
                .to_vec()
                .into(),
        ),
        large_media: true,
    })));
    updates.set(next);
    time.advance_until_idle();
    robot.wait_for_motion();
    robot.find_by_text("Getting started").assert_exists();
    assert!(robot.find_by_tag("preview-options").click());
    robot.wait_for_motion();
    robot.find_by_text("Read the guide").assert_exists();
    let large = robot
        .find_by_tag("preview-photo")
        .bounds()
        .expect("automatic image");
    assert!(robot.find_by_text("Small").click());
    robot.wait_for_motion();
    time.advance_until_idle();
    let small = robot
        .find_by_tag("preview-photo")
        .bounds()
        .expect("small image");
    assert!(small.width < large.width && small.height < large.height);
    assert_eq!(requests.borrow().len(), 1);
    assert!(robot.find_by_tag("preview-url-1").click());
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(requests.borrow().len(), 1);
    assert!(!robot.find_by_tag("preview-photo").exists());
    assert!(!robot.find_by_text("Getting started").exists());
    time.advance_until_idle();
    assert_eq!(
        requests.borrow().last(),
        Some(&Some("https://roadmap.example".to_owned()))
    );
    assert!(robot.find_by_text("Remove").click());
    robot.wait_for_motion();
    time.advance_until_idle();
    assert_eq!(requests.borrow().last(), Some(&None));
    robot.find_by_tag("preview-restore").assert_exists();
}

#[test]
fn disabled_drafts_do_not_request_a_preview_and_failed_lookups_can_retry() {
    use crangram_client::{CardContent, DraftPreviewPreference};
    let mut snapshot = conversation();
    snapshot.dialogs[0].draft = Some("https://guide.example".into());
    snapshot.active_draft_preview = DraftPreviewPreference::Disabled;
    let updates = coroflow::MutableStateFlow::new(snapshot.clone());
    let requests = Rc::new(std::cell::Cell::new(0));
    let sink = Rc::clone(&requests);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::PreviewLink { url: Some(_), .. } = cmd {
            sink.set(sink.get() + 1);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snapshot, observer, Some(Rc::clone(&time)));
    time.advance_until_idle();
    assert_eq!(requests.get(), 0);
    assert!(robot.find_by_tag("preview-restore").click());
    robot.wait_for_motion();
    time.advance_until_idle();
    assert_eq!(requests.get(), 1);
    let mut next = updates.value();
    next.active_draft_preview = DraftPreviewPreference::Automatic;
    next.composer_card = Some(draft_card(CardContent::Unavailable));
    updates.set(next);
    time.advance_until_idle();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("preview-retry").click());
    time.advance_until_idle();
    assert_eq!(requests.get(), 2);
}

#[test]
fn a_fixed_card_retains_position_without_forcing_the_chosen_size() {
    use crangram_client::{CardContent, PageSummary};
    let mut snapshot = conversation();
    snapshot.dialogs[0].draft = Some("https://guide.example".into());
    let updates = coroflow::MutableStateFlow::new(snapshot.clone());
    let sent = Rc::new(RefCell::new(None));
    let sink = Rc::clone(&sent);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::SendText { preview, .. } = cmd {
            *sink.borrow_mut() = Some(preview);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snapshot, observer, Some(Rc::clone(&time)));
    time.advance_until_idle();
    assert!(robot.find_by_tag("preview-options").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Large").click());
    robot.wait_for_motion();
    let mut next = updates.value();
    next.composer_card = Some(draft_card(CardContent::Ready(PageSummary {
        site: None,
        title: Some("Plain text".into()),
        description: None,
        thumbnail: None,
        large_media: false,
    })));
    updates.set(next);
    time.advance_until_idle();
    robot.wait_for_motion();
    robot.find_by_text("Plain text").assert_exists();
    assert!(!robot.find_by_text("Image size").exists());
    assert!(robot.find_by_text("Above").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Done").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    time.advance_until_idle();
    assert!(matches!(
        sent.borrow().as_ref(),
        Some(LinkPreview::Selected {
            layout: PreviewLayout {
                above: true,
                size: PreviewSize::Automatic
            },
            ..
        })
    ));
}

#[test]
fn a_typing_burst_sends_only_the_final_unmasked_url() {
    let requests = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&requests);
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_with_scheduler(
        conversation(),
        move |cmd| {
            if let ClientCommand::PreviewLink { url: Some(url), .. } = cmd {
                sink.borrow_mut().push(url);
            }
        },
        Some(Rc::clone(&time)),
    );
    time.advance_until_idle();
    assert!(robot.find_by_tag("composer").click());
    assert!(robot.shell_mut().on_ime_set_selection(0, DRAFT.len()));
    assert!(
        robot
            .shell_mut()
            .on_paste("||https://hidden.example|| https://guide.example")
    );
    robot.wait_for_motion();
    time.run_current();
    robot.find_by_tag("preview-options").assert_exists();
    assert!(requests.borrow().is_empty());
    assert!(robot.shell_mut().on_paste("/plan"));
    robot.wait_for_motion();
    time.advance_until_idle();
    assert_eq!(*requests.borrow(), ["https://guide.example/plan"]);
}
