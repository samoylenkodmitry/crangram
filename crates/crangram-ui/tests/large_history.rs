//! Large history navigation through the same StateFlow as live conversation updates.
#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{AppSnapshot, ClientCommand};
use crangram_ui::PreviewCommands;
use support::{CHAT, DRAFT, conversation, render, render_commands};

const COUNT: i64 = 10_000;

fn history() -> AppSnapshot {
    let mut page = conversation();
    let sample = page.active_messages.pop().expect("chat message");
    page.active_messages = (1..=COUNT)
        .map(|id| crangram_client::ChatMessage {
            id,
            text: format!("History item {id}."),
            outgoing: id % 2 == 0,
            ..sample.clone()
        })
        .collect();
    page
}

#[test]
fn following_a_distant_reply_can_return_to_the_newest_message() {
    let mut page = history();
    let reply = page.active_messages.last_mut().expect("latest message");
    reply.reply_to_id = Some(1);
    reply.reply_preview = Some("Original post".into());
    let mut robot = render(page, |_| {});
    assert!(robot.find_by_text("Original post").click());
    robot.wait_for_motion();
    robot.find_by_text("History item 1.").assert_exists();
    assert!(robot.find_by_tag("scroll-to-newest").click());
    robot.wait_for_motion();
    robot.find_by_text("Original post").assert_exists();
    robot.find_by_text(DRAFT).assert_exists();
}

#[test]
fn distant_history_jumps_keep_the_message_identity_and_the_active_draft() {
    let mut page = history();
    let snapshots = MutableStateFlow::new(page.clone());
    let jumps = Rc::new(RefCell::new(Vec::new()));
    let observed = Rc::clone(&jumps);
    let commands = PreviewCommands::new(move |command| {
        if let ClientCommand::AcknowledgeJump { chat, message_id } = command {
            observed.borrow_mut().push((chat, message_id));
        }
    })
    .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(page.clone(), commands, None);
    robot.find_by_text(DRAFT).assert_exists();
    let targets = [COUNT / 2, 1, COUNT];
    for target in targets {
        page.jump_target_message_id = Some(target);
        snapshots.set(page.clone());
        robot.wait_for_motion();
        robot
            .find_by_text(&format!("History item {target}."))
            .assert_exists();
        robot.find_by_text(DRAFT).assert_exists();
        let distant = if target == 1 { COUNT } else { 1 };
        assert!(
            !robot
                .find_by_text(&format!("History item {distant}."))
                .exists()
        );
    }
    assert_eq!(jumps.borrow().as_slice(), targets.map(|id| (CHAT, id)));
}
