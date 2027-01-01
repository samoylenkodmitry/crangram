//! A giveaway check requires an explicit tap on the source post.
#![cfg(feature = "preview")]
mod support;
use std::{cell::RefCell, rc::Rc};

use crangram_client::{ChatId, ClientCommand, GiveawayStatus, MessageAttachment};
use support::conversation;

#[test]
fn a_giveaway_shows_the_private_result_and_supports_retry_on_a_phone() {
    let mut snap = conversation();
    let chat = ChatId::Channel(51);
    snap.active_chat = Some(chat);
    snap.dialogs[0].id = chat;
    snap.active_messages[0].outgoing = false;
    snap.active_messages[0].text.clear();
    let card = |status| {
        Some(MessageAttachment::Giveaway {
            title: "3 prizes".into(),
            subtitle: "New subscribers only".into(),
            status,
        })
    };
    snap.active_messages[0].attachment = card(GiveawayStatus::Idle);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let calls = Rc::new(RefCell::new(vec![]));
    let sink = Rc::clone(&calls);
    let reviews = Rc::new(RefCell::new(vec![]));
    let review = Rc::clone(&reviews);
    let commands = crangram_ui::PreviewCommands::new(move |cmd| match cmd {
        ClientCommand::CheckGiveaway { chat, source } => sink.borrow_mut().push((chat, source)),
        ClientCommand::ReviewGiveawayGift { chat, source } => {
            review.borrow_mut().push((chat, source))
        }
        _ => {}
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(calls.borrow().is_empty());
    assert!(robot.find_by_tag("giveaway-check-1").click());
    robot.wait_for_motion();
    assert_eq!(*calls.borrow(), [(chat, 1)]);
    snap.active_messages[0].attachment = card(GiveawayStatus::Checking);
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("giveaway-check-1").exists());
    snap.active_messages[0].attachment = card(GiveawayStatus::Unavailable);
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("giveaway-check-1").click());
    robot.wait_for_motion();
    assert_eq!(calls.borrow().len(), 2);
    snap.active_messages[0].attachment = card(GiveawayStatus::Answer("You won 40 Stars.".into()));
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_text("You won 40 Stars.").assert_exists();
    assert!(!robot.find_by_tag("giveaway-gift-1").exists());
    snap.active_messages[0].attachment = card(GiveawayStatus::PremiumWon);
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(reviews.borrow().is_empty());
    assert!(robot.find_by_tag("giveaway-gift-1").click());
    robot.wait_for_motion();
    assert_eq!(*reviews.borrow(), [(chat, 1)]);
    assert_eq!(calls.borrow().len(), 2);
    snap.active_messages[0].forwarded_from = Some("Other source".into());
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("giveaway-gift-1").exists());
    assert!(!robot.find_by_tag("giveaway-check-1").exists());
    assert!(!robot.find_by_tag("giveaway-status-1").exists());
}

#[test]
fn a_private_copy_shows_the_public_summary_without_the_account_answer() {
    let mut snap = conversation();
    let post = &mut snap.active_messages[0];
    post.text.clear();
    post.attachment = Some(MessageAttachment::Giveaway {
        title: "3 winners selected".into(),
        subtitle: "Monthly prizes".into(),
        status: GiveawayStatus::Answer("You won 40 Stars.".into()),
    });
    let mut robot = support::render(snap, |cmd| {
        assert!(!matches!(cmd, ClientCommand::CheckGiveaway { .. }));
    });
    robot.find_by_text("3 winners selected").assert_exists();
    assert!(!robot.find_by_tag("giveaway-status-1").exists());
    assert!(!robot.find_by_tag("giveaway-check-1").exists());
}
