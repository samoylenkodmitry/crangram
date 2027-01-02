//! Headless UI tests for the channel/supergroup admin event log and Aggressive Anti-Spam modal (`G07`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    AdminLogActor, AdminLogCategory, AdminLogEntry, AdminLogFilter, AdminLogState, ChatId,
    ChatInfoView, ClientCommand, SharedMediaTab,
};
use support::{conversation, render};

fn group_info(chat: ChatId) -> ChatInfoView {
    ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat,
        title: "Mod Log Group".into(),
        username: None,
        phone: None,
        bio: String::new(),
        member_count: Some(120),
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        avatar_bytes: None,
        avatar_color: 1,
    }
}

#[test]
fn admin_log_modal_guards_unloaded_and_dispatches_filters_antispam_pagination_and_report() {
    let group = ChatId::Channel(980);

    // 1. Unloaded state shows loading placeholder and hides antispam/filter controls.
    let mut unloaded = conversation();
    unloaded.chat_info = Some(group_info(group));
    unloaded.admin_log = AdminLogState {
        chat: Some(group),
        loaded: false,
        loading: true,
        ..AdminLogState::default()
    };
    let mut robot = render(unloaded, |_| {});
    robot.find_by_tag("admin-log-loading").assert_exists();
    assert!(!robot.find_by_tag("admin-log-antispam-toggle").exists());
    drop(robot);

    // 2. Loaded state renders antispam toggle, category/actor filters, deleted-message report, and pagination.
    let mut loaded = conversation();
    loaded.chat_info = Some(group_info(group));
    loaded.admin_log = AdminLogState {
        chat: Some(group),
        filter: AdminLogFilter::all(),
        actors: vec![AdminLogActor {
            user_id: 601,
            name: "AdminAlice".into(),
            username: None,
        }],
        loaded: true,
        antispam_enabled: false,
        can_manage_antispam: true,
        antispam_user_id: Some(602),
        is_broadcast: false,
        has_more: true,
        events: vec![AdminLogEntry {
            id: 1050,
            date: 1_700_000_050,
            actor_user_id: 602,
            actor_name: "Anti-spam".into(),
            category: AdminLogCategory::Message,
            summary: "Deleted a message".into(),
            detail: Some("Promo link".into()),
            deleted_message_id: Some(777),
            false_positive_reported: false,
        }],
        ..AdminLogState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(loaded, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("admin-log-dialog").assert_exists();
    robot.find_by_tag("admin-log-event-1050").assert_exists();

    assert!(robot.find_by_tag("admin-log-antispam-toggle").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetChannelAntiSpam { chat, enabled: true } if *chat == group
    )));

    assert!(robot.find_by_tag("admin-log-filter-bans").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenAdminLog { chat, filter, .. }
            if *chat == group && filter.ban && !filter.delete
    )));

    assert!(robot.find_by_tag("admin-log-actor-601").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenAdminLog { chat, admin_ids, .. }
            if *chat == group && admin_ids == &vec![601]
    )));

    assert!(robot.find_by_tag("admin-log-report-fp-777").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ReportAntiSpamFalsePositive { chat, msg_id: 777 } if *chat == group
    )));

    assert!(robot.find_by_tag("admin-log-load-more").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMoreAdminLog { chat } if *chat == group
    )));
}

#[test]
fn admin_log_readonly_disables_antispam_and_false_positive_controls() {
    let group = ChatId::Channel(981);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(group));
    snap.admin_log = AdminLogState {
        chat: Some(group),
        filter: AdminLogFilter::all(),
        loaded: true,
        antispam_enabled: false,
        can_manage_antispam: false,
        antispam_user_id: Some(601),
        is_broadcast: false,
        events: vec![AdminLogEntry {
            id: 1051,
            date: 1_700_000_051,
            actor_user_id: 601,
            actor_name: "AdminAlice".into(),
            category: AdminLogCategory::Message,
            summary: "Deleted a message".into(),
            detail: Some("Spam".into()),
            deleted_message_id: Some(778),
            false_positive_reported: false,
        }],
        ..AdminLogState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut editable = snap.clone();
    editable.admin_log.can_manage_antispam = true;
    let updates = coroflow::MutableStateFlow::new(editable.clone());
    let observer = crangram_ui::PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(editable.clone(), observer, None);
    robot.find_by_tag("admin-log-event-1051").assert_exists();
    robot.find_by_tag("admin-log-report-fp-778").assert_exists();
    let mut manual = editable.clone();
    manual.admin_log.antispam_user_id = Some(602);
    manual.admin_log.antispam_group_size_min = Some(120);
    manual.admin_log.member_count = Some(119);
    updates.set(manual.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("admin-log-report-fp-778").exists());
    let _ = robot.find_by_tag("admin-log-antispam-toggle").click();
    robot.wait_for_motion();
    assert!(commands.borrow().is_empty());
    manual.admin_log.antispam_user_id = None;
    updates.set(manual);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("admin-log-report-fp-778").exists());
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("admin-log-event-1051").assert_exists();
    let _ = robot.find_by_tag("admin-log-antispam-toggle").click();
    let _ = robot.find_by_tag("admin-log-report-fp-778").click();
    robot.wait_for_motion();
    assert!(
        commands.borrow().is_empty(),
        "read-only admin log must disable antispam toggle and false-positive report, got {:?}",
        *commands.borrow()
    );
    updates.set(editable);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("admin-log-antispam-toggle").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::SetChannelAntiSpam { chat, enabled:true } if *chat == group)));
}
