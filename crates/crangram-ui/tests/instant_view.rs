//! Headless UI tests for the Telegram Instant View reader (`B09`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    ClientCommand, InstantViewBlock, InstantViewLink, InstantViewLinkTarget, InstantViewNavEntry,
    InstantViewPage, InstantViewRelatedArticle, InstantViewState, InstantViewText,
    MessageAttachment, PreviewLayout, PreviewSize,
};
use scroll::scroll_to;
use support::{conversation, render};

fn sample_instant_view_page() -> InstantViewPage {
    InstantViewPage {
        page_id: 701,
        url: "https://example.org/article".into(),
        display_url: "example.org/article".into(),
        site_name: Some("Example Blog".into()),
        title: Some("Instant View Architecture".into()),
        author: Some("Alice".into()),
        views: Some(321),
        hash: 1,
        partial: false,
        rtl: false,
        blocks: vec![
            InstantViewBlock::Kicker(InstantViewText {
                plain: "ENGINEERING".into(),
                ..Default::default()
            }),
            InstantViewBlock::Title(InstantViewText {
                plain: "Instant View Architecture".into(),
                ..Default::default()
            }),
            InstantViewBlock::Paragraph(InstantViewText {
                plain: "Jump down for details.".into(),
                links: vec![InstantViewLink {
                    label: "Deep Dive".into(),
                    target: InstantViewLinkTarget::Anchor("deep".into()),
                }],
                anchors: vec![],
            }),
            InstantViewBlock::Details {
                title: InstantViewText {
                    plain: "Expand methodology".into(),
                    ..Default::default()
                },
                open_default: false,
                blocks: vec![InstantViewBlock::Paragraph(InstantViewText {
                    plain: "Hidden disclosure body".into(),
                    ..Default::default()
                })],
            },
            InstantViewBlock::RelatedArticles {
                title: InstantViewText {
                    plain: "Related".into(),
                    ..Default::default()
                },
                articles: vec![InstantViewRelatedArticle {
                    url: "https://example.org/follow-up".into(),
                    webpage_id: 702,
                    title: Some("Follow-up Article".into()),
                    description: Some("Second part".into()),
                    author: Some("Bob".into()),
                    published_date: None,
                    preview_bytes: None,
                }],
            },
            InstantViewBlock::Unsupported,
        ],
    }
}

#[test]
fn webpage_card_opens_instant_view_and_reader_handles_details_anchors_related_and_back() {
    // 1. Link preview card with has_instant_view renders Instant View button and dispatches OpenInstantView.
    {
        let mut snap = conversation();
        snap.active_messages[0].attachment = Some(MessageAttachment::WebPage {
            page_id: 701,
            layout: PreviewLayout {
                above: false,
                size: PreviewSize::Automatic,
            },
            url: "https://example.org/article".into(),
            site_name: Some("Example Blog".into()),
            title: Some("Instant View Architecture".into()),
            description: Some("Fast native reader".into()),
            photo_bytes: None,
            video: crangram_client::PreviewVideo::Unavailable,
            has_instant_view: true,
        });
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

        let open_tag = format!("instant-view-open-{}", conversation().active_messages[0].id);
        assert!(robot.find_by_tag(&open_tag).click());
        robot.wait_for_motion();
        assert!(commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::OpenInstantView {
                url,
                page_id: Some(701),
                anchor: None,
            } if url == "https://example.org/article"
        )));
    }

    // 2. Open Instant View dialog toggles Details, jumps anchors, opens related articles, and navigates back.
    let mut snap = conversation();
    snap.instant_view = InstantViewState {
        page: Some(sample_instant_view_page()),
        history: vec![InstantViewNavEntry {
            url: "https://example.org/previous".into(),
            page_id: Some(700),
            title: Some("Previous".into()),
            anchor: None,
        }],
        loading_url: None,
        requested_url: Some("https://example.org/article".into()),
        active_anchor: None,
        error: None,
    };
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("instant-view-dialog").assert_exists();
    robot
        .find_by_tag("instant-view-open-browser")
        .assert_exists();
    robot
        .find_by_text("Instant View Architecture")
        .assert_exists();

    // Collapsed Details hides body until clicked.
    assert!(!robot.find_by_text("Hidden disclosure body").exists());
    assert!(robot.find_by_tag("instant-view-details-3").click());
    robot.wait_for_motion();
    robot.find_by_text("Hidden disclosure body").assert_exists();

    // Clicking anchor chip dispatches InstantViewJumpAnchor.
    assert!(robot.find_by_tag("instant-view-anchor-link-deep").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::InstantViewJumpAnchor { anchor } if anchor == "deep"
    )));

    // Scroll to related article and unsupported fallback, then tap related article.
    let dialog = robot
        .find_by_tag("instant-view-dialog")
        .bounds()
        .expect("instant view dialog");
    scroll_to(
        &mut robot,
        "instant-view-related-0",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("instant-view-related-0").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenInstantView {
            url,
            page_id: Some(702),
            anchor: None,
        } if url == "https://example.org/follow-up"
    )));

    scroll_to(
        &mut robot,
        "instant-view-unsupported",
        dialog.y + dialog.height - 16.0,
    );
    robot
        .find_by_tag("instant-view-unsupported")
        .assert_exists();

    // Back button in header dispatches InstantViewBack.
    assert!(robot.find_by_tag("instant-view-back").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::InstantViewBack))
    );
}

#[test]
fn instant_view_error_state_shows_browser_fallback_and_back_navigation() {
    let mut snap = conversation();
    snap.instant_view = InstantViewState {
        page: None,
        history: vec![InstantViewNavEntry {
            url: "https://example.org/previous".into(),
            page_id: Some(700),
            title: Some("Previous".into()),
            anchor: None,
        }],
        loading_url: None,
        requested_url: Some("https://example.org/no-iv".into()),
        active_anchor: Some("a-long-article-section-with-a-title-that-wraps-across-lines".into()),
        error: Some("Instant View is not available for this page.".into()),
    };
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_tag("instant-view-error").assert_exists();
    assert!(!robot.find_by_tag("instant-view-back").exists());
    assert!(!robot.find_by_tag("instant-view-open-browser").exists());
    for tag in [
        "instant-view-clear-anchor",
        "instant-view-error-back",
        "instant-view-error-retry",
        "instant-view-error-browser",
    ] {
        let button = robot.find_by_tag(tag).bounds().expect("visible action");
        assert!(
            button.x >= 0.0 && button.x + button.width <= 320.0,
            "{tag}: {button:?}"
        );
        assert!(
            button.y >= 0.0 && button.y + button.height <= 568.0,
            "{tag}: {button:?}"
        );
    }
    assert!(robot.find_by_tag("instant-view-error-retry").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("instant-view-error-browser")
        .assert_exists();
    assert!(
        matches!(commands.borrow().last(), Some(ClientCommand::RetryInstantView { url }) if url == "https://example.org/no-iv")
    );
    assert!(robot.find_by_tag("instant-view-error-back").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::InstantViewBack))
    );
}
