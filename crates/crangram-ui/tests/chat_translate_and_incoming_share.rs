//! Headless UI tests for the whole-chat live translation bar (`README.md:963`) and native
//! incoming OS share-target picker (`README.md:989`).

#![cfg(feature = "preview")]

use std::{
    cell::RefCell,
    future::Future,
    pin::Pin,
    rc::Rc,
    sync::{Mutex, MutexGuard},
    task::{Context, Poll, Waker},
};

mod support;

use crangram_client::{
    ChatAutoTranslateMode, ChatId, ChatMessage, ClientCommand, DeliveryState,
    PeerTranslationAction, TranslationPreferences,
};
use cranpose_services::{
    Content, ContentError, ContentFuture, ContentHandle, ContentMetadata, ContentReaderRef,
    ContentResolver, IncomingContent, clear_incoming_content, clear_platform_content_resolver,
    publish_incoming_content, set_platform_content_resolver,
};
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
        clear_platform_content_resolver();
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

fn choose(robot: &mut support::Robot, row: &str) {
    assert!(robot.find_by_tag("chat-menu-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text(row).click(), "{row}");
    robot.wait_for_motion();
}

#[test]
fn the_chat_menu_turns_whole_chat_translation_on_and_off() {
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

    choose(&mut robot, "Translate to English");
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetChatAutoTranslate {
            chat: CHAT,
            mode: ChatAutoTranslateMode::Enabled,
        }
    )));

    choose(&mut robot, "Disable translations");
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::TogglePeerTranslations {
            chat: CHAT,
            action: PeerTranslationAction::Disable,
        }
    )));
    drop(robot);

    // When whole-chat auto-translate is already active, the menu shows "Show original" and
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

    assert!(active_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::TranslateChatMessages {
            chat: CHAT,
            message_ids,
            ..
        } if message_ids.contains(&1) && message_ids.contains(&2)
    )));
    choose(&mut active_robot, "Show original");
    assert!(active_cmds.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetChatAutoTranslate {
            chat: CHAT,
            mode: ChatAutoTranslateMode::Disabled,
        }
    )));
    drop(active_robot);

    // A chat with translations turned off offers none.
    let mut disabled_snap = conversation();
    disabled_snap.active_messages = vec![foreign_msg(1, "Привет, как дела?")];
    disabled_snap
        .transcribe_translate
        .active_chat_translations_disabled = true;
    let mut disabled_robot = render(disabled_snap, |_| {});
    assert!(disabled_robot.find_by_tag("chat-menu-btn").click());
    disabled_robot.wait_for_motion();
    disabled_robot.find_by_tag("chat-menu").assert_exists();
    let mut offer = disabled_robot.find_by_text("Translate to English");
    assert!(!offer.exists());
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
    publish_incoming_content(IncomingContent::from_text("https://cranpose.dev/docs"));
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-dialog").assert_exists();
    assert!(robot.find_by_tag("incoming-share-search").click());
    assert!(robot.shell_mut().on_paste("bob"));
    robot.wait_for_motion();
    assert!(
        !robot
            .find_by_tag(&format!("incoming-share-target-{}", CHAT.stable_key()))
            .exists()
    );
    assert!(
        robot
            .find_by_tag(&format!("incoming-share-target-{}", bob.stable_key()))
            .click()
    );
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-review").assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendSharedText { .. }))
    );
    assert!(robot.find_by_tag("incoming-share-send").click());
    robot.wait_for_motion();

    assert!(!robot.find_by_tag("incoming-share-dialog").exists());
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendSharedText { target, text }
            if target.chat == bob && text == "https://cranpose.dev/docs"
    )));
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendText { .. })),
        "incoming plain-text share must use SendSharedText, not composer SendText"
    );
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChat(Some(chat)) if *chat == bob))
    );

    // Cancel dismisses the picker. A file needs a second tap to confirm.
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
                | ClientCommand::SendSharedText { .. }
                | ClientCommand::SendSharedAttachment { .. }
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
            .find_by_tag(&format!("incoming-share-target-{}", CHAT.stable_key()))
            .click()
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-send").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendSharedAttachment {
            target,
            file_name,
            mime_type,
            bytes,
            ..
        } if target.chat == CHAT && file_name == "photo.png" && mime_type == "image/png" && bytes.len() == 8
    )));
}

#[derive(Default)]
struct GateState {
    payload: Option<Vec<u8>>,
    waker: Option<Waker>,
}

struct GateFuture {
    state: Rc<RefCell<GateState>>,
}

impl Future for GateFuture {
    type Output = Result<Vec<u8>, ContentError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut st = self.state.borrow_mut();
        if let Some(bytes) = st.payload.take() {
            Poll::Ready(Ok(bytes))
        } else {
            st.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

struct DelayedContent {
    metadata: ContentMetadata,
    state: Rc<RefCell<GateState>>,
}

impl Content for DelayedContent {
    fn metadata(&self) -> ContentMetadata {
        self.metadata.clone()
    }

    fn open(&self) -> ContentFuture<'_, Result<ContentReaderRef, ContentError>> {
        Box::pin(async move {
            let payload = GateFuture {
                state: Rc::clone(&self.state),
            }
            .await?;
            cranpose_services::BytesContent::new(self.metadata.clone(), payload)
                .open()
                .await
        })
    }
}

struct DelayedResolver {
    uri: String,
    state: Rc<RefCell<GateState>>,
}

impl ContentResolver for DelayedResolver {
    fn resolve(&self, uri: &str) -> Option<ContentHandle> {
        (uri == self.uri).then(|| {
            Rc::new(DelayedContent {
                metadata: ContentMetadata {
                    name: "delayed-photo.png".into(),
                    mime_type: Some("image/png".into()),
                    len: Some(8),
                    ..ContentMetadata::default()
                },
                state: Rc::clone(&self.state),
            }) as ContentHandle
        })
    }
}

#[test]
fn changing_the_recipient_only_moves_the_reviewed_batch_to_saved_messages() {
    let _guard = IncomingGuard::acquire();
    let mut snapshot = conversation();
    let me = ChatId::User(47);
    snapshot.profile = Some(crangram_client::AccountProfile {
        user_id: 47,
        ..Default::default()
    });
    assert!(!snapshot.dialogs.iter().any(|row| row.id == me));
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snapshot, move |cmd| sink.borrow_mut().push(cmd));
    publish_incoming_content(IncomingContent::from_text("original"));
    publish_incoming_content(IncomingContent::from_bytes(vec![1]).with_name("remove.txt"));
    robot.wait_for_motion();
    let chat = format!("incoming-share-target-{}", CHAT.stable_key());
    assert!(robot.find_by_tag(&chat).click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-drop-1").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-edit-0").click());
    robot.wait_for_motion();
    publish_incoming_content(IncomingContent::from_text("later"));
    assert!(robot.shell_mut().on_paste(" edited "));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-edit-save").click());
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-waiting").assert_exists();
    assert!(robot.find_by_tag("incoming-share-change").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("saved"));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag(&chat).exists());
    assert!(
        robot
            .find_by_tag(&format!("incoming-share-target-{}", me.stable_key()))
            .click()
    );
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("incoming-share-item-1").exists());
    assert!(robot.find_by_tag("incoming-share-send").click());
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-dialog").assert_exists();
    robot.find_by_text("later").assert_exists();
    let sent = commands.borrow();
    let messages: Vec<_> = sent
        .iter()
        .filter_map(|command| match command {
            ClientCommand::SendSharedText { target, text } => Some((target.chat, text.as_str())),
            _ => None,
        })
        .collect();
    assert!(
        matches!(messages.as_slice(), [(id, body)] if *id == me && body.contains("edited") && body.contains("original"))
    );
    assert!(
        !sent
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendSharedAttachment { .. }))
    );
}

#[test]
fn cancelling_after_change_chat_preserves_the_next_native_share() {
    let _guard = IncomingGuard::acquire();
    let mut robot = render(conversation(), |cmd| {
        assert!(!matches!(cmd, ClientCommand::SendSharedText { .. }));
    });
    publish_incoming_content(IncomingContent::from_text("first"));
    robot.wait_for_motion();
    assert!(
        robot
            .find_by_tag(&format!("incoming-share-target-{}", CHAT.stable_key()))
            .click()
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-change").click());
    robot.wait_for_motion();
    publish_incoming_content(IncomingContent::from_text("second"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-cancel").click());
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-dialog").assert_exists();
    robot.find_by_text("second").assert_exists();
}

#[test]
fn a_delayed_share_keeps_its_recipient_and_separates_new_arrivals() {
    delayed_share(false);
}

#[test]
fn cancelling_a_delayed_share_prevents_dispatch_after_the_provider_responds() {
    delayed_share(true);
}

fn delayed_share(cancel: bool) {
    let _guard = IncomingGuard::acquire();

    let gate = Rc::new(RefCell::new(GateState::default()));
    let uri = "content://crangram-test/delayed-photo.png";
    set_platform_content_resolver(Rc::new(DelayedResolver {
        uri: uri.into(),
        state: Rc::clone(&gate),
    }));

    let mut snap = conversation();
    let bob = ChatId::User(202);
    let mut bob_dialog = snap.dialogs[0].clone();
    bob_dialog.id = bob;
    bob_dialog.title = "Bob Builder".into();
    snap.dialogs.push(bob_dialog);

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    publish_incoming_content(
        IncomingContent::from_uri(uri)
            .with_mime_type("image/png")
            .with_name("delayed-photo.png"),
    );
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-dialog").assert_exists();

    assert!(
        robot
            .find_by_tag(&format!("incoming-share-target-{}", bob.stable_key()))
            .click()
    );
    robot.wait_for_motion();

    assert!(robot.find_by_tag("incoming-share-send").click());
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-progress").assert_exists();
    publish_incoming_content(
        IncomingContent::from_bytes(b"next".to_vec()).with_mime_type("text/plain"),
    );
    robot.wait_for_motion();
    if cancel {
        assert!(robot.find_by_tag("incoming-share-cancel").click());
        robot.wait_for_motion();
    }
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendSharedText { .. }))
    );
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendSharedAttachment { .. }))
    );

    // A late provider reply must obey Cancel and cannot approve a subsequent share.
    let waker = {
        let mut st = gate.borrow_mut();
        st.payload = Some(vec![0x89, b'P', b'N', b'G', 9, 8, 7, 6]);
        st.waker.take()
    };
    if let Some(w) = waker {
        w.wake();
    }
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-dialog").assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendSharedText { .. }))
    );
    if cancel {
        assert!(
            !commands
                .borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::SendSharedAttachment { .. }))
        );
        return;
    }

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendSharedAttachment {
            target,
            file_name,
            mime_type,
            bytes,
            ..
        } if target.chat == bob
            && target.topic_id.is_none()
            && file_name == "delayed-photo.png"
            && mime_type == "image/png"
            && bytes.as_slice() == [0x89, b'P', b'N', b'G', 9, 8, 7, 6]
    )));
}

#[test]
fn retry_keeps_the_failed_item_without_duplicating_accepted_files() {
    let _guard = IncomingGuard::acquire();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));
    for (name, bytes) in [
        ("first.txt", vec![1]),
        ("empty.txt", vec![]),
        ("last.txt", vec![2]),
    ] {
        publish_incoming_content(
            IncomingContent::from_bytes(bytes)
                .with_mime_type("text/plain")
                .with_name(name),
        );
    }
    robot.wait_for_motion();
    let target = format!("incoming-share-target-{}", CHAT.stable_key());
    assert!(robot.find_by_tag(&target).click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-change").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag(&target).click());
    robot.wait_for_motion();
    let files = || {
        commands
            .borrow()
            .iter()
            .filter_map(|cmd| match cmd {
                ClientCommand::SendSharedAttachment { file_name, .. } => Some(file_name.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(files().is_empty());
    for _ in 0..2 {
        assert!(robot.find_by_tag("incoming-share-send").click());
        robot.wait_for_motion();
        robot.find_by_tag("incoming-share-error").assert_exists();
        assert_eq!(files(), ["first.txt"]);
    }
    assert!(robot.find_by_tag("incoming-share-remove").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-send").click());
    robot.wait_for_motion();
    assert_eq!(files(), ["first.txt", "last.txt"]);
}

#[test]
fn a_mixed_share_requires_one_explicit_forum_topic_before_sending() {
    use crangram_client::{ForumPaging, ShareForum, ShareTopic};
    let _guard = IncomingGuard::acquire();
    let mut snapshot = conversation();
    let chat = ChatId::Channel(700);
    let mut forum = snapshot.dialogs[0].clone();
    forum.id = chat;
    forum.title = "Forum".into();
    forum.username = None;
    snapshot.dialogs.push(forum);
    snapshot.share_forum = Some(std::sync::Arc::new(ShareForum {
        chat,
        paging: ForumPaging::More { after_topic: 42 },
        topics: vec![
            ShareTopic {
                id: 1,
                title: "General".into(),
            },
            ShareTopic {
                id: 42,
                title: "Projects".into(),
            },
        ],
    }));
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snapshot, move |cmd| sink.borrow_mut().push(cmd));
    publish_incoming_content(IncomingContent::from_text("project notes"));
    publish_incoming_content(IncomingContent::from_bytes(vec![1, 2]).with_name("notes.bin"));
    robot.wait_for_motion();
    assert!(
        robot
            .find_by_tag(&format!("incoming-share-target-{}", chat.stable_key()))
            .click()
    );
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-topics").assert_exists();
    assert!(!robot.find_by_tag("incoming-share-send").exists());
    assert!(robot.find_by_tag("incoming-share-more-topics").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadMoreForumTopics(id) if *id == chat))
    );
    assert!(robot.find_by_tag("incoming-share-topic-1").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-change").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("incoming-share-topic-search").click());
    assert!(robot.shell_mut().on_paste("proJ"));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("incoming-share-topic-1").exists());
    assert!(robot.find_by_tag("incoming-share-topic-42").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Send to Projects in Forum?")
        .assert_exists();
    assert!(!commands.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::OpenChat(Some(id)) if *id == chat
    )));
    assert!(robot.find_by_tag("incoming-share-send").click());
    robot.wait_for_motion();
    let targets = commands
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::SendSharedText { target, .. }
            | ClientCommand::SendSharedAttachment { target, .. } => {
                Some((target.chat, target.topic_id))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(targets, [(chat, Some(42)), (chat, Some(42))]);
}

#[test]
fn a_drop_without_coordinates_needs_review_and_does_not_swallow_the_next_share() {
    use cranpose_services::{DragAndDropServiceEvent, DroppedData, publish_drag_and_drop_event};

    let _guard = IncomingGuard::acquire();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));
    publish_drag_and_drop_event(DragAndDropServiceEvent::Dropped(DroppedData {
        items: vec![IncomingContent::from_bytes(vec![1]).with_name("drop.bin")],
        ..Default::default()
    }));
    robot.wait_for_motion();
    let chat = format!("incoming-share-target-{}", CHAT.stable_key());
    assert!(robot.find_by_tag(&chat).click());
    robot.wait_for_motion();
    robot.find_by_text("drop.bin").assert_exists();
    assert!(!robot.find_by_tag("incoming-share-item-1").exists());
    publish_incoming_content(IncomingContent::from_text("separate share"));
    robot.wait_for_motion();
    robot.find_by_tag("incoming-share-waiting").assert_exists();
    assert!(robot.find_by_tag("incoming-share-cancel").click());
    robot.wait_for_motion();
    robot.find_by_text("separate share").assert_exists();
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendAttachment { .. }
            | ClientCommand::SendSharedAttachment { .. }
            | ClientCommand::SendSharedText { .. }
    )));
}

#[test]
fn a_slow_clipboard_file_keeps_the_delivery_mode_chosen_at_paste() {
    use cranpose_services::{ClipboardData, publish_clipboard_paste};

    let _guard = IncomingGuard::acquire();
    let gate = Rc::new(RefCell::new(GateState::default()));
    let uri = "content://example.test/clipboard/photo";
    set_platform_content_resolver(Rc::new(DelayedResolver {
        uri: uri.into(),
        state: Rc::clone(&gate),
    }));
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("composer").click());
    publish_clipboard_paste(ClipboardData::from_items(vec![IncomingContent::from_uri(
        uri,
    )]));
    robot.wait_for_motion();
    assert!(gate.borrow().waker.is_some());
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-silent-toggle").click());
    robot.wait_for_motion();
    robot.find_by_tag("composer-silent-banner").assert_exists();
    let read = {
        let mut state = gate.borrow_mut();
        state.payload = Some(vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4]);
        state.waker.take().expect("clipboard read suspended")
    };
    read.wake();
    robot.wait_for_motion();
    let sends = commands
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::SendAttachment { options, .. } => Some(options.delivery),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(sends, [crangram_client::SendDeliveryMode::Normal]);
    robot.find_by_tag("composer-silent-banner").assert_exists();
}
