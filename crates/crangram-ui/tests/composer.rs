//! Exercises the chat composer through the same input events used by the app.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    AppSnapshot, AuthStage, ChatId, ChatMessage, ClientCommand, ConnectionStatus, DeliveryState,
    DialogSummary,
};
use crangram_ui::{CrangramPreview, PreviewCommands, PreviewOverlays};
use cranpose::prelude::{ImeAction, Key, KeyEvent};
use cranpose_coroflow::{ProvideViewModelStore, ViewModelStore};
use cranpose_testing::{RobotTestRule, TestRenderer, create_headless_robot_test};

const CHAT: ChatId = ChatId::User(1);
const SENT: &str = "Earlier message";
const DRAFT: &str = "Unsent draft";

fn conversation() -> AppSnapshot {
    AppSnapshot {
        connection: ConnectionStatus::Connected,
        auth: AuthStage::Authorized,
        profile: None,
        folders: vec![],
        active_folder_id: 0,
        dialogs: vec![DialogSummary {
            id: CHAT,
            title: "Chat".into(),
            username: None,
            preview: String::new(),
            time_label: String::new(),
            last_date: 1,
            unread_count: 0,
            pinned: false,
            muted: false,
            online: false,
            activity_label: None,
            is_secret: false,
            secret_status: None,
            pending_secret_request: false,
            draft: Some(DRAFT.into()),
            avatar_color: 0,
            avatar_bytes: None,
            folder_id: 0,
            supports_calls: false,
            access_hash: 0,
            is_channel: false,
            can_post: true,
            verified: false,
            status_subtitle: String::new(),
        }],
        active_chat: Some(CHAT),
        active_messages: vec![ChatMessage {
            id: 1,
            sender_name: "You".into(),
            outgoing: true,
            text: SENT.into(),
            entities: vec![],
            date: 1,
            time_label: "12:00".into(),
            edited: false,
            pinned: false,
            forwarded_from: None,
            reply_to_id: None,
            reply_preview: None,
            delivery: DeliveryState::Sent,
            reactions: vec![],
            attachment: None,
            ttl_seconds: 0,
            ttl_remaining_secs: None,
            is_service: false,
            views: None,
            post_author: None,
        }],
        active_secret_info: None,
        active_call: None,
        contacts: vec![],
        search_results: vec![],
        recording_voice: false,
        recording_secs: 0,
        recording_level: 0.0,
        status_banner: None,
        saved_api_id: None,
        auth_busy: false,
        auth_error: None,
        active_dc_id: 2,
        active_layer: 237,
        history_loading: false,
        has_more_history: false,
        first_unread_id: None,
        contact_search_results: vec![],
        pending_export: None,
        dark_theme_override: None,
        has_more_dialogs: false,
        dialogs_loading: false,
    }
}

type Robot = RobotTestRule<TestRenderer>;

fn conversation_screen(record: impl Fn(ClientCommand) + 'static) -> Robot {
    let store = ViewModelStore::default();
    store.put((), PreviewCommands::new(record));
    let mut robot = create_headless_robot_test(480, 800, move || {
        ProvideViewModelStore(store.clone(), || {
            CrangramPreview(conversation(), PreviewOverlays::default());
        });
    });
    robot.wait_for_motion();
    robot.find_by_text(DRAFT).assert_exists();
    robot
}

fn choose_action(robot: &mut Robot, action: &str) {
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text(action).click());
    robot.wait_for_motion();
}

fn dismiss(action: &str, banner: &str) {
    let mut robot = conversation_screen(|_| {});
    choose_action(&mut robot, action);
    robot.find_by_text(banner).assert_exists();
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    assert!(!robot.find_by_text(banner).exists());
    robot.find_by_text(DRAFT).assert_exists();
}

#[test]
fn cancelling_an_edit_restores_the_draft() {
    dismiss("Edit", "Editing");
}

#[test]
fn dismissing_a_reply_keeps_the_draft() {
    dismiss("Reply", "Replying");
}

#[test]
fn submitting_an_edit_restores_the_draft() {
    let edits = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&edits);
    let mut robot = conversation_screen(move |command| match command {
        ClientCommand::EditMessage {
            chat: CHAT,
            message_id: 1,
            text,
        } => sink.borrow_mut().push(text),
        ClientCommand::SendText { .. } => panic!("an edit must never send a new message"),
        _ => {}
    });
    choose_action(&mut robot, "Edit");
    robot.find_by_text("Editing").assert_exists();
    assert!(!robot.find_by_text(DRAFT).exists());
    assert!(robot.find_by_tag("composer").click());
    assert_eq!(
        robot.shell_mut().ime_editor_state().expect("focus").text,
        SENT
    );
    assert!(robot.shell_mut().on_ime_set_selection(0, SENT.len()));
    assert!(robot.shell_mut().on_paste("corrected"));
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert_eq!(edits.borrow().as_slice(), ["corrected"]);
    assert!(!robot.find_by_text("Editing").exists());
    robot.find_by_text(DRAFT).assert_exists();
}

#[test]
fn leaving_the_pane_during_an_edit_only_saves_the_original_draft() {
    let saved = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&saved);
    let mut robot = conversation_screen(move |command| {
        if let ClientCommand::SaveDraft { chat: CHAT, text } = command {
            sink.borrow_mut().push(text);
        }
    });
    choose_action(&mut robot, "Edit");
    robot.find_by_text("Editing").assert_exists();
    saved.borrow_mut().clear();
    robot.set_viewport(1000, 800);
    robot.wait_for_motion();
    assert_eq!(saved.borrow().as_slice(), [DRAFT]);
}
