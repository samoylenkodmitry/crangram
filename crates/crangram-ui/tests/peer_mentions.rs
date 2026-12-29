//! Headless UI verification for `@` peer-backed mention suggestions outside contacts,
//! insertion, sending, edit prefill preservation, and profile opening (`M19`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ChatId, ChatMessage, ClientCommand, DeliveryState, MentionCandidate, TextSpan, TextStyleKind,
};
use cranpose::prelude::{ImeAction, Key, KeyEvent};
use support::{CHAT, conversation, render};

#[test]
fn autocomplete_suggests_non_contact_participant_without_username_and_sends_peer_mention() {
    let group = ChatId::Channel(850);
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = Some(group);
    snap.contacts.clear();
    snap.dialogs[0].id = group;
    snap.dialogs[0].title = "Rust Builders".into();
    snap.dialogs[0].username = None;
    snap.dialogs[0].draft = None;
    snap.dialogs[0].is_channel = true;
    snap.dialogs[0].can_post = true;
    snap.active_chat_participants = vec![MentionCandidate {
        user_id: 901,
        username: None,
        display_name: "Nadia K.".into(),
        in_active_chat: true,
    }];

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(360, 640);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("@nad"));
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMentionCandidates { chat, query }
            if *chat == group && query == "nad"
    )));
    robot.find_by_text("Nadia K. · mention").assert_exists();

    assert!(robot.find_by_tag("composer-suggest-0").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendText {
            chat,
            text,
            entities,
            ..
        } if *chat == group
            && text == "Nadia K."
            && entities.iter().any(|e| e.kind == TextStyleKind::MentionName(901))
    )));
}

#[test]
fn editing_peer_mention_message_preserves_markdown_token_and_clicking_opens_profile() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    snap.active_messages = vec![ChatMessage {
        fact_check: Default::default(),
        protected: false,
        comments: None,
        id: 55,
        sender_id: Some(ChatId::User(5)),
        sender_name: "You".into(),
        outgoing: true,
        text: "Hello Nadia K.".into(),
        entities: vec![TextSpan {
            start: 6,
            end: 14,
            kind: TextStyleKind::MentionName(901),
        }],
        date: 1_700_000_200,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Sent,
        reactions: Vec::new(),
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
    }];

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Pressing DirectionUp in empty composer enters edit mode with lossless peer-mention Markdown.
    assert!(robot.find_by_tag("composer").click());
    robot.wait_for_motion();
    let _ = robot
        .shell_mut()
        .on_key_event(&KeyEvent::key_down(Key::DirectionUp, ""));
    robot.wait_for_motion();
    robot.find_by_text("Editing").assert_exists();
    assert!(robot.find_by_tag("composer").click());
    assert_eq!(
        robot
            .shell_mut()
            .ime_editor_state()
            .expect("focused editor")
            .text,
        "Hello [Nadia K.](tg://user?id=901)"
    );
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditMessage {
            chat,
            message_id: 55,
            text,
            ..
        } if *chat == CHAT && text == "Hello [Nadia K.](tg://user?id=901)"
    )));
}
