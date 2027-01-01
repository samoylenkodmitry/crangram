//! Forwarding through message actions, multi-destination selection, comments,
//! author/caption options, album preservation, and confirmation.

#![cfg(feature = "preview")]

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

mod support;

use crangram_client::{
    AppSnapshot, ChatId, ClientCommand, DeliveryState, MessageAttachment, PollOptionView,
};
use support::{CHAT, DRAFT, Robot, conversation, render};

const DESTINATION: ChatId = ChatId::Group(72);
const SECOND_DEST: ChatId = ChatId::User(88);

fn chats() -> AppSnapshot {
    let mut snapshot = conversation();
    for (id, name, can_post) in [
        (ChatId::Secret(4), "Secret", true),
        (ChatId::Channel(23), "Announcements", false),
        (DESTINATION, "Project group", true),
        (SECOND_DEST, "Alice", true),
    ] {
        let mut dialog = snapshot.dialogs[0].clone();
        dialog.id = id;
        dialog.title = name.into();
        dialog.is_secret = id.is_secret();
        dialog.can_post = can_post;
        snapshot.dialogs.push(dialog);
    }
    snapshot
}

fn tap(robot: &mut Robot, text: &str) {
    assert!(robot.find_by_text(text).click(), "Could not tap {text}");
    robot.wait_for_motion();
}

fn picker(record: impl Fn(ClientCommand) + 'static) -> Robot {
    let mut robot = render(chats(), record);
    tap(&mut robot, "12:00");
    tap(&mut robot, "Forward");
    robot.find_by_text("Forward message").assert_exists();
    robot
}

#[test]
fn forward_requires_confirmation_and_preserves_the_source_draft() {
    let count = Rc::new(Cell::new(0));
    let sink = Rc::clone(&count);
    let mut robot = picker(move |command| match command {
        ClientCommand::ForwardMessage {
            source,
            message_id,
            destination,
        } => {
            assert_eq!((source, message_id, destination), (CHAT, 1, DESTINATION));
            sink.set(sink.get() + 1);
        }
        ClientCommand::SendText { .. } => panic!("unexpected text message"),
        _ => {}
    });
    assert!(!robot.find_by_text("Secret").exists());
    assert!(!robot.find_by_text("Announcements").exists());
    assert!(!robot.find_by_tag("confirm-forward").exists());
    tap(&mut robot, "Project group");
    robot
        .find_by_text("Forward to Project group?")
        .assert_exists();
    assert_eq!(count.get(), 0);
    assert!(robot.find_by_tag("confirm-forward").click());
    robot.wait_for_motion();
    assert_eq!(count.get(), 1);
    assert!(!robot.find_by_text("Forward message").exists());
    robot.find_by_text(DRAFT).assert_exists();
}

#[test]
fn multi_destination_selection_persists_across_search_and_cancel_sends_nothing() {
    let mut robot = picker(|command| {
        assert!(!matches!(
            command,
            ClientCommand::ForwardMessage { .. }
                | ClientCommand::ForwardMessages { .. }
                | ClientCommand::ForwardBatch(_)
        ));
    });
    tap(&mut robot, "Project group");
    assert!(robot.find_by_tag("forward-search").click());
    assert!(robot.shell_mut().on_paste("MISSING"));
    robot.wait_for_motion();
    robot
        .find_by_text("No matching chats in this folder")
        .assert_exists();
    // Previously chosen recipient stays selected as a removable chip across searches.
    robot.find_by_tag("forward-chip-0").assert_exists();
    assert!(robot.find_by_tag("forward-chip-0").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("confirm-forward").exists());
    tap(&mut robot, "Cancel");
    robot.find_by_text(DRAFT).assert_exists();
}

#[test]
fn forward_batch_dispatches_comment_options_and_album_expansion_on_narrow_screen() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = chats();
    snap.active_messages[0].id = 10;
    snap.active_messages[0].grouped_id = Some(555);
    snap.active_messages[0].attachment = Some(MessageAttachment::Photo {
        bytes: None,
        width: 320,
        height: 240,
        caption: "Sunset".into(),
        still: crangram_client::PhotoStill::Preview,
        spoiler: false,
    });
    let mut second_photo = snap.active_messages[0].clone();
    second_photo.id = 11;
    second_photo.text = String::new();
    second_photo.time_label = "12:00".into();
    second_photo.attachment = Some(MessageAttachment::Photo {
        bytes: None,
        width: 320,
        height: 240,
        caption: String::new(),
        still: crangram_client::PhotoStill::Preview,
        spoiler: false,
    });
    snap.active_messages.push(second_photo);

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();

    tap(&mut robot, "12:00");
    tap(&mut robot, "Forward");
    robot.find_by_tag("forward-album-badge").assert_exists();

    tap(&mut robot, "Project group");
    tap(&mut robot, "Alice");
    robot.find_by_text("Forward to 2 chats?").assert_exists();

    // Toggling Hide captions automatically enables Hide sender names.
    assert!(robot.find_by_tag("forward-hide-captions").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("forward-comment-input").click());
    assert!(robot.shell_mut().on_paste("From our trip"));
    robot.wait_for_motion();

    assert!(robot.find_by_tag("confirm-forward").click());
    robot.wait_for_motion();

    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ForwardBatch(batch)
                if batch.source == CHAT
                    && batch.message_ids == [10, 11]
                    && batch.destinations == [DESTINATION, SECOND_DEST]
                    && batch.comment == "From our trip"
                    && batch.options.drop_author
                    && batch.options.drop_media_captions
                    && batch.options.preserve_albums
        )),
        "expected ForwardBatch with album+comment+options, got: {:?}",
        commands.borrow()
    );
}

#[test]
fn poll_forward_hides_author_and_caption_toggles() {
    let mut snap = chats();
    snap.active_messages[0].attachment = Some(MessageAttachment::Poll {
        poll_id: 99,
        question: "Vote?".into(),
        question_entities: Vec::new(),
        options: vec![PollOptionView {
            text: "Yes".into(),
            entities: Vec::new(),
            option: b"0".to_vec(),
            voters: None,
            chosen: false,
            correct: false,
            media: None,
        }],
        total_voters: 0,
        closed: false,
        public_voters: false,
        quiz: false,
        multiple_choice: false,
        revoting_disabled: false,
        hide_results_until_close: false,
        open_answers: false,
        creator: false,
        poll_hash: 0,
        solution: None,
        solution_entities: Vec::new(),
        attached_media: None,
        solution_media: None,
    });
    let mut robot = render(snap, |_| {});
    tap(&mut robot, "12:00");
    tap(&mut robot, "Forward");
    assert!(!robot.find_by_tag("forward-hide-author").exists());
    assert!(!robot.find_by_tag("forward-hide-captions").exists());
}

#[test]
fn protected_and_pending_messages_have_no_forward_action() {
    for state in [
        DeliveryState::Read,
        DeliveryState::Pending,
        DeliveryState::Failed,
    ] {
        let mut snapshot = conversation();
        let message = &mut snapshot.active_messages[0];
        message.protected = matches!(state, DeliveryState::Read);
        message.delivery = state;
        let mut robot = render(snapshot, |_| {});
        tap(&mut robot, "12:00");
        robot.find_by_text("Reply").assert_exists();
        assert!(!robot.find_by_text("Forward").exists());
    }
}

#[test]
fn secret_messages_and_local_ids_cannot_be_forwarded() {
    let mut snapshot = conversation();
    let msg = &mut snapshot.active_messages[0];
    assert_eq!(msg.forward_id(ChatId::Secret(9)), None);
    msg.is_service = true;
    assert_eq!(msg.forward_id(CHAT), None);
    msg.is_service = false;
    for id in [-1, 0, i64::from(i32::MAX) + 1] {
        msg.id = id;
        assert_eq!(msg.forward_id(CHAT), None);
    }
}

#[test]
fn forwarding_cost_names_paid_and_free_recipients_before_confirmation() {
    use crangram_client::{ForwardDestination, ForwardPayment};
    let mut snap = chats();
    snap.forward_payment = Some(std::sync::Arc::new(ForwardPayment {
        source: "Family".into(),
        message_count: 3,
        comment: String::new(),
        id: 57,
        total: std::num::NonZeroU64::new(33).expect("fee"),
        recipients: vec![
            ForwardDestination {
                chat: ChatId::User(88),
                name: "Alice".into(),
                unit: std::num::NonZeroU64::new(11),
            },
            ForwardDestination {
                chat: ChatId::User(89),
                name: "Bob".into(),
                unit: None,
            },
        ],
    }));
    for (button, approved) in [("paid-text-cancel", false), ("paid-text-confirm", true)] {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&sent);
        let mut robot = render(snap.clone(), move |cmd| sink.borrow_mut().push(cmd));
        robot.set_viewport(320, 568);
        robot.wait_for_motion();
        robot
            .find_by_text("Send to 2 chats for 33 Stars?")
            .assert_exists();
        robot
            .find_by_text("3 messages from Family\n\nAlice · 11 Stars per message\nBob · Free")
            .assert_exists();
        assert!(
            !sent
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::ConfirmForwardPayment(_)))
        );
        assert!(robot.find_by_tag(button).click());
        robot.wait_for_motion();
        assert_eq!(
            sent.borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::ConfirmForwardPayment(57))),
            approved
        );
        assert_ne!(
            sent.borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::CancelForwardPayment(57))),
            approved
        );
    }
}
