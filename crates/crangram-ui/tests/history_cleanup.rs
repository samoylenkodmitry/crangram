//! Headless UI verification for chat history date-range deletion, permission-aware revoke
//! toggles, per-chat auto-delete timers, and Settings default auto-delete timers (`M15`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;
#[path = "support/switch.rs"]
mod switch;
use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ChatId, ChatInfoView, ClientCommand, DefaultHistoryTtlState, HistoryCleanupCapabilities,
    HistoryDeleteAudience, HistoryDeleteRequest, HistoryDeleteScope, SharedMediaTab,
};
use cranpose::ToggleableState;
use scroll::scroll_to;
use support::{CHAT, conversation, render};
use switch::assert_switch;

fn info_snapshot(
    chat: ChatId,
    title: &str,
    is_channel: bool,
    caps: HistoryCleanupCapabilities,
) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.accounts.active_account = Some(crangram_client::AccountKey::new(
        crangram_mtproto::Environment::Production,
        7,
    ));
    snap.chat_info = Some(ChatInfoView {
        extended: Default::default(),
        chat,
        title: title.to_owned(),
        username: None,
        phone: None,
        bio: String::new(),
        member_count: None,
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: Vec::new(),
        blocked: false,
        is_channel,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: Vec::new(),
        history_cleanup: caps,
        avatar_bytes: None,
        avatar_color: 2,
    });
    snap
}

#[test]
fn history_cleanup_dialog_supports_date_range_revoke_and_auto_delete_on_narrow_screen() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let snap = info_snapshot(
        CHAT,
        "Alice",
        false,
        HistoryCleanupCapabilities {
            can_revoke_for_everyone: true,
            can_delete_date_range: true,
            can_set_auto_delete: true,
            auto_delete_ttl: 0,
        },
    );
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-clear-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("history-cleanup-dialog").assert_exists();
    assert!(commands.borrow().is_empty());

    // Switching to Date range with no dates keeps Confirm disabled and does not dismiss.
    assert!(robot.find_by_tag("history-delete-scope-range").click());
    robot.wait_for_motion();
    let _ = robot.find_by_tag("info-clear-confirm").click();
    robot.wait_for_motion();
    assert!(commands.borrow().is_empty());
    robot.find_by_tag("history-cleanup-dialog").assert_exists();

    // Pick Last 7 days preset + toggle Also delete for Alice -> confirm dispatches DeleteChatHistory.
    assert!(robot.find_by_tag("history-delete-preset-7d").click());
    robot.wait_for_motion();
    assert_switch(
        &mut robot,
        "history-delete-revoke-toggle",
        ToggleableState::Off,
    );
    assert!(robot.find_by_tag("history-delete-revoke-toggle").click());
    robot.wait_for_motion();
    assert_switch(
        &mut robot,
        "history-delete-revoke-toggle",
        ToggleableState::On,
    );
    assert!(robot.find_by_tag("info-clear-confirm").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteChatHistory(HistoryDeleteRequest {
            chat,
            scope: HistoryDeleteScope::DateRange(dates),
            audience: HistoryDeleteAudience::Everyone,
        }) if *chat == CHAT && dates.from.is_some() && dates.through.is_some()
    )));

    // Auto-delete dialog dispatches SetChatHistoryTtl.
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-auto-delete-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("auto-delete-dialog").assert_exists();
    assert!(robot.find_by_tag("auto-delete-opt-604800").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetChatHistoryTtl {
            chat,
            period: 604_800,
        } if *chat == CHAT
    )));
}

#[test]
fn non_admin_channel_hides_date_range_revoke_and_auto_delete_editor() {
    let channel = ChatId::Channel(505);
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let snap = info_snapshot(
        channel,
        "Announcements",
        true,
        HistoryCleanupCapabilities {
            can_revoke_for_everyone: false,
            can_delete_date_range: false,
            can_set_auto_delete: false,
            auto_delete_ttl: 86_400,
        },
    );
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_text("Auto-delete: 1 day").assert_exists();

    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("info-auto-delete-btn").exists());

    assert!(robot.find_by_tag("info-clear-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("history-cleanup-dialog").assert_exists();
    assert!(!robot.find_by_tag("history-delete-scope-range").exists());
    assert!(!robot.find_by_tag("history-delete-revoke-toggle").exists());
    assert!(robot.find_by_tag("info-clear-confirm").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ClearChatHistory(c) if *c == channel))
    );
}

#[test]
fn settings_auto_delete_defaults_loads_and_saves_global_timer() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.active_chat = None;
    snap.default_history_ttl = DefaultHistoryTtlState {
        period: 0,
        loaded: false,
        loading: false,
        error: None,
    };
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    support::open_settings(&mut robot);
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-auto-delete-toggle", 600.0);
    assert!(robot.find_by_tag("settings-auto-delete-toggle").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadDefaultHistoryTtl))
    );

    scroll_to(&mut robot, "settings-auto-delete-opt-86400", 600.0);
    assert!(robot.find_by_tag("settings-auto-delete-opt-86400").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SetDefaultHistoryTtl(86_400)))
    );
}

#[test]
fn secret_chat_date_range_hides_everyone_toggle_and_group_hides_date_range() {
    let secret = ChatId::Secret(4242);
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let snap = info_snapshot(
        secret,
        "Secret Alice",
        false,
        HistoryCleanupCapabilities {
            can_revoke_for_everyone: true,
            can_delete_date_range: true,
            can_set_auto_delete: true,
            auto_delete_ttl: 0,
        },
    );
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-clear-btn").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("history-delete-revoke-toggle")
        .assert_exists();
    assert!(robot.find_by_tag("history-delete-revoke-toggle").click());
    robot.wait_for_motion();

    // Switching a secret chat to Date range hides the Everyone toggle and sends SelfOnly.
    assert!(robot.find_by_tag("history-delete-scope-range").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("history-delete-revoke-toggle").exists());
    assert!(robot.find_by_tag("history-delete-preset-today").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-clear-confirm").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteChatHistory(HistoryDeleteRequest {
            chat,
            scope: HistoryDeleteScope::DateRange(_),
            audience: HistoryDeleteAudience::SelfOnly,
        }) if *chat == secret
    )));
}

#[test]
fn basic_group_hides_date_range_but_keeps_everyone_toggle() {
    // Basic group hides Date range because Telegram rejects CHAT_REVOKE_DATE_UNSUPPORTED.
    let group = ChatId::Group(707);
    let snap_group = info_snapshot(
        group,
        "Legacy Group",
        false,
        HistoryCleanupCapabilities {
            can_revoke_for_everyone: true,
            can_delete_date_range: false,
            can_set_auto_delete: false,
            auto_delete_ttl: 0,
        },
    );
    let mut robot_group = render(snap_group, |_| {});
    assert!(robot_group.find_by_tag("info-more").click());
    robot_group.wait_for_motion();
    assert!(robot_group.find_by_tag("info-clear-btn").click());
    robot_group.wait_for_motion();
    assert!(
        !robot_group
            .find_by_tag("history-delete-scope-range")
            .exists()
    );
    robot_group
        .find_by_tag("history-delete-revoke-toggle")
        .assert_exists();
}

#[test]
fn changed_permissions_or_timer_require_a_fresh_history_review() {
    use coroflow::MutableStateFlow;

    let mut snap = info_snapshot(
        ChatId::Channel(505),
        "Team",
        true,
        HistoryCleanupCapabilities {
            can_revoke_for_everyone: true,
            can_set_auto_delete: true,
            ..HistoryCleanupCapabilities::default()
        },
    );
    let updates = MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::ClearChatHistory(_)
                | ClientCommand::DeleteChatHistory(_)
                | ClientCommand::SetChatHistoryTtl { .. }
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-clear-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("history-delete-revoke-toggle").click());
    robot.wait_for_motion();
    snap.chat_info
        .as_mut()
        .expect("profile")
        .history_cleanup
        .can_revoke_for_everyone = false;
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_tag("history-review-changed").assert_exists();
    assert!(!robot.find_by_tag("info-clear-confirm").exists());
    assert!(robot.find_by_tag("history-review-dismiss").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("info-auto-delete-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("auto-delete-opt-604800").assert_exists();
    snap.chat_info
        .as_mut()
        .expect("profile")
        .history_cleanup
        .auto_delete_ttl = 86_400;
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_tag("history-review-changed").assert_exists();
    assert!(!robot.find_by_tag("auto-delete-opt-604800").exists());
}
