//! Headless UI tests for the whole-chat live translation bar (`README.md:963`) and native
//! incoming OS share-target picker (`README.md:989`).

#![cfg(feature = "preview")]

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Mutex, MutexGuard},
};

mod support;

use crangram_client::{
    ChatAutoTranslateMode, ChatId, ChatMessage, ClientCommand, DeliveryState,
    PeerTranslationAction, TranslationPreferences,
};
use cranpose_services::{IncomingContent, clear_incoming_content, publish_incoming_content};
use support::{CHAT, conversation, render};

static INCOMING_LOCK: Mutex<()> = Mutex::new(());

struct IncomingGuard {
    _lock: MutexGuard<'static, ()>,
}

impl IncomingGuard {
    fn acquire() -> Self {
        let lock = INCOMING_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_incoming_content();
        Self { _lock: lock }
    }
}

impl Drop for IncomingGuard {
    fn drop(&mut self) {
        clear_incoming_content();
    }
}

fn foreign_msg(id: i64, text: &str) -> ChatMessage {
    ChatMessage {
        id,
        sender_id: Some(CHAT),
        sender_name: "Alice".into(),
        outgoing: false,
        text: text.into(),
        entities: vec![],
        date: 100 + id as i32,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: vec![],
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        protected: false,
        comments: None,
        fact_check: None,
    }
}

#[test]
fn chat_translation_bar_toggles_whole_chat_translation_and_peer_disable() {
    let _guard = IncomingGuard::acquire();

    let mut snap = conversation();
    snap.active_messages = vec![
        foreign_msg(1, "Привет, как дела?"),
        foreign_msg(2, "Доброе утро!"),
    ];
    snap.transcribe_translate.preferences = TranslationPreferences {
        target_lang: "en".into(),
        excluded_langs: vec!["en".into()],
        show_translate_button: true,
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("chat-translate-bar").assert_exists();
    assert!(robot.find_by_tag("chat-translate-toggle-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetChatAutoTranslate {
            chat: CHAT,
            mode: ChatAutoTranslateMode::Enabled,
        }
    )));

    assert!(robot.find_by_tag("chat-translate-disable-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::TogglePeerTranslations {
            chat: CHAT,
            action: PeerTranslationAction::Disable,
        }
    )));
    drop(robot);

    // When whole-chat auto-translate is already active, the bar shows "Show original" and
    // triggers a batch translate request for untranslated messages plus disabling on toggle.
    let mut active_snap = conversation();
    active_snap.active_messages = vec![
        foreign_msg(1, "Привет, как дела?"),
        foreign_msg(2, "Доброе утро!"),
    ];
    active_snap.transcribe_translate.active_chat_auto_translate = true;
    active_snap.transcribe_translate.preferences = TranslationPreferences {
        target_lang: "en".into(),
        excluded_langs: vec!["en".into()],
        show_translate_button: true,
    };

    let active_cmds = Rc::new(RefCell::new(Vec::new()));
    let active_sink = Rc::clone(&active_cmds);
    let mut active_robot = render(active_snap, move |cmd| active_sink.borrow_mut().push(cmd));
    active_robot.wait_for_motion();

    active_robot
        .find_by_tag("chat-translate-bar")
        .assert_exists();
    active_robot.find_by_text("Show original").assert_exists();
    assert!(active_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::TranslateChatMessages {
            chat: CHAT,
            message_ids,
            ..
        } if message_ids.contains(&1) && message_ids.contains(&2)
    )));
    assert!(
        active_robot
            .find_by_tag("chat-translate-toggle-btn")
            .click()
    );
    active_robot.wait_for_motion();
    assert!(active_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetChatAutoTranslate {
            chat: CHAT,
            mode: ChatAutoTranslateMode::Disabled,
        }
    )));
    drop(active_robot);

    // Disabled peer translations hide the bar completely.
    let mut disabled_snap = conversation();
    disabled_snap.active_messages = vec![foreign_msg(1, "Привет, как дела?")];
    disabled_snap
        .transcribe_translate
        .active_chat_translations_disabled = true;
    let mut disabled_robot = render(disabled_snap, |_| {});
    assert!(!disabled_robot.find_by_tag("chat-translate-bar").exists());
}

#[test]
fn incoming_share_content_opens_picker_filters_and_dispatches_to_chosen_chat() {
    let _guard = IncomingGuard::acquire();

    let mut snap = conversation();
    let bob = ChatId::User(202);
    let mut bob_dialog = snap.dialogs[0].clone();
    bob_dialog.id = bob;
    bob_dialog.title = "Bob Builder".into();
    bob_dialog.username = Some("bob_builder".into());
    snap.dialogs.push(bob_dialog);

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // 1. Plain-text share opens the destination picker, filters by query, and sends text.
    publish_incoming_content(
        IncomingContent::from_bytes(b"https://cranpose.dev/docs".to_vec())
            .with_mime_type("text/plain")
            .with_name("share.txt"),
    );
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-dialog").assert_exists();
    assert!(robot.find_by_tag("incoming-share-search").click());
    assert!(robot.shell_mut().on_paste("bob"));
    robot.wait_for_motion();
    assert!(
        !robot
            .find_by_tag(&format!("incoming-share-chat-{}", CHAT.stable_key()))
            .exists()
    );
    assert!(
        robot
            .find_by_tag(&format!("incoming-share-chat-{}", bob.stable_key()))
            .click()
    );
    robot.wait_for_motion();

    assert!(!robot.find_by_tag("incoming-share-dialog").exists());
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendText { chat, text, .. }
            if *chat == bob && text == "https://cranpose.dev/docs"
    )));
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChat(Some(chat)) if *chat == bob))
    );

    // 2. Binary file share dispatches SendAttachment when a chat is picked, and Cancel dismisses
    // without sending.
    commands.borrow_mut().clear();
    publish_incoming_content(
        IncomingContent::from_bytes(vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4])
            .with_mime_type("image/png")
            .with_name("photo.png"),
    );
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-dialog").assert_exists();
    assert!(robot.find_by_tag("incoming-share-cancel").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("incoming-share-dialog").exists());
    assert!(
        !commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SendText { .. }
                | ClientCommand::SendAttachment { .. }
                | ClientCommand::OpenChat(_)
        )),
        "cancelling share picker must not send or open a chat: {:?}",
        *commands.borrow()
    );

    publish_incoming_content(
        IncomingContent::from_bytes(vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4])
            .with_mime_type("image/png")
            .with_name("photo.png"),
    );
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-dialog").assert_exists();
    assert!(
        robot
            .find_by_tag(&format!("incoming-share-chat-{}", CHAT.stable_key()))
            .click()
    );
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendAttachment {
            target,
            file_name,
            mime_type,
            bytes,
            ..
        } if target.chat == CHAT && file_name == "photo.png" && mime_type == "image/png" && bytes.len() == 8
    )));
}
