//! Public CranGram screens with offline Telegram snapshots and recorded commands.

#![cfg(feature = "preview")]
#[path = "support/scheduled.rs"]
mod scheduled;
mod support;
use std::{cell::RefCell, rc::Rc, sync::Arc};

use crangram_client::{
    AppSnapshot, ChatId, ClientCommand, OutboxStatus, ScheduleDate, ScheduledAction, ScheduledId,
    SendDeliveryMode, schedule_now,
};
use cranpose::prelude::ImeAction;
use scheduled::{queue, record, tap};
use support::{CHAT, conversation, render};

#[test]
fn composer_opens_the_active_cloud_queue() {
    let (mut robot, actions) = record(conversation());
    tap(&mut robot, "composer-attach-btn");
    assert!(!robot.find_by_tag("composer-when-online").exists());
    tap(&mut robot, "composer-outbox");
    assert_eq!(actions.borrow().as_slice(), [ScheduledAction::Open]);
}

#[test]
fn a_local_upload_is_separate_from_a_server_message_with_the_same_number() {
    let mut snap = queue(OutboxStatus::Ready);
    let upload = crangram_client::ScheduledUpload {
        random_id: 42,
        topic_id: None,
        file_name: "Slides.pdf".into(),
        date: ScheduleDate::WhenOnline,
        repeat: None,
    };
    Arc::make_mut(snap.outbox.as_mut().expect("queue"))
        .uploads
        .push(upload.clone());
    let (mut robot, actions) = record(snap);
    robot.find_by_text("Slides.pdf").assert_exists();
    tap(&mut robot, "scheduled-upload-remove");
    assert!(actions.borrow().is_empty());
    tap(&mut robot, "scheduled-upload-confirm-remove");
    assert_eq!(
        actions.borrow().as_slice(),
        [ScheduledAction::DiscardUpload(upload)]
    );
}

#[test]
fn secret_chats_do_not_offer_scheduling() {
    let mut secret = conversation();
    let chat = ChatId::Secret(5);
    secret.active_chat = Some(chat);
    secret.dialogs[0].id = chat;
    secret.dialogs[0].is_secret = true;
    let (mut robot, _) = record(secret);
    tap(&mut robot, "composer-attach-btn");
    for tag in [
        "composer-outbox",
        "composer-pick-date",
        "composer-schedule-1h",
    ] {
        assert!(!robot.find_by_tag(tag).exists());
    }
}

#[test]
fn send_now_and_delete_require_confirmation_in_the_correct_queue() {
    let reviewed = scheduled::original(&queue(OutboxStatus::Ready));
    for (tag, expected) in [
        (
            "scheduled-send-42",
            ScheduledAction::SendNow(reviewed.clone()),
        ),
        ("scheduled-delete-42", ScheduledAction::Delete(reviewed)),
    ] {
        let (mut robot, actions) = record(queue(OutboxStatus::Ready));
        robot.find_by_text("Check the report").assert_exists();
        tap(&mut robot, tag);
        tap(&mut robot, "scheduled-cancel");
        assert!(actions.borrow().is_empty());
        tap(&mut robot, tag);
        tap(&mut robot, "scheduled-confirm");
        assert_eq!(actions.borrow().as_slice(), [expected]);
    }
}

#[test]
fn busy_queues_cannot_issue_writes() {
    let (mut robot, actions) = record(queue(OutboxStatus::Updating(ScheduledId(42))));
    assert!(!robot.find_by_tag("scheduled-send-42").exists());
    assert!(actions.borrow().is_empty());
}

#[test]
fn failed_queues_offer_refresh_and_block_deletion() {
    let (mut robot, actions) = record(queue(OutboxStatus::Failed("Connection lost".into())));
    robot.find_by_text("Connection lost").assert_exists();
    assert!(!robot.find_by_tag("scheduled-delete-42").exists());
    tap(&mut robot, "scheduled-refresh");
    assert_eq!(actions.borrow().as_slice(), [ScheduledAction::Refresh]);
}

#[test]
fn editing_delivery_uses_the_existing_timestamp_and_preserves_the_queue_id() {
    use cranpose::liquid::CalendarDate;
    let year =
        CalendarDate::from_unix_days(cranpose_services::utc_to_local_secs(schedule_now()) / 86_400)
            .year
            + 1;
    let january = |day| {
        i32::try_from(
            cranpose_services::resolve_local_time(
                CalendarDate::new(year, 1, day)
                    .expect("January")
                    .unix_days()
                    * 86_400
                    + 12 * 3600,
            )
            .unix_secs(),
        )
        .expect("Telegram date")
    };
    let mut snap = queue(OutboxStatus::Ready);
    Arc::make_mut(snap.outbox.as_mut().expect("queue")).messages[0].date =
        ScheduleDate::At(january(1));
    let original = scheduled::original(&snap);
    let (mut robot, actions) = record(snap);
    tap(&mut robot, "scheduled-edit-42");
    robot.find_by_tag("schedule-date").assert_exists();
    assert!(robot.find_by_text("15").click());
    robot.wait_for_motion();
    tap(&mut robot, "schedule-next");
    robot.find_by_tag("schedule-time").assert_exists();
    tap(&mut robot, "schedule-apply");
    assert_eq!(
        actions.borrow().as_slice(),
        [ScheduledAction::Reschedule(original, january(15))]
    );
}

#[test]
fn composer_calendar_stages_a_time_until_send() {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(conversation(), move |cmd| {
        if let ClientCommand::SendText {
            chat,
            delivery_mode,
            ..
        } = cmd
        {
            assert_eq!(chat, CHAT);
            sink.borrow_mut().push(delivery_mode);
        }
    });
    tap(&mut robot, "composer-attach-btn");
    tap(&mut robot, "composer-pick-date");
    tap(&mut robot, "schedule-dismiss");
    assert!(!robot.find_by_tag("composer-scheduled-banner").exists());
    tap(&mut robot, "composer-attach-btn");
    let start = schedule_now();
    tap(&mut robot, "composer-pick-date");
    tap(&mut robot, "schedule-next");
    tap(&mut robot, "schedule-apply");
    robot
        .find_by_tag("composer-scheduled-banner")
        .assert_exists();
    assert!(sent.borrow().is_empty());
    tap(&mut robot, "composer");
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert!(
        matches!(sent.borrow().as_slice(),[SendDeliveryMode::Scheduled(at)] if i64::from(*at)>start && at%60==0)
    );
}

fn publish_status(
    updates: &coroflow::MutableStateFlow<AppSnapshot>,
    status: crangram_client::ScheduledSend,
) {
    updates.update(|snap| {
        let mut next = snap.clone();
        next.scheduled_send = status;
        next
    });
}

#[test]
fn retyping_the_same_words_while_scheduling_keeps_the_new_draft() {
    use crangram_client::ScheduledSend;
    use cranpose::prelude::{Key, KeyEvent};
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let server = updates.clone();
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::SendText { .. } = cmd {
            publish_status(&server, ScheduledSend::Pending);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, observer, None);
    tap(&mut robot, "composer-attach-btn");
    tap(&mut robot, "composer-schedule-1h");
    tap(&mut robot, "composer");
    let text = "Keep me";
    assert!(robot.shell_mut().on_paste(text));
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_set_selection(0, text.len()));
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Backspace, ""))
    );
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste(text));
    robot.wait_for_motion();
    publish_status(&updates, ScheduledSend::Confirmed);
    robot.wait_for_motion();
    robot.find_by_text(text).assert_exists();
    assert!(!robot.find_by_tag("composer-scheduled-banner").exists());
}

#[test]
fn failed_submission_keeps_the_draft_and_pending_send_blocks_duplicate_submits() {
    use crangram_client::ScheduledSend;
    let mut snap = conversation();
    snap.dialogs[0].draft = None;
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let server = updates.clone();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::SendText { text, .. } = cmd {
            sink.borrow_mut().push(text);
            publish_status(&server, ScheduledSend::Pending);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap, observer, None);
    tap(&mut robot, "composer-attach-btn");
    tap(&mut robot, "composer-schedule-1h");
    tap(&mut robot, "composer");
    assert!(robot.shell_mut().on_paste("first draft"));
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    robot.find_by_text("Waiting for Telegram…").assert_exists();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert_eq!(sent.borrow().len(), 1);
    publish_status(&updates, ScheduledSend::Failed);
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert_eq!(sent.borrow().as_slice(), ["first draft", "first draft"]);
    assert!(robot.shell_mut().on_paste(" with edits"));
    robot.wait_for_motion();
    publish_status(&updates, ScheduledSend::Confirmed);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("composer-scheduled-banner").exists());
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert_eq!(
        sent.borrow().last().map(String::as_str),
        Some("first draft with edits")
    );
}

#[test]
fn server_edit_dismisses_a_stale_delete_confirmation() {
    let snap = queue(OutboxStatus::Ready);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::Scheduled(_, ScheduledAction::Delete(_))
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    tap(&mut robot, "scheduled-delete-42");
    robot.find_by_tag("scheduled-confirm").assert_exists();
    let mut edited = snap.clone();
    Arc::make_mut(edited.outbox.as_mut().expect("queue")).messages[0].text =
        "Changed elsewhere".into();
    updates.set(edited);
    robot.wait_for_motion();
    robot.find_by_text("Changed elsewhere").assert_exists();
    assert!(!robot.find_by_tag("scheduled-confirm").exists());
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("scheduled-confirm").exists());
}

#[test]
fn offline_user_can_receive_text_on_return() {
    let mut snap = conversation();
    snap.can_send_when_online = true;
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SendText {
            chat,
            delivery_mode,
            ..
        } = cmd
        {
            sink.borrow_mut().push((chat, delivery_mode));
        }
    });
    tap(&mut robot, "composer-attach-btn");
    tap(&mut robot, "composer-when-online");
    robot.find_by_text("Send when online").assert_exists();
    tap(&mut robot, "composer");
    assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
    robot.wait_for_motion();
    assert_eq!(
        sent.borrow().as_slice(),
        [(CHAT, SendDeliveryMode::WhenOnline)]
    );
}

#[test]
fn queued_text_opens_an_editor_instead_of_the_chat_composer() {
    let snap = queue(OutboxStatus::Ready);
    let original = snap.outbox.as_ref().expect("queue").messages[0].clone();
    let (mut robot, actions) = record(snap);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    tap(&mut robot, "scheduled-content-42");
    let _ = robot.find_by_tag("scheduled-save").click();
    robot.wait_for_motion();
    assert!(actions.borrow().is_empty());
    tap(&mut robot, "scheduled-body");
    assert!(robot.shell_mut().on_paste("🦀"));
    robot.wait_for_motion();
    tap(&mut robot, "scheduled-save");
    assert!(
        matches!(actions.borrow().as_slice(),[ScheduledAction::Edit{original:row,text}] if row==&original && text.replace("🦀","")==*original.text && text.contains("🦀"))
    );
}

#[test]
fn a_pending_caption_edit_cannot_be_sent_twice_and_a_rejection_keeps_the_field() {
    let mut snap = queue(OutboxStatus::Ready);
    let row = &mut Arc::make_mut(snap.outbox.as_mut().expect("queue")).messages[0];
    row.repeat_period = Some(7 * 86400);
    row.date = ScheduleDate::WhenOnline;
    row.text = "Photo".into();
    let body = row.body.as_mut().expect("caption");
    body.field = crangram_client::ScheduledField::Caption;
    body.text = "".into();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let server = updates.clone();
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::Scheduled(CHAT, action) = cmd {
            if let ScheduledAction::Edit { original, text } = &action {
                assert_eq!(text, "Only caption");
                assert_eq!(original.id, ScheduledId(42));
                server.set(queue_with_status(
                    &server,
                    OutboxStatus::Updating(original.id),
                ));
            }
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    tap(&mut robot, "scheduled-content-42");
    robot.find_by_text("When online · Weekly").assert_exists();
    tap(&mut robot, "scheduled-body");
    assert!(robot.shell_mut().on_paste("Only caption"));
    robot.wait_for_motion();
    tap(&mut robot, "scheduled-save");
    robot.find_by_text("Waiting for Telegram…").assert_exists();
    let _ = robot.find_by_tag("scheduled-save").click();
    robot.wait_for_motion();
    assert_eq!(actions.borrow().len(), 1);
    updates.set(queue_with_status(
        &updates,
        OutboxStatus::Failed("Rejected".into()),
    ));
    robot.wait_for_motion();
    tap(&mut robot, "scheduled-refresh");
    assert_eq!(actions.borrow().last(), Some(&ScheduledAction::Refresh));
    updates.set(snap.clone());
    robot.wait_for_motion();
    tap(&mut robot, "scheduled-save");
    assert_eq!(actions.borrow().len(), 3);
    Arc::make_mut(snap.outbox.as_mut().expect("queue"))
        .messages
        .clear();
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("scheduled-editor").exists());
}

fn queue_with_status(
    updates: &coroflow::MutableStateFlow<AppSnapshot>,
    status: OutboxStatus,
) -> AppSnapshot {
    let mut next = updates.value();
    Arc::make_mut(next.outbox.as_mut().expect("queue")).status = status;
    next
}

#[test]
fn repeats_are_only_for_premium_fixed_time_schedules() {
    let (mut robot, _) = record(conversation());
    tap(&mut robot, "composer-attach-btn");
    tap(&mut robot, "composer-schedule-1h");
    robot
        .find_by_tag("composer-scheduled-banner")
        .assert_exists();
    assert!(!robot.find_by_tag("composer-repeat").exists());
    drop(robot);
    let mut snap = conversation();
    snap.profile = Some(crangram_client::AccountProfile {
        user_id: 12,
        premium: true,
        ..Default::default()
    });
    snap.can_send_when_online = true;
    let (mut robot, _) = record(snap);
    tap(&mut robot, "composer-attach-btn");
    tap(&mut robot, "composer-when-online");
    robot.find_by_text("Send when online").assert_exists();
    assert!(!robot.find_by_tag("composer-repeat").exists());
}

#[test]
fn weekly_delivery_survives_a_new_time_and_once_removes_only_the_interval() {
    use crangram_client::ScheduleRepeat;
    for once in [false, true] {
        let mut snap = conversation();
        snap.profile = Some(crangram_client::AccountProfile {
            user_id: 12,
            premium: true,
            ..Default::default()
        });
        let sent = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&sent);
        let mut robot = render(snap, move |cmd| {
            if let ClientCommand::SendText { delivery_mode, .. } = cmd {
                sink.borrow_mut().push(delivery_mode);
            }
        });
        tap(&mut robot, "composer-attach-btn");
        tap(&mut robot, "composer-schedule-1h");
        tap(&mut robot, "composer-repeat");
        robot.find_by_text("Monthly (30 days)").assert_exists();
        assert!(robot.find_by_text("Weekly").click());
        robot.wait_for_motion();
        tap(&mut robot, "composer-attach-btn");
        tap(&mut robot, "composer-pick-date");
        tap(&mut robot, "schedule-next");
        tap(&mut robot, "schedule-apply");
        if once {
            tap(&mut robot, "composer-repeat");
            assert!(robot.find_by_text("Once").click());
            robot.wait_for_motion();
        }
        assert!(sent.borrow().is_empty());
        tap(&mut robot, "composer");
        assert!(robot.shell_mut().on_ime_action(ImeAction::Send));
        robot.wait_for_motion();
        let sent = sent.borrow();
        assert_eq!(sent.len(), 1);
        let Some(ScheduleDate::At(at)) = sent[0].schedule_date() else {
            panic!("lost schedule")
        };
        assert!(i64::from(at) > schedule_now());
        assert_eq!(sent[0].repeat(), (!once).then_some(ScheduleRepeat::Weekly));
    }
}

#[test]
fn a_short_screen_can_cancel_the_repeat_picker_without_changing_delivery() {
    let mut snap = conversation();
    snap.profile = Some(crangram_client::AccountProfile {
        user_id: 12,
        premium: true,
        ..Default::default()
    });
    let (mut robot, actions) = record(snap);
    tap(&mut robot, "composer-attach-btn");
    tap(&mut robot, "composer-schedule-1h");
    robot.set_viewport(320, 480);
    robot.wait_for_motion();
    tap(&mut robot, "composer-repeat");
    let cancel = robot.find_by_tag("repeat-cancel").bounds().expect("Cancel");
    assert!(
        cancel.y >= 0.0 && cancel.y + cancel.height <= 480.0,
        "{cancel:?}"
    );
    tap(&mut robot, "repeat-cancel");
    assert!(!robot.find_by_tag("schedule-repeat").exists());
    robot
        .find_by_tag("composer-scheduled-banner")
        .assert_exists();
    assert!(actions.borrow().is_empty());
}

#[test]
fn the_saved_messages_picker_and_outbox_identify_reminders_by_account() {
    let ChatId::User(owner) = CHAT else {
        panic!("private fixture")
    };
    let profile = crangram_client::AccountProfile {
        user_id: owner,
        ..Default::default()
    };
    let mut snap = conversation();
    snap.profile = Some(profile.clone());
    let (mut robot, actions) = record(snap);
    tap(&mut robot, "composer-attach-btn");
    robot.find_by_text("Set reminder").assert_exists();
    robot.find_by_text("Reminders").assert_exists();
    tap(&mut robot, "composer-outbox");
    assert_eq!(actions.borrow().as_slice(), [ScheduledAction::Open]);
    drop(robot);
    let mut snap = queue(OutboxStatus::Ready);
    snap.profile = Some(profile);
    let (mut robot, _) = record(snap);
    robot.find_by_text("Reminders").assert_exists();
    assert!(!robot.find_by_text("Scheduled").exists());
}

#[test]
fn interrupted_scheduled_edits_require_a_decision_on_the_original_queue_item() {
    use crangram_client::ScheduledRecovery;
    let mut snap = queue(OutboxStatus::Ready);
    let row = &mut Arc::make_mut(snap.outbox.as_mut().expect("queue")).messages[0];
    row.body.as_mut().expect("body").recovery = Some(ScheduledRecovery::Resume("Revised".into()));
    let (mut robot, actions) = record(snap);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_text("Resume edit").assert_exists();
    tap(&mut robot, "scheduled-content-42");
    robot.find_by_text("Revised").assert_exists();
    assert!(actions.borrow().is_empty());
    tap(&mut robot, "scheduled-save");
    assert!(
        matches!(actions.borrow().as_slice(),[ScheduledAction::Edit{original,text}] if original.id==ScheduledId(42)&&text=="Revised"&&original.text.as_ref()=="Check the report")
    );
}

#[test]
fn changed_scheduled_messages_allow_only_copy_or_confirmed_local_discard_of_the_edit() {
    use crangram_client::ScheduledRecovery;
    let mut snap = queue(OutboxStatus::Ready);
    let row = &mut Arc::make_mut(snap.outbox.as_mut().expect("queue")).messages[0];
    row.body.as_mut().expect("body").recovery = Some(ScheduledRecovery::Changed("Revised".into()));
    let original = row.clone();
    let (mut robot, actions) = record(snap);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    robot.find_by_tag("scheduled-copy-42").assert_exists();
    assert!(!robot.find_by_tag("scheduled-content-42").exists());
    tap(&mut robot, "scheduled-discard-42");
    tap(&mut robot, "scheduled-cancel");
    assert!(actions.borrow().is_empty());
    tap(&mut robot, "scheduled-discard-42");
    robot.find_by_text("Discard edit").assert_exists();
    tap(&mut robot, "scheduled-confirm");
    assert_eq!(
        actions.borrow().as_slice(),
        [ScheduledAction::DiscardEdit(original)]
    );
}

fn premium_queue() -> AppSnapshot {
    let mut snap = queue(OutboxStatus::Ready);
    snap.profile = Some(crangram_client::AccountProfile {
        user_id: 12,
        premium: true,
        ..Default::default()
    });
    snap
}

#[test]
fn queued_repeat_change_requires_confirmation_and_supports_cancel() {
    let (mut robot, actions) = record(premium_queue());
    tap(&mut robot, "scheduled-repeat-42");
    tap(&mut robot, "repeat-cancel");
    tap(&mut robot, "scheduled-repeat-42");
    assert!(robot.find_by_text("Weekly").click());
    robot.wait_for_motion();
    tap(&mut robot, "scheduled-cancel");
    assert!(actions.borrow().is_empty());
}

#[test]
fn queued_repeat_updates_the_selected_message_without_rescheduling_it() {
    use crangram_client::ScheduleRepeat::{Daily, Weekly};
    for (current, label, every) in [
        (None, "Weekly", Some(Weekly)),
        (Some(Weekly), "Daily", Some(Daily)),
        (Some(Daily), "Once", None),
    ] {
        let mut snap = premium_queue();
        let original = &mut Arc::make_mut(snap.outbox.as_mut().expect("queue")).messages[0];
        original.repeat_period = current.map(crangram_client::ScheduleRepeat::seconds);
        let expected = ScheduledAction::SetRepeat {
            original: original.clone(),
            every,
        };
        let (mut robot, actions) = record(snap);
        tap(&mut robot, "scheduled-repeat-42");
        assert!(robot.find_by_text(label).click());
        robot.wait_for_motion();
        assert!(actions.borrow().is_empty());
        if every.is_none() {
            robot.find_by_text("Stop repeating").assert_exists();
        }
        tap(&mut robot, "scheduled-confirm");
        assert_eq!(actions.borrow().as_slice(), [expected]);
    }
}

#[test]
fn queued_repeat_ignores_the_current_choice_and_hides_ineligible_actions() {
    let mut album = premium_queue();
    Arc::make_mut(album.outbox.as_mut().expect("queue")).messages[0].album_id = Some(7);
    let mut online = premium_queue();
    Arc::make_mut(online.outbox.as_mut().expect("queue")).messages[0].date =
        ScheduleDate::WhenOnline;
    let mut recovery = premium_queue();
    Arc::make_mut(recovery.outbox.as_mut().expect("queue")).messages[0]
        .body
        .as_mut()
        .expect("body")
        .recovery = Some(crangram_client::ScheduledRecovery::Resume("Local".into()));
    for snap in [album, online, recovery, queue(OutboxStatus::Ready)] {
        let (mut robot, _) = record(snap);
        assert!(!robot.find_by_tag("scheduled-repeat-42").exists());
    }
    let (mut robot, actions) = record(premium_queue());
    tap(&mut robot, "scheduled-repeat-42");
    assert!(robot.find_by_text("Once").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("scheduled-confirm").exists());
    assert!(actions.borrow().is_empty());
}

#[test]
fn queued_repeat_confirmation_invalidates_when_the_server_changes_the_message() {
    let snap = premium_queue();
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let observer = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::Scheduled(_, ScheduledAction::SetRepeat { .. })
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    tap(&mut robot, "scheduled-repeat-42");
    assert!(robot.find_by_text("Weekly").click());
    robot.wait_for_motion();
    robot.find_by_tag("scheduled-confirm").assert_exists();
    let mut next = snap;
    Arc::make_mut(next.outbox.as_mut().expect("queue")).messages[0].text =
        "Edited elsewhere".into();
    updates.set(next);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("scheduled-confirm").exists());
    robot.find_by_text("Edited elsewhere").assert_exists();
}

#[test]
fn queued_repeat_keeps_the_last_message_in_view_after_leaving_the_picker() {
    let mut snap = premium_queue();
    let queue = Arc::make_mut(snap.outbox.as_mut().expect("schedule"));
    let template = queue.messages[0].clone();
    queue.messages = (1..=20)
        .map(|id| crangram_client::ScheduledMessage {
            id: ScheduledId(id),
            text: format!("Reminder number {id}").into(),
            ..template.clone()
        })
        .collect();
    let (mut robot, actions) = record(snap);
    robot.set_viewport(320, 480);
    robot.wait_for_motion();
    let list = robot
        .find_by_tag("scheduled-outbox")
        .bounds()
        .expect("outbox");
    let x = list.x + list.width / 2.0;
    for _ in 1..=20 {
        if robot
            .find_by_tag("scheduled-repeat-20")
            .center()
            .is_some_and(|point| point.y < list.y + list.height * 0.9 && point.y > list.y)
        {
            break;
        }
        robot.mouse_move(x, list.y + list.height / 2.0);
        robot.shell_mut().pointer_scrolled(0.0, -list.height / 2.0);
        robot.wait_for_motion();
    }
    tap(&mut robot, "scheduled-repeat-20");
    assert!(robot.find_by_text("Daily").click());
    robot.wait_for_motion();
    let confirm = robot
        .find_by_tag("scheduled-confirm")
        .bounds()
        .expect("last item confirmation");
    assert!(confirm.y >= list.y && confirm.y + confirm.height <= list.y + list.height);
    tap(&mut robot, "scheduled-confirm");
    assert!(
        matches!(actions.borrow().as_slice(), [ScheduledAction::SetRepeat { original, .. }] if original.id == ScheduledId(20))
    );
}

#[test]
fn a_remote_edit_keeps_typing_and_requires_review_before_saving_the_latest_version() {
    let snap = queue(OutboxStatus::Ready);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::Scheduled(CHAT, action) = cmd {
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    tap(&mut robot, "scheduled-content-42");
    tap(&mut robot, "scheduled-body");
    assert!(robot.shell_mut().on_paste("🦀"));
    robot.wait_for_motion();
    let mut remote = snap;
    let row = &mut Arc::make_mut(remote.outbox.as_mut().expect("queue")).messages[0];
    row.text = "Remote ••••".into();
    row.body.as_mut().expect("text").text = "Remote plan".into();
    row.context.reply = Some("A different passage".into());
    let reviewed = row.clone();
    updates.set(remote.clone());
    robot.wait_for_motion();
    robot.find_by_tag("scheduled-edit-conflict").assert_exists();
    robot.find_by_text("Remote ••••").assert_exists();
    robot.find_by_text("A different passage").assert_exists();
    assert!(!robot.find_by_text("Remote plan").exists());
    assert!(!robot.find_by_tag("scheduled-save").exists());
    tap(&mut robot, "scheduled-review");
    assert!(actions.borrow().is_empty());
    assert!(!robot.find_by_tag("scheduled-edit-conflict").exists());
    tap(&mut robot, "scheduled-save");
    let saved = match actions.borrow().as_slice() {
        [ScheduledAction::Edit { original, text }] if original == &reviewed => text.clone(),
        other => panic!("expected one edit against the reviewed row, got {other:?}"),
    };
    assert!(saved.contains("🦀"));
    assert_eq!(saved.replace("🦀", ""), "Check the report");
    let row = &mut Arc::make_mut(remote.outbox.as_mut().expect("queue")).messages[0];
    row.text = saved.clone().into();
    row.body.as_mut().expect("text").text = saved.into();
    updates.set(remote);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("scheduled-editor").exists());
}

#[test]
fn a_late_confirmation_keeps_newer_input_but_a_move_to_another_topic_closes_the_editor() {
    let snap = queue(OutboxStatus::Ready);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let submitted = Rc::new(RefCell::new(String::new()));
    let sink = Rc::clone(&submitted);
    let observer = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::Scheduled(CHAT, ScheduledAction::Edit { text, .. }) = cmd {
            *sink.borrow_mut() = text;
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), observer, None);
    tap(&mut robot, "scheduled-content-42");
    tap(&mut robot, "scheduled-body");
    assert!(robot.shell_mut().on_paste("one"));
    robot.wait_for_motion();
    tap(&mut robot, "scheduled-save");
    let saved = submitted.borrow().clone();
    assert!(saved.contains("one"));
    tap(&mut robot, "scheduled-body");
    assert!(robot.shell_mut().on_paste("two"));
    robot.wait_for_motion();
    let mut next = snap;
    let row = &mut Arc::make_mut(next.outbox.as_mut().expect("queue")).messages[0];
    row.text = saved.clone().into();
    row.body.as_mut().expect("text").text = saved.into();
    updates.set(next.clone());
    robot.wait_for_motion();
    tap(&mut robot, "scheduled-review");
    tap(&mut robot, "scheduled-save");
    assert!(submitted.borrow().contains("two"));
    Arc::make_mut(next.outbox.as_mut().expect("queue")).messages[0]
        .context
        .topic_id = Some(23);
    updates.set(next);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("scheduled-editor").exists());
}
