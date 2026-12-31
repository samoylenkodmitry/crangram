//! Channel offers require a scroll past the final post. Bot banners appear above history.
use std::{cell::RefCell, rc::Rc, sync::Arc};

use crangram_client::{
    AppSnapshot, ChatId, ClientCommand, SponsoredAction as Action, SponsoredCard, SponsoredKey,
};

use super::support::{CHAT, SENT, conversation, render};
const CHANNEL: ChatId = ChatId::Channel(500);

fn offer(chat: ChatId, can_report: bool) -> AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = Some(chat);
    snap.dialogs[0].id = chat;
    snap.dialogs[0].is_channel = chat == CHANNEL;
    snap.sponsored = Some(Arc::new(SponsoredCard {
        key: SponsoredKey {
            chat,
            random_id: Arc::from([7, 2]),
        },
        recommended: !can_report,
        can_report,
        title: "Open day".into(),
        text: "Saturday at the studio".into(),
        entities: vec![],
        url: "https://example.org/visit".into(),
        button: "See details".into(),
        sponsor: Some("Local artists".into()),
        additional: Some("Admission is free".into()),
        avatar: None,
        preview: None,
    }));
    snap
}

#[test]
fn bot_disclosure_shows_both_fields_and_only_reports_on_request() {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let collected = Rc::clone(&actions);
    let mut robot = render(offer(CHAT, true), move |cmd| {
        if let ClientCommand::Sponsored(key, action) = cmd {
            assert_eq!(key.chat, CHAT);
            collected.borrow_mut().push(action);
        }
    });
    robot.set_viewport(320, 568);
    robot.shell_mut().set_font_scale(1.3);
    robot.wait_for_motion();
    robot.find_by_text("Ad").assert_exists();
    let banner = robot
        .find_by_tag("sponsored-card")
        .bounds()
        .expect("bot banner");
    let message = robot.find_by_text(SENT).bounds().expect("latest message");
    assert!(
        banner.y + banner.height <= message.y,
        "{banner:?} overlaps {message:?}"
    );
    assert!(!robot.find_by_text("Local artists").exists());
    assert!(robot.find_by_tag("sponsored-info").click());
    robot.wait_for_motion();
    robot.find_by_text("Local artists").assert_exists();
    robot.find_by_text("Admission is free").assert_exists();
    assert!(robot.find_by_tag("sponsored-info-close").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Local artists").exists());
    assert!(robot.find_by_tag("sponsored-report").click());
    robot.wait_for_motion();
    assert_eq!(&*actions.borrow(), &[Action::Viewed, Action::Report]);
}

#[test]
fn channel_offer_follows_the_last_post_and_external_urls_require_a_choice() {
    let mut snap = offer(CHANNEL, false);
    let first = snap.active_messages[0].clone();
    snap.active_messages = (1..=25)
        .map(|id| crangram_client::ChatMessage {
            id,
            text: format!("Post {id}"),
            outgoing: false,
            ..first.clone()
        })
        .collect();
    let actions = Rc::new(RefCell::new(Vec::new()));
    let collected = Rc::clone(&actions);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::Sponsored(key, action) = cmd {
            assert_eq!(key.chat, CHANNEL);
            collected.borrow_mut().push(action);
        }
    });
    let end = robot.find_by_text("Post 25").center().expect("last post");
    assert!(!robot.find_by_tag("sponsored-card").exists());
    assert!(actions.borrow().is_empty());
    // Mouse drags on selectable text select the words. Scroll in the timeline gutter.
    let x = (end.x + robot.viewport_size().0 as f32) / 2.;
    robot.drag(x, end.y, x, end.y / 2.);
    robot.wait_for_motion();
    robot.find_by_text("Recommended").assert_exists();
    assert!(!robot.find_by_tag("sponsored-report").exists());
    assert_eq!(&*actions.borrow(), &[Action::Viewed]);
    assert!(robot.find_by_tag("sponsored-open").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Open in System Default Browser")
        .assert_exists();
    assert_eq!(
        &*actions.borrow(),
        &[
            Action::Viewed,
            Action::Open(crangram_client::SponsoredTarget::Link)
        ]
    );
}

#[test]
fn cards_from_another_conversation_stay_off_screen() {
    let mut snap = offer(CHAT, true);
    Arc::make_mut(snap.sponsored.as_mut().expect("card"))
        .key
        .chat = CHANNEL;
    let mut robot = render(snap, |cmd| {
        assert!(!matches!(cmd, ClientCommand::Sponsored(..)));
    });
    assert!(!robot.find_by_tag("sponsored-card").exists());
}

#[test]
fn bot_link_uses_the_telegram_router_and_a_malformed_target_records_no_click() {
    for link in ["https://t.me/cran_demo/18", "file:///untrusted"] {
        let mut snap = offer(CHAT, false);
        Arc::make_mut(snap.sponsored.as_mut().expect("card")).url = link.to_owned();
        let actions = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&actions);
        let mut robot = render(snap, move |cmd| match cmd {
            ClientCommand::Sponsored(_, Action::Open(target)) => {
                assert_eq!(target, crangram_client::SponsoredTarget::Link);
                sink.borrow_mut().push("click".to_owned());
            }
            ClientCommand::OpenTelegramLink(link) => sink.borrow_mut().push(link),
            _ => {}
        });
        assert!(robot.find_by_text("Open day").click());
        robot.wait_for_motion();
        if link.starts_with("https:") {
            assert_eq!(actions.borrow().as_slice(), ["click", link]);
        } else {
            assert!(actions.borrow().is_empty());
        }
    }
}
