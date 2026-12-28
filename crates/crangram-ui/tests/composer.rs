//! Exercises the chat composer through the same input events used by the app.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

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
            id,
            title: name.into(),
            top_message: id,
            unread_count: 0,
            pinned: false,
            closed: false,
            draft: Some(name.to_owned()),
        })
        .collect();
    snap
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
fn switching_topics_flushes_the_original_field_and_never_writes_the_parent_draft() {
    let snap = forum();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let server = updates.clone();
    let saved = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&saved);
    let observer = crangram_ui::PreviewCommands::new(move |command| match command {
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
                state
            });
        }
        _ => {}
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut robot = support::render_commands(snap, observer, Some(Rc::clone(&time)));
    assert_eq!(editor_text(&mut robot), "First");
    assert!(robot.shell_mut().on_paste(" topic\n "));
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("forum-topic-61").click());
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(editor_text(&mut robot), "Second");
    assert_eq!(
        saved.borrow().as_slice(),
        [(42, "First topic\n ".to_string())]
    );
    assert!(robot.shell_mut().on_paste(" topic"));
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("forum-topic-42").click());
    time.run_current();
    robot.wait_for_motion();
    time.advance_until_idle();
    robot.wait_for_motion();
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
    assert!(robot.find_by_tag("forum-topic-61").click());
    robot.wait_for_motion();
    assert_eq!(updates.value().active_forum_topic_id, Some(61));
    let mut state = updates.value();
    state.scheduled_send = ScheduledSend::Confirmed;
    updates.set(state);
    robot.wait_for_motion();
    assert_eq!(editor_text(&mut robot), "First");
    assert!(!robot.find_by_tag("composer-scheduled-banner").exists());
}
