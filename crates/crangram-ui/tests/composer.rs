//! Exercises the chat composer through the same input events used by the app.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "composer/file_picker.rs"]
mod file_picker;
#[path = "support/selection.rs"]
mod selection;
mod support;

use crangram_client::ClientCommand;
use cranpose::prelude::{ImeAction, Key, KeyEvent};
use support::{CHAT, DRAFT, Robot, SENT, conversation, render};

fn conversation_screen(record: impl Fn(ClientCommand) + 'static) -> Robot {
    let mut robot = render(conversation(), record);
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

const RECOVERED: &str = "**Updated** https://example.org";

fn interrupted_edit(
    original_changed: bool,
    preview: crangram_client::LinkPreview,
    dispatch: impl Fn(ClientCommand) + 'static,
) -> Robot {
    let mut snap = conversation();
    snap.interrupted_edits = vec![crangram_client::InterruptedEdit {
        message_id: 1,
        text: RECOVERED.into(),
        preview,
        original_changed,
    }]
    .into();
    let mut robot = render(snap, dispatch);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot
}

#[test]
fn interrupted_edit_restores_the_input_and_link_choice_only_on_request() {
    use crangram_client::{LinkPreview, PreviewLayout, PreviewSize};
    for choice in [
        LinkPreview::Hidden,
        LinkPreview::Selected {
            url: "https://example.org".into(),
            layout: PreviewLayout {
                above: true,
                size: PreviewSize::Small,
            },
        },
    ] {
        let edits = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&edits);
        let mut robot = interrupted_edit(false, choice.clone(), move |cmd| match cmd {
            ClientCommand::EditMessage {
                chat,
                message_id,
                text,
                preview,
            } => sink.borrow_mut().push((chat, message_id, text, preview)),
            ClientCommand::SendText { .. } => panic!("an edit became a new message"),
            _ => {}
        });
        robot.find_by_text("Edit unconfirmed").assert_exists();
        robot.find_by_text(DRAFT).assert_exists();
        assert!(robot.find_by_tag("resume-edit").click());
        robot.wait_for_motion();
        assert_eq!(editor_text(&mut robot), RECOVERED);
        assert!(edits.borrow().is_empty());
        assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
        robot.wait_for_motion();
        assert_eq!(
            edits.borrow().as_slice(),
            [(CHAT, 1, RECOVERED.to_owned(), choice)]
        );
        robot.find_by_text(DRAFT).assert_exists();
    }
}

#[test]
fn interrupted_edit_requires_confirmation_to_discard_a_conflict() {
    let discards = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&discards);
    let mut robot =
        interrupted_edit(
            true,
            crangram_client::LinkPreview::Hidden,
            move |cmd| match cmd {
                ClientCommand::DiscardEdit { chat, message_id } => {
                    sink.borrow_mut().push((chat, message_id));
                }
                ClientCommand::EditMessage { .. } | ClientCommand::SendText { .. } => {
                    panic!("conflicting edit sent")
                }
                _ => {}
            },
        );
    robot.find_by_text("Message changed").assert_exists();
    robot.find_by_tag("copy-edit").assert_exists();
    assert!(!robot.find_by_tag("resume-edit").exists());
    for tag in ["discard-edit", "keep-edit", "discard-edit"] {
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_idle();
    }
    assert!(discards.borrow().is_empty());
    assert!(robot.find_by_tag("remove-edit").click());
    robot.wait_for_idle();
    assert_eq!(discards.borrow().as_slice(), [(CHAT, 1)]);
    robot.find_by_text(DRAFT).assert_exists();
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
            ..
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
    assert_eq!(editor_text(&mut robot), DRAFT);
    assert!(robot.shell_mut().on_paste(" unsaved"));
    robot.wait_for_motion();
    choose_action(&mut robot, "Edit");
    robot.find_by_text("Editing").assert_exists();
    robot.set_viewport(1000, 800);
    robot.wait_for_motion();
    assert_eq!(saved.borrow().as_slice(), [format!("{DRAFT} unsaved")]);
}

#[test]
fn an_empty_forum_topic_does_not_start_with_the_main_chat_draft() {
    let mut snap = conversation();
    let forum = crangram_client::ChatId::Channel(700);
    snap.dialogs[0].id = forum;
    snap.active_chat = Some(forum);
    snap.active_forum_topic_id = Some(42);
    let mut robot = render(snap, |_| {});
    assert!(robot.find_by_tag("composer").click());
    assert!(
        robot
            .shell_mut()
            .ime_editor_state()
            .expect("topic editor")
            .text
            .is_empty()
    );
}

#[test]
fn a_burst_saves_once_and_deleting_the_saved_text_clears_it_while_the_pane_stays_open() {
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    let time = Rc::new(coroflow::TestScheduler::new());
    let saved = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&saved);
    let mut robot = support::render_with_scheduler(
        snap,
        move |command| {
            if let ClientCommand::SaveDraft { chat: CHAT, text } = command {
                sink.borrow_mut().push(text);
            }
        },
        Some(Rc::clone(&time)),
    );
    assert!(robot.find_by_tag("composer").click());
    for text in ["first", " second", "\n  "] {
        assert!(robot.shell_mut().on_paste(text));
        time.run_current();
        robot.wait_for_motion();
    }
    assert!(saved.borrow().is_empty());
    time.advance_until_idle();
    robot.wait_for_motion();
    assert_eq!(saved.borrow().as_slice(), ["first second\n  "]);
    assert!(
        robot
            .shell_mut()
            .on_ime_set_selection(0, "first second\n  ".len())
    );
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Backspace, ""))
    );
    time.run_current();
    robot.wait_for_motion();
    time.advance_until_idle();
    robot.wait_for_motion();
    assert_eq!(saved.borrow().as_slice(), ["first second\n  ", ""]);
}

fn forum() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    let chat = crangram_client::ChatId::Channel(700);
    snap.active_chat = Some(chat);
    snap.dialogs[0].id = chat;
    snap.dialogs[0].is_channel = true;
    snap.active_forum_topic_id = Some(42);
    snap.forum_topics = [(42, "First"), (61, "Second")]
        .into_iter()
        .map(|(id, name)| crangram_client::ForumTopicSummary {
            mute_override: false,
            snooze_until: None,
            muted: false,
            id,
            title: name.into(),
            top_message: id,
            unread_count: 0,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            pinned: false,
            closed: false,
            read_max_id: id,
            colour: 0,
            preview: String::new(),
            time_label: String::new(),
            draft: Some(name.to_owned()),
        })
        .collect();
    snap
}

fn open_topic(robot: &mut Robot, tag: &str, run_flows: impl Fn()) {
    assert!(robot.find_by_tag("chat-back").click());
    run_flows();
    robot.wait_for_motion();
    assert!(robot.find_by_tag(tag).click());
}

fn editor_text(robot: &mut Robot) -> String {
    assert!(robot.find_by_tag("composer").click());
    robot
        .shell_mut()
        .ime_editor_state()
        .expect("composer focus")
        .text
}

#[test]
fn remote_draft_changes_update_a_clean_field_without_typing_or_saving_back() {
    let snap = conversation();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(move |command| {
        assert!(!matches!(
            command,
            ClientCommand::SendTyping { .. } | ClientCommand::SaveDraft { .. }
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snap, observer, Some(Rc::clone(&time)));
    assert_eq!(editor_text(&mut robot), DRAFT);
    for text in [Some("changed 🦀"), None, Some("restored")] {
        let mut next = updates.value();
        next.dialogs[0].draft = text.map(str::to_string);
        updates.set(next);
        time.advance_until_idle();
        robot.wait_for_motion();
        assert_eq!(editor_text(&mut robot), text.unwrap_or_default());
    }
    time.advance_until_idle();
}

#[test]
fn a_local_deletion_survives_remote_text_arriving_before_the_save() {
    let snap = conversation();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let saves = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&saves);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::SaveDraft { chat: CHAT, text } = cmd {
            record.borrow_mut().push(text);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snap, observer, Some(Rc::clone(&time)));
    assert_eq!(editor_text(&mut robot), DRAFT);
    assert!(robot.shell_mut().on_ime_set_selection(0, DRAFT.len()));
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Backspace, ""))
    );
    time.run_current();
    let mut remote = updates.value();
    remote.dialogs[0].draft = Some("other edit".into());
    updates.set(remote);
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(editor_text(&mut robot), "");
    assert!(saves.borrow().is_empty());
    time.advance_until_idle();
    robot.wait_for_motion();
    assert_eq!(saves.borrow().as_slice(), [""]);
}

#[test]
fn switching_topics_flushes_the_original_field_and_never_writes_the_parent_draft() {
    let mut snap = forum();
    snap.active_draft_reply = Some(synced_excerpt());
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let server = updates.clone();
    let saved = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&saved);
    let observer = crangram_ui::PreviewCommands::new(move |command| match command {
        ClientCommand::SetDraftReply { .. } => panic!("navigation must preserve both replies"),
        ClientCommand::SaveDraft { .. } => panic!("topic edit reached parent chat"),
        ClientCommand::SaveTopicDraft {
            chat,
            topic_id,
            text,
        } => {
            assert_eq!(chat, crangram_client::ChatId::Channel(700));
            server.update(|old| {
                let mut state = old.clone();
                let topic = state
                    .forum_topics
                    .iter_mut()
                    .find(|t| t.id == topic_id)
                    .expect("source topic");
                topic.draft = Some(text.clone());
                state
            });
            sink.borrow_mut().push((topic_id, text));
        }
        ClientCommand::SelectForumTopic { topic_id, .. } => {
            server.update(|old| {
                let mut state = old.clone();
                state.active_forum_topic_id = topic_id;
                state.active_draft_reply = (topic_id == Some(42)).then(synced_excerpt);
                state
            });
        }
        _ => {}
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snap, observer, Some(Rc::clone(&time)));
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Quoting").assert_exists();
    assert_eq!(editor_text(&mut robot), "First");
    assert!(robot.shell_mut().on_paste(" topic\n "));
    time.run_current();
    robot.wait_for_motion();
    open_topic(&mut robot, "forum-topic-61", || time.run_current());
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(editor_text(&mut robot), "Second");
    assert!(!robot.find_by_text("Quoting").exists());
    assert_eq!(
        saved.borrow().as_slice(),
        [(42, "First topic\n ".to_string())]
    );
    assert!(robot.shell_mut().on_paste(" topic"));
    time.run_current();
    robot.wait_for_motion();
    open_topic(&mut robot, "forum-topic-42", || time.run_current());
    time.run_current();
    robot.wait_for_motion();
    time.advance_until_idle();
    robot.wait_for_motion();
    robot.find_by_text("Quoting").assert_exists();
    assert_eq!(editor_text(&mut robot), "First topic\n ");
    assert_eq!(saved.borrow().len(), 2);
    assert_eq!(saved.borrow()[1], (61, "Second topic".to_string()));
    assert_eq!(updates.value().dialogs[0].draft.as_deref(), Some(DRAFT));
}

#[test]
fn a_late_topic_draft_fills_an_untouched_editor_and_leaves_local_edits_alone() {
    for typed in [false, true] {
        let mut snap = forum();
        let topics = std::mem::take(&mut snap.forum_topics);
        let updates = coroflow::MutableStateFlow::new(snap.clone());
        let observer = crangram_ui::PreviewCommands::new(move |command| {
            if !typed
                && matches!(
                    command,
                    ClientCommand::SaveTopicDraft { .. } | ClientCommand::SendTyping { .. }
                )
            {
                panic!("rendering a remote draft must not send an edit");
            }
        })
        .with_snapshots(updates.as_state_flow());
        let time = Rc::new(coroflow::TestScheduler::new());
        let mut robot = support::render_commands(snap, observer, Some(Rc::clone(&time)));
        assert_eq!(editor_text(&mut robot), "");
        if typed {
            assert!(robot.shell_mut().on_paste("my edit"));
            time.run_current();
            robot.wait_for_motion();
        }
        let mut remote = updates.value();
        remote.forum_topics = topics;
        updates.set(remote);
        time.advance_until_idle();
        robot.wait_for_motion();
        assert_eq!(
            editor_text(&mut robot),
            if typed { "my edit" } else { "First" }
        );
    }
}

#[test]
fn removing_a_preview_keeps_the_same_url_visible_in_another_topic() {
    use crangram_client::DraftPreviewPreference;

    let mut snap = forum();
    for topic in &mut snap.forum_topics {
        topic.draft = Some("https://guide.example/plan".into());
    }
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let server = updates.clone();
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        let mut state = server.value();
        match cmd {
            ClientCommand::SelectForumTopic { topic_id, .. } => {
                state.active_forum_topic_id = topic_id;
                state.active_draft_preview = if topic_id == Some(42) {
                    DraftPreviewPreference::Disabled
                } else {
                    DraftPreviewPreference::Automatic
                };
            }
            ClientCommand::SetDraftPreviewPreference { target, preference } => {
                assert_eq!(Some(target.chat), state.active_chat);
                assert_eq!(target.topic_id, Some(42));
                assert_eq!(preference, DraftPreviewPreference::Disabled);
                state.active_draft_preview = preference;
            }
            _ => return,
        }
        server.set(state);
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, observer, None);
    assert!(robot.find_by_tag("preview-remove").click());
    robot.wait_for_motion();
    assert_eq!(
        updates.value().active_draft_preview,
        DraftPreviewPreference::Disabled
    );
    robot.find_by_tag("preview-restore").assert_exists();
    open_topic(&mut robot, "forum-topic-61", || {});
    robot.wait_for_motion();
    robot.find_by_tag("preview-remove").assert_exists();
    open_topic(&mut robot, "forum-topic-42", || {});
    robot.wait_for_motion();
    robot.find_by_tag("preview-restore").assert_exists();
}

#[test]
fn confirming_a_scheduled_message_preserves_identical_text_in_a_different_topic() {
    use crangram_client::ScheduledSend;

    let mut snap = forum();
    snap.forum_topics[1].draft = snap.forum_topics[0].draft.clone();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let server = updates.clone();
    let observer = crangram_ui::PreviewCommands::new(move |command| {
        let mut state = server.value();
        match command {
            ClientCommand::SendText { delivery_mode, .. } => {
                assert!(delivery_mode.schedule_date().is_some());
                state.scheduled_send = ScheduledSend::Pending;
            }
            ClientCommand::SelectForumTopic { topic_id, .. } => {
                state.active_forum_topic_id = topic_id;
            }
            _ => return,
        }
        server.set(state);
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, observer, None);
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-schedule-1h").click());
    robot.wait_for_motion();
    assert_eq!(editor_text(&mut robot), "First");
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert_eq!(updates.value().scheduled_send, ScheduledSend::Pending);
    open_topic(&mut robot, "forum-topic-61", || {});
    robot.wait_for_motion();
    assert_eq!(updates.value().active_forum_topic_id, Some(61));
    let mut state = updates.value();
    state.scheduled_send = ScheduledSend::Confirmed;
    updates.set(state);
    robot.wait_for_motion();
    assert_eq!(editor_text(&mut robot), "First");
    assert!(!robot.find_by_tag("composer-scheduled-banner").exists());
}

#[test]
fn selecting_a_word_opens_one_quote_menu_and_submits_only_that_excerpt() {
    let mut snap = conversation();
    snap.active_messages[0].text = "🦀 цитата конце".to_owned();
    let replies = Rc::new(RefCell::new(Vec::new()));
    let save = Rc::clone(&replies);
    let sends = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&sends);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SetDraftReply { target, reply } = cmd {
            assert_eq!((target.chat, target.topic_id), (CHAT, None));
            save.borrow_mut().push(reply);
            return;
        }
        if let ClientCommand::SendText {
            reply_to_id,
            quote,
            text,
            ..
        } = cmd
        {
            record.borrow_mut().push((reply_to_id, quote, text));
        }
    });
    selection::hold_message(&mut robot, "🦀 цитата конце");
    assert!(!robot.find_by_text("Forward").exists());
    assert!(robot.find_by_text("Quote").click());
    robot.wait_for_motion();
    let top = robot
        .find_by_text("Quoting")
        .bounds()
        .expect("quote header");
    let latest = robot
        .find_by_text("12:00")
        .bounds()
        .expect("latest message");
    assert!(
        latest.y + latest.height <= top.y,
        "Latest {latest:?} touches quote {top:?}"
    );
    assert!(!robot.find_by_text("Select all").exists());
    assert_eq!(editor_text(&mut robot), DRAFT);
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    let sent = sends.borrow();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, Some(1));
    let quote = sent[0].1.as_ref().expect("selected words");
    assert_eq!(quote.text(), "цитата");
    assert_eq!(quote.offset(), 3);
    assert!(matches!(replies.borrow().as_slice(), [Some(reply)]
        if reply.message_id == 1 && reply.quote.as_ref() == Some(quote)));
    assert_eq!(sent[0].2, DRAFT);
}

#[test]
fn switching_between_a_message_and_an_excerpt_replaces_the_draft_reply() {
    for end_with_quote in [true, false] {
        let mut snapshot = conversation();
        let mut other = snapshot.active_messages[0].clone();
        other.id = 2;
        other.text = "🦀 цитата конце".into();
        other.time_label = "12:01".into();
        snapshot.active_messages.push(other);
        let sent = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&sent);
        let mut robot = render(snapshot, move |command| {
            if let ClientCommand::SendText {
                reply_to_id,
                quote,
                text,
                ..
            } = command
            {
                record.borrow_mut().push((reply_to_id, quote, text));
            }
        });
        choose_action(&mut robot, "Reply");
        robot.find_by_text("Replying").assert_exists();
        selection::hold_message(&mut robot, "🦀 цитата конце");
        assert!(robot.find_by_text("Quote").click());
        robot.wait_for_motion();
        robot.find_by_text("Quoting").assert_exists();
        if !end_with_quote {
            choose_action(&mut robot, "Reply");
            robot.find_by_text("Replying").assert_exists();
        }
        assert_eq!(editor_text(&mut robot), DRAFT);
        assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
        robot.wait_for_motion();
        let sent = sent.borrow();
        assert_eq!(sent.len(), 1);
        let (id, quote, text) = &sent[0];
        assert_eq!(*id, Some(if end_with_quote { 2 } else { 1 }));
        assert_eq!(
            quote.as_ref().map(|q| (q.text(), q.offset())),
            end_with_quote.then_some(("цитата", 3))
        );
        assert_eq!(text, DRAFT);
    }
}

#[test]
fn tapping_the_draft_reply_opens_the_source_and_returns_without_sending() {
    let mut snapshot = conversation();
    let template = snapshot.active_messages[0].clone();
    snapshot.active_messages = (1..=40)
        .map(|id| crangram_client::ChatMessage {
            id,
            text: format!("Note {id}"),
            ..template.clone()
        })
        .collect();
    snapshot.active_draft_reply = Some(crangram_client::AttachmentReply {
        message_id: 12,
        quote: None,
    });
    let mut robot = render(snapshot, |command| {
        assert!(!matches!(
            command,
            ClientCommand::SendText { .. } | ClientCommand::SetDraftReply { .. }
        ));
    });
    robot.find_by_text("Note 40").assert_exists();
    assert!(robot.find_by_text("Replying").click());
    robot.wait_for_motion();
    robot.find_by_text("Note 11").assert_exists();
    assert!(robot.find_by_tag("scroll-to-newest").click());
    robot.wait_for_motion();
    robot.find_by_text("Note 40").assert_exists();
    robot.find_by_text("Replying").assert_exists();
    assert_eq!(editor_text(&mut robot), DRAFT);
}

#[test]
fn retry_belongs_to_the_conversation_with_the_failure() {
    let mut snap = conversation();
    snap.history_error = Some("Channel unavailable".into());
    let retried = Rc::new(std::cell::Cell::new(false));
    let sink = Rc::clone(&retried);
    let mut robot = render(snap, move |cmd| {
        if matches!(cmd, ClientCommand::RetryHistory) {
            sink.set(true);
        }
    });
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    let warning = robot
        .find_by_text("Channel unavailable")
        .bounds()
        .expect("warning");
    let retry = robot.find_by_tag("retry-history").bounds().expect("retry");
    assert!(
        warning.height > retry.height,
        "warning must wrap on a narrow screen: {warning:?} {retry:?}"
    );
    assert!(warning.x + warning.width <= retry.x);
    assert!(robot.find_by_tag("retry-history").click());
    assert!(retried.get());
}

#[test]
fn a_sticker_without_an_alt_or_a_preview_never_leaves_an_empty_bubble() {
    let mut snap = conversation();
    let m = &mut snap.active_messages[0];
    m.text.clear();
    m.attachment = Some(crangram_client::MessageAttachment::Sticker {
        alt: String::new(),
        animated: false,
        bytes: None,
    });
    let mut robot = render(snap, |_| {});
    robot.find_by_text("Sticker").assert_exists();
}

#[test]
fn protected_text_cannot_be_quoted_or_copied_from_either_menu() {
    let mut snap = conversation();
    snap.active_messages[0].protected = true;
    let mut robot = render(snap, |_| {});
    assert!(!robot.find_by_tag("message-text-1").exists());
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    robot.find_by_tag("action-preview").assert_exists();
    assert!(!robot.find_by_text("Copy").exists());
    assert!(!robot.find_by_text("Quote").exists());
    let reply = robot.find_by_text("Reply").center().expect("reply");
    let select = robot.find_by_text("Select").center().expect("select");
    assert!(select.y > reply.y);
    assert!(robot.find_by_text("Select").click());
    robot.wait_for_motion();
    robot.find_by_tag("selection-bar").assert_exists();
    assert!(!robot.find_by_tag("selection-copy").exists());
}

#[test]
fn a_global_banner_leaves_the_chat_header_visible() {
    let mut snap = conversation();
    let error = "Connection lost";
    snap.dialogs[0].title = "Test conversation".into();
    snap.status_banner = Some(error.into());
    let mut robot = render(snap, |_| {});
    let title = robot
        .find_by_text("Test conversation")
        .bounds()
        .expect("title");
    let status = robot.find_by_text(error).bounds().expect("status");
    assert!(
        status.y + status.height <= title.y || title.y + title.height <= status.y,
        "Status {status:?} covers title {title:?}"
    );
}

#[test]
fn an_expanded_quote_keeps_the_selection_offset_in_the_whole_message() {
    let mut snap = conversation();
    let msg = &mut snap.active_messages[0];
    let prefix = "🦀\n";
    let quote = "🦀 цитата конце";
    msg.text = format!("{prefix}{quote}\nAfter");
    msg.entities = vec![crangram_client::TextSpan {
        start: prefix.len(),
        end: prefix.len() + quote.len(),
        kind: crangram_client::TextStyleKind::ExpandableBlockquote,
    }];
    let sent = Rc::new(RefCell::new(None));
    let result = Rc::clone(&sent);
    let mut robot = render(snap, move |command| {
        if let ClientCommand::SendText { quote, .. } = command {
            *result.borrow_mut() = quote;
        }
    });
    robot.find_by_text("After").assert_exists();
    for action in ["Expand quote", "Collapse quote", "Expand quote"] {
        assert!(robot.find_by_text(action).click(), "{action}");
        robot.wait_for_motion();
    }
    selection::hold_message(&mut robot, quote);
    assert!(robot.find_by_text("Quote").click());
    robot.wait_for_motion();
    robot.find_by_text("Quoting").assert_exists();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    let selected = sent.borrow();
    let selection = selected.as_ref().expect("selected text");
    assert_eq!(selection.text(), "цитата");
    assert_eq!(selection.offset(), 6);
}

#[test]
fn a_read_only_post_still_offers_copy_link_for_a_selected_label() {
    use crangram_client::{TextSpan, TextStyleKind};
    let mut snap = conversation();
    snap.dialogs[0].can_post = false;
    let msg = &mut snap.active_messages[0];
    msg.outgoing = false;
    msg.text = "Roadmap".into();
    msg.entities = vec![TextSpan {
        start: 0,
        end: msg.text.len(),
        kind: TextStyleKind::Link("https://example.org/plan?lang=en".into()),
    }];
    let mut robot = render(snap, |_| {});
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    selection::hold_message(&mut robot, "Roadmap");
    assert!(!robot.find_by_text("Quote").exists());
    robot.find_by_text("Copy link").assert_exists();
    assert!(robot.find_by_text("Copy link").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Copy link").exists());
    selection::hold_message(&mut robot, "Roadmap");
    if !robot.find_by_text("Reply in…").exists() {
        assert!(robot.find_by_text("›").click());
        robot.wait_for_motion();
    }
    robot.find_by_text("Reply in…").assert_exists();
    assert_eq!(
        robot
            .shell_mut()
            .app_context()
            .enter(cranpose::clipboard_session::clipboard_read_text)
            .as_deref(),
        Some("https://example.org/plan?lang=en")
    );
}

#[test]
fn offline_submit_preserves_the_composer_until_explicit_retry() {
    use crangram_client::ConnectionStatus;

    for (action, banner) in [("Edit", "Editing"), ("Reply", "Replying")] {
        let mut snap = conversation();
        snap.connection = ConnectionStatus::Disconnected;
        let updates = coroflow::MutableStateFlow::new(snap.clone());
        let submitted = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&submitted);
        let observer = crangram_ui::PreviewCommands::new(move |cmd| {
            if matches!(
                cmd,
                ClientCommand::SendText { .. } | ClientCommand::EditMessage { .. }
            ) {
                sink.borrow_mut().push(cmd);
            }
        })
        .with_snapshots(updates.as_state_flow());
        let mut robot = support::render_commands(snap, observer, None);
        choose_action(&mut robot, action);
        let current = editor_text(&mut robot);
        assert!(robot.shell_mut().on_ime_set_selection(0, current.len()));
        assert!(robot.shell_mut().on_paste("keep my text"));
        assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
        robot.wait_for_motion();
        assert!(submitted.borrow().is_empty());
        assert_eq!(editor_text(&mut robot), "keep my text");
        robot.find_by_text(banner).assert_exists();
        robot.find_by_tag("composer-offline").assert_exists();
        let assert_send = |robot: &mut Robot, enabled| {
            let tree =
                cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("screen");
            let button = tree.find_by_tag("composer-send-btn").expect("send button");
            assert_eq!(button.enabled, enabled);
            assert_eq!(button.clickable, enabled);
        };
        assert_send(&mut robot, false);

        let mut connected = updates.value();
        connected.connection = ConnectionStatus::Connected;
        updates.set(connected);
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("composer-offline").exists());
        assert_send(&mut robot, true);
        assert!(submitted.borrow().is_empty());
        assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
        robot.wait_for_motion();
        let sent = submitted.borrow();
        match (action, sent.as_slice()) {
            (
                "Edit",
                [
                    ClientCommand::EditMessage {
                        message_id: 1,
                        text,
                        ..
                    },
                ],
            )
            | (
                "Reply",
                [
                    ClientCommand::SendText {
                        reply_to_id: Some(1),
                        text,
                        ..
                    },
                ],
            ) => {
                assert_eq!(text, "keep my text");
            }
            _ => panic!("expected one {action} for the original message"),
        }
    }
}

#[test]
fn lost_receipt_retry_waits_for_connectivity_and_keeps_the_new_composer_text() {
    verify_recovery(conversation(), crangram_client::DeliveryState::Unconfirmed);
}

#[test]
fn the_source_link_and_retry_address_the_restored_row_without_changing_the_draft() {
    let mut snapshot = conversation();
    let msg = &mut snapshot.active_messages[0];
    msg.delivery = crangram_client::DeliveryState::Unconfirmed;
    msg.id = -71;
    msg.reply_preview = Some(crangram_client::ReplyExcerpt {
        text: "Open original".into(),
        source: Some(
            crangram_client::QuoteSource {
                chat: crangram_client::ChatId::Channel(37),
                message_id: Some(42),
                author: "Reading group".into(),
            }
            .into(),
        ),
        todo_item_id: None,
    });
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&log);
    let mut robot = render(snapshot, move |command| {
        if matches!(
            command,
            ClientCommand::OpenQuotedMessage { .. }
                | ClientCommand::RecoverMessage { .. }
                | ClientCommand::SendText { .. }
                | ClientCommand::JumpToMessage { .. }
        ) {
            sink.borrow_mut().push(command);
        }
    });
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    let draft = editor_text(&mut robot);
    robot.find_by_text("Delivery unconfirmed").assert_exists();
    robot.find_by_text("Reading group").assert_exists();
    assert!(robot.find_by_tag("quoted-source--71").click());
    robot.wait_for_idle();
    assert!(robot.find_by_tag("retry-message").click());
    robot.wait_for_idle();
    assert!(matches!(
        log.borrow().as_slice(),
        [
            ClientCommand::OpenQuotedMessage {
                chat: CHAT,
                message_id: -71
            },
            ClientCommand::RecoverMessage {
                chat: CHAT,
                random_id: -71,
                action: crangram_client::MessageRecovery::Retry
            },
        ]
    ));
    assert_eq!(editor_text(&mut robot), draft);
}

#[test]
fn media_lost_receipt_retry_checks_the_file_and_the_newer_draft_on_narrow_screens() {
    verify_recovery(
        recoverable_document(),
        crangram_client::DeliveryState::Unconfirmed,
    );
}

#[test]
fn an_interrupted_upload_has_a_separate_resume_action_and_keeps_the_newer_draft() {
    verify_recovery(
        recoverable_document(),
        crangram_client::DeliveryState::UploadPaused,
    );
}

fn interrupted_video(downloaded: bool) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_messages[0].attachment = Some(crangram_client::MessageAttachment::Video {
        file_name: "holiday.mp4".into(),
        mime_type: "video/mp4".into(),
        size_bytes: 2048,
        duration_secs: 0,
        width: 0,
        height: 0,
        is_gif: false,
        is_round: false,
        thumb_bytes: None,
        downloaded,
        downloading: false,
        spoiler: false,
    });
    snap
}

#[test]
fn a_video_can_resume_after_reconnecting_without_changing_the_draft() {
    verify_recovery(
        interrupted_video(true),
        crangram_client::DeliveryState::UploadPaused,
    );
}

#[test]
fn a_missing_video_cannot_resume_or_export() {
    let mut snap = interrupted_video(false);
    snap.connection = crangram_client::ConnectionStatus::Connected;
    let msg = &mut snap.active_messages[0];
    msg.delivery = crangram_client::DeliveryState::UploadPaused;
    msg.outgoing = true;
    msg.id = -71;
    assert!(!msg.can_save_attachment());
    let mut robot = render(snap, |_| {});
    robot.shell_mut().set_semantics_enabled(true);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_text("holiday.mp4").assert_exists();
    assert!(!robot.find_by_text("Save copy").exists());
    assert!(!robot.find_by_text("Download").exists());
    robot
        .find_by_text("Attach the original file again.")
        .assert_exists();
    let tree = cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("composer");
    let retry = tree.find_by_tag("retry-message").expect("upload");
    assert!(!retry.enabled && !retry.clickable);
}

fn recoverable_document() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_messages[0].attachment = Some(crangram_client::MessageAttachment::Document {
        file_name: "notes.txt".into(),
        mime_type: "text/plain".into(),
        size_bytes: 2048,
        downloaded: true,
        downloading: false,
    });
    snap
}

fn verify_recovery(
    mut snap: crangram_client::AppSnapshot,
    delivery: crangram_client::DeliveryState,
) {
    use crangram_client::{ConnectionStatus, DeliveryState};
    let local_name = match &snap.active_messages[0].attachment {
        Some(
            crangram_client::MessageAttachment::Document { file_name, .. }
            | crangram_client::MessageAttachment::Video { file_name, .. },
        ) => Some(file_name.clone()),
        _ => None,
    };
    if snap.active_messages[0].attachment.is_some() {
        snap.active_messages[0].outgoing = true;
    }
    snap.connection = ConnectionStatus::Disconnected;
    let msg = &mut snap.active_messages[0];
    msg.delivery = delivery;
    msg.id = -71;
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&submitted);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::RecoverMessage {
            chat,
            random_id,
            action: crangram_client::MessageRecovery::Retry,
        } = cmd
        {
            sink.borrow_mut().push((chat, random_id));
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, observer, None);
    if let Some(file_name) = local_name {
        robot.set_viewport(320, 640);
        robot.wait_for_motion();
        robot.find_by_text(&file_name).assert_exists();
        let action = robot
            .find_by_text("Save copy")
            .bounds()
            .expect("file action");
        let card = robot
            .find_by_tag("document-card--71")
            .bounds()
            .expect("document");
        assert!(action.x >= card.x && action.x + action.width <= card.x + card.width);
        assert!(action.y >= card.y && action.y + action.height <= card.y + card.height);
    }
    if delivery == DeliveryState::UploadPaused {
        robot.find_by_text("Upload interrupted").assert_exists();
        robot.find_by_text("Resume upload").assert_exists();
        assert!(!robot.find_by_text("Delivery unconfirmed").exists());
        assert!(robot.find_by_tag("dismiss-message").click());
        robot.wait_for_motion();
        robot
            .find_by_text("Discard this upload and remove the local copy?")
            .assert_exists();
        assert!(robot.find_by_tag("keep-message").click());
        robot.wait_for_motion();
    } else {
        robot.find_by_text("Delivery unconfirmed").assert_exists();
    }
    robot.find_by_text("Reconnect to retry.").assert_exists();
    let draft = editor_text(&mut robot);
    let enabled = |robot: &mut Robot| {
        let tree =
            cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("screen");
        let button = tree.find_by_tag("retry-message").expect("retry");
        assert_eq!(button.enabled, button.clickable);
        button.enabled
    };
    assert!(!enabled(&mut robot));
    let mut connected = updates.value();
    connected.connection = ConnectionStatus::Connected;
    connected.dialogs[0].can_post = false;
    updates.set(connected);
    robot.wait_for_motion();
    assert!(!enabled(&mut robot));
    assert!(!robot.find_by_text("Reconnect to retry.").exists());
    robot
        .find_by_text("You cannot send messages here.")
        .assert_exists();
    let mut writable = updates.value();
    writable.dialogs[0].can_post = true;
    updates.set(writable);
    robot.wait_for_motion();
    assert!(enabled(&mut robot));
    assert!(
        !robot
            .find_by_text("You cannot send messages here.")
            .exists()
    );
    assert!(submitted.borrow().is_empty());
    assert!(robot.find_by_tag("retry-message").click());
    robot.wait_for_motion();
    assert_eq!(submitted.borrow().as_slice(), &[(CHAT, -71)]);
    let mut pending = updates.value();
    pending.active_messages[0].delivery = DeliveryState::Pending;
    updates.set(pending);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("retry-message").exists());
    assert_eq!(editor_text(&mut robot), draft);
}

#[test]
fn lost_receipt_dismissal_requires_confirmation_even_offline() {
    use crangram_client::{ConnectionStatus, DeliveryState, MessageRecovery};
    let mut snap = conversation();
    snap.connection = ConnectionStatus::Disconnected;
    let msg = &mut snap.active_messages[0];
    msg.delivery = DeliveryState::Unconfirmed;
    msg.id = -73;
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::RecoverMessage {
            chat,
            random_id,
            action,
        } = cmd
        {
            sink.borrow_mut().push((chat, random_id, action));
        }
    });
    let mut robot = support::render_commands(snap, observer, None);
    for tag in [
        "dismiss-message",
        "keep-message",
        "dismiss-message",
        "remove-local-message",
    ] {
        assert!(actions.borrow().is_empty());
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert_eq!(
        actions.borrow().as_slice(),
        &[(CHAT, -73, MessageRecovery::Dismiss)]
    );
}

#[test]
fn copying_a_labeled_link_does_not_rewrite_the_message_for_editing() {
    use crangram_client::{TextSpan, TextStyleKind};
    let mut snapshot = conversation();
    let m = &mut snapshot.active_messages[0];
    m.text = "Read the map".into();
    m.entities = vec![TextSpan {
        start: 9,
        end: 12,
        kind: TextStyleKind::Link("https://example.org/map".into()),
    }];
    assert_eq!(
        m.clipboard_text().as_deref(),
        Some("Read the map (https://example.org/map)")
    );
    m.protected = true;
    assert!(m.clipboard_text().is_none());
    m.protected = false;
    let mut robot = render(snapshot, |_| {});
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Copy").click());
    robot.wait_for_motion();
    assert_eq!(
        robot
            .shell_mut()
            .app_context()
            .enter(cranpose::clipboard_session::clipboard_read_text)
            .as_deref(),
        Some("Read the map (https://example.org/map)")
    );
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Edit").click());
    robot.wait_for_motion();
    assert_eq!(editor_text(&mut robot), "Read the map");
}

#[test]
fn a_live_protection_change_dismisses_forwarding_and_rechecks_selection() {
    let mut snap = conversation();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Forward").click());
    robot.wait_for_motion();
    robot.find_by_tag("forward-search").assert_exists();
    snap.active_messages[0].protected = true;
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("forward-search").exists());
    snap.active_messages[0].protected = false;
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("forward-search").exists());
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Select").click());
    robot.wait_for_motion();
    robot.find_by_tag("selection-copy").assert_exists();
    robot.find_by_tag("selection-forward").assert_exists();
    snap.active_messages[0].protected = true;
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("selection-copy").exists());
    assert!(!robot.find_by_tag("selection-forward").exists());
    snap.active_messages.clear();
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("selection-bar").exists());
}

fn choose_quote_destination() -> (Robot, Rc<RefCell<Vec<ClientCommand>>>) {
    use crangram_client::ChatId;

    let mut snap = conversation();
    "🦀 цитата конце".clone_into(&mut snap.active_messages[0].text);
    let mut destination = snap.dialogs[0].clone();
    destination.id = ChatId::User(88);
    destination.title = "Study group".into();
    let mut readonly = destination.clone();
    readonly.id = ChatId::Channel(89);
    readonly.title = "Announcements".into();
    readonly.can_post = false;
    snap.dialogs.extend([destination, readonly]);
    let log = Rc::new(RefCell::new(Vec::new()));
    let commands = Rc::clone(&log);
    let mut robot = render(snap, move |cmd| commands.borrow_mut().push(cmd));
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    selection::hold_message(&mut robot, "🦀 цитата конце");
    robot.find_by_text("Quote").assert_exists();
    if !robot.find_by_text("Reply in…").exists() {
        assert!(robot.find_by_text("›").click());
        robot.wait_for_motion();
    }
    let action = robot
        .find_by_text("Reply in…")
        .bounds()
        .expect("quote in another chat");
    assert!(
        action.x >= 0.0 && action.x + action.width <= 320.0,
        "{action:?}"
    );
    assert!(robot.find_by_text("Reply in…").click());
    robot.wait_for_motion();
    robot.find_by_tag("quote-dialog").assert_exists();
    assert!(!robot.find_by_text("Announcements").exists());
    assert!(robot.find_by_tag("forward-search").click());
    assert!(robot.shell_mut().on_paste("study"));
    robot.wait_for_motion();
    assert!(robot.find_by_text("Study group").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("forward-hide-author").exists());
    (robot, log)
}

#[test]
fn reply_in_another_chat_opens_a_composer_without_sending_anything() {
    let (mut robot, log) = choose_quote_destination();
    assert!(robot.find_by_tag("compose-quote").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("quote-dialog").exists());
    let commands = log.borrow();
    let mut replies = commands.iter().filter(|cmd| {
        matches!(
            cmd,
            ClientCommand::ComposeQuotedReply { .. }
                | ClientCommand::ReplyInChat { .. }
                | ClientCommand::SendText { .. }
        )
    });
    let Some(ClientCommand::ComposeQuotedReply {
        selection,
        destination,
    }) = replies.next()
    else {
        panic!("expected a draft");
    };
    assert_eq!(*destination, crangram_client::ChatId::User(88));
    assert_eq!(selection.source, CHAT);
    assert_eq!(selection.excerpt.text(), "цитата");
    assert!(replies.next().is_none());
}

#[test]
fn quoting_in_another_chat_keeps_the_composer_draft() {
    use crangram_client::ChatId;
    let (mut robot, log) = choose_quote_destination();
    assert!(robot.find_by_tag("quote-response").click());
    assert!(robot.shell_mut().on_paste("A different reply"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("quote-change-chat").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Study group").click());
    robot.wait_for_motion();
    robot.find_by_text("A different reply").assert_exists();
    assert!(robot.find_by_tag("send-quote").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("quote-dialog").exists());
    assert_eq!(editor_text(&mut robot), DRAFT);
    let commands = log.borrow();
    let mut selection_commands = commands.iter().filter(|cmd| {
        matches!(
            cmd,
            ClientCommand::ReplyInChat { .. }
                | ClientCommand::SendText { .. }
                | ClientCommand::ForwardMessage { .. }
                | ClientCommand::ForwardMessages { .. }
                | ClientCommand::ForwardBatch(_)
        )
    });
    let Some(ClientCommand::ReplyInChat {
        destination,
        selection,
        response,
    }) = selection_commands.next()
    else {
        panic!("missing cross-chat reply")
    };
    assert_eq!(*destination, ChatId::User(88));
    assert_eq!(selection.source, CHAT);
    assert_eq!(selection.message_id, 1);
    assert_eq!(selection.excerpt.text(), "цитата");
    assert_eq!(selection.excerpt.offset(), 3);
    assert_eq!(response.text, "A different reply");
    assert!(selection_commands.next().is_none());
}

fn synced_excerpt() -> crangram_client::AttachmentReply {
    crangram_client::AttachmentReply {
        message_id: 1,
        quote: crangram_client::MessageQuote::selected(
            "🦀 blue",
            &[],
            "🦀 ".len(),
            "🦀 blue".len(),
        ),
    }
}

#[test]
fn a_remote_cross_chat_quote_never_targets_the_local_message_with_the_same_id() {
    let selection = crangram_client::SelectedQuote {
        source: crangram_client::ChatId::User(2),
        message_id: 1,
        excerpt: synced_excerpt().quote.expect("quote"),
    };
    let mut snap = conversation();
    let mut source = snap.dialogs[0].clone();
    source.id = selection.source;
    source.title = "Other chat".into();
    source.draft = None;
    snap.dialogs.push(source);
    let server = coroflow::MutableStateFlow::new(snap.clone());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let observed = Rc::clone(&commands);
    let expected = selection.clone();
    let observer = crangram_ui::PreviewCommands::new(move |cmd| match cmd {
        ClientCommand::OpenDraftQuote { target, selection } => {
            assert_eq!(selection, expected);
            assert_eq!(target.chat, CHAT);
            observed.borrow_mut().push("open");
        }
        ClientCommand::SendDraftQuote {
            target,
            selection,
            response,
            ..
        } => {
            assert_eq!(selection, expected);
            assert_eq!(target.chat, CHAT);
            assert_eq!(response.text, DRAFT);
            observed.borrow_mut().push("send");
        }
        ClientCommand::SetDraftReply { target, reply } => {
            assert_eq!(target.chat, CHAT);
            assert_eq!(reply, None);
            observed.borrow_mut().push("cancel");
        }
        ClientCommand::SendText { .. } | ClientCommand::JumpToMessage { .. } => {
            panic!("wrong source")
        }
        _ => {}
    })
    .with_snapshots(server.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snap, observer, Some(Rc::clone(&time)));
    for quote in [Some(selection.clone()), None, Some(selection)] {
        let mut state = server.value();
        let present = quote.is_some();
        state.active_draft_external = quote;
        server.set(state);
        time.advance_until_idle();
        robot.wait_for_motion();
        assert_eq!(robot.find_by_text("Quoting Other chat").exists(), present);
        robot.find_by_tag("composer-attach-btn").assert_exists();
        if !present {
            continue;
        }
        robot.find_by_text("blue").assert_exists();
        assert_eq!(editor_text(&mut robot), DRAFT);
        if commands.borrow().is_empty() {
            assert!(robot.find_by_tag("composer-reply-source").click());
            assert!(robot.find_by_tag("dismiss-composer-mode").click());
            robot.wait_for_motion();
            assert_eq!(editor_text(&mut robot), DRAFT);
        } else {
            assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
        }
    }
    assert_eq!(commands.borrow().as_slice(), ["open", "cancel", "send"]);
}

#[test]
fn a_restored_spoiler_stays_hidden_in_the_reply_banner() {
    let mut snap = conversation();
    let text = "the answer";
    let quote = crangram_client::MessageQuote::selected(
        text,
        &[crangram_client::TextSpan {
            start: 4,
            end: text.len(),
            kind: crangram_client::TextStyleKind::Spoiler,
        }],
        0,
        text.len(),
    )
    .expect("formatted selection");
    snap.active_draft_reply = Some(crangram_client::AttachmentReply {
        message_id: 1,
        quote: Some(quote.clone()),
    });
    let sent = Rc::new(std::cell::Cell::new(false));
    let result = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SendText {
            quote: selection, ..
        } = cmd
        {
            assert_eq!(selection.as_ref(), Some(&quote));
            result.set(true);
        }
    });
    robot.wait_for_motion();
    robot.find_by_text("the ••••••").assert_exists();
    assert!(!robot.find_by_text(text).exists());
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert!(sent.get());
}

#[test]
fn a_restored_quote_survives_edit_mode_and_sends_the_original_excerpt() {
    let mut snap = conversation();
    snap.active_messages[0].text = "🦀 blue".into();
    snap.active_draft_reply = Some(synced_excerpt());
    let sent = Rc::new(std::cell::Cell::new(false));
    let record = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| match cmd {
        ClientCommand::SetDraftReply { .. } => panic!("restoration echoed to Telegram"),
        ClientCommand::SendText {
            reply_to_id,
            quote,
            text,
            ..
        } => {
            assert_eq!(reply_to_id, Some(1));
            assert_eq!(quote, synced_excerpt().quote);
            assert_eq!(text, DRAFT);
            record.set(true);
        }
        _ => {}
    });
    robot.wait_for_motion();
    robot.find_by_text("Quoting").assert_exists();
    choose_action(&mut robot, "Edit");
    robot.find_by_text("Editing").assert_exists();
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    robot.find_by_text("Quoting").assert_exists();
    assert_eq!(editor_text(&mut robot), DRAFT);
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert!(sent.get());
    assert!(!robot.find_by_text("Quoting").exists());
}

#[test]
fn remote_quote_changes_do_not_echo_and_explicit_cancel_only_clears_the_reply() {
    let snap = conversation();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let saves = Rc::new(RefCell::new(Vec::new()));
    let write = Rc::clone(&saves);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| match cmd {
        ClientCommand::SetDraftReply { target, reply } => {
            assert_eq!((target.chat, target.topic_id), (CHAT, None));
            write.borrow_mut().push(reply);
        }
        ClientCommand::SaveDraft { .. } | ClientCommand::SendTyping { .. } => {
            panic!("unexpected edit")
        }
        _ => {}
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snap, observer, Some(Rc::clone(&time)));
    for reply in [Some(synced_excerpt()), None, Some(synced_excerpt())] {
        let mut state = updates.value();
        let expected = reply.is_some();
        state.active_draft_reply = reply;
        updates.set(state);
        time.advance_until_idle();
        robot.wait_for_motion();
        assert_eq!(robot.find_by_text("Quoting").exists(), expected);
        robot.find_by_text(DRAFT).assert_exists();
        assert!(saves.borrow().is_empty());
    }
    assert!(robot.find_by_tag("dismiss-composer-mode").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Quoting").exists());
    assert_eq!(saves.borrow().as_slice(), [None]);
    assert_eq!(editor_text(&mut robot), DRAFT);
}

#[test]
fn a_lost_document_source_has_no_download_or_retry_until_a_receipt_arrives() {
    use crangram_client::{ConnectionStatus, DeliveryState, MessageAttachment};
    let mut snap = conversation();
    snap.connection = ConnectionStatus::Connected;
    let msg = &mut snap.active_messages[0];
    msg.delivery = DeliveryState::Unconfirmed;
    msg.id = -72;
    msg.text.clear();
    msg.attachment = Some(MessageAttachment::Document {
        file_name: "notes.md".into(),
        mime_type: "text/markdown".into(),
        size_bytes: 2048,
        downloaded: false,
        downloading: false,
    });
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer =
        crangram_ui::PreviewCommands::new(|_| {}).with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, observer, None);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_text("notes.md").assert_exists();
    assert!(!robot.find_by_text("Download").exists());
    assert!(!robot.find_by_text("Save copy").exists());
    assert!(!robot.find_by_tag("document-read-md--72").exists());
    robot
        .find_by_text("Original file unavailable")
        .assert_exists();
    let tree = cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("screen");
    let card = tree.find_by_tag("document-card--72").expect("card");
    assert!(!card.clickable);
    let button = tree.find_by_tag("retry-message").expect("retry");
    assert!(!button.enabled && !button.clickable);
    assert!(robot.find_by_tag("dismiss-message").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("keep-message").click());
    robot.wait_for_motion();
    let mut resolved = updates.value();
    resolved.active_messages[0].delivery = DeliveryState::Sent;
    resolved.active_messages[0].id = 91;
    updates.set(resolved);
    robot.wait_for_motion();
    robot.find_by_text("Download").assert_exists();
    assert!(!robot.find_by_tag("retry-message").exists());
    assert!(!robot.find_by_text("Original file unavailable").exists());
}
