//! Headless UI tests for group/channel settings modal (`G03`):
//! unloaded guard, identity/username save, visibility/signature/protection toggles, and 2-step migration.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    ChatId, ChatInfoView, ChatSettingsState, ClientCommand, EditableChatKind, SharedMediaTab,
};
use support::{conversation, render};

fn group_info(chat: ChatId, title: &str, is_channel: bool) -> ChatInfoView {
    ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat,
        title: title.into(),
        username: None,
        phone: None,
        bio: "Bio".into(),
        member_count: Some(10),
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel,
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
fn chat_settings_blocks_edits_while_unloaded_and_dispatches_all_supergroup_controls() {
    let group = ChatId::Channel(701);

    // 1. While unloaded, editable inputs & save button are NOT rendered (prevents overwriting defaults).
    let mut unloaded = conversation();
    unloaded.chat_info = Some(group_info(group, "Rust SG", false));
    unloaded.chat_settings = ChatSettingsState {
        chat: Some(group),
        kind: EditableChatKind::Supergroup,
        loaded: false,
        loading: true,
        ..ChatSettingsState::default()
    };
    let mut robot = render(unloaded, |_| {});
    robot.find_by_tag("chat-settings-loading").assert_exists();
    assert!(!robot.find_by_tag("chat-settings-save-identity").exists());
    drop(robot);

    // 2. Loaded supergroup exposes identity, username check/save, pre-history & no-forwards toggles.
    let mut loaded = conversation();
    loaded.chat_info = Some(group_info(group, "Rust SG", false));
    loaded.chat_settings = ChatSettingsState {
        chat: Some(group),
        kind: EditableChatKind::Supergroup,
        loaded: true,
        loading: false,
        title: "Rust SG".into(),
        about: "Original".into(),
        username: Some("old_sg".into()),
        can_set_username: true,
        pre_history_hidden: false,
        no_forwards: false,
        can_change_info: true,
        ..ChatSettingsState::default()
    };
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(loaded, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("chat-settings-dialog").assert_exists();
    assert!(robot.find_by_tag("chat-settings-save-identity").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateChatIdentity { chat, title, about }
            if *chat == group && title == "Rust SG" && about == "Original"
    )));

    assert!(robot.find_by_tag("chat-settings-username-check").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::CheckChatUsername { chat, username }
            if *chat == group && username == "old_sg"
    )));

    assert!(robot.find_by_tag("chat-settings-prehistory-toggle").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetPreHistoryHidden { chat, hidden: true } if *chat == group
    )));

    assert!(robot.find_by_tag("chat-settings-noforwards-toggle").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetContentProtection { chat, protected: true } if *chat == group
    )));
}

#[test]
fn basic_group_migration_requires_two_step_confirmation() {
    let basic = ChatId::Group(703);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(basic, "Basic Group", false));
    snap.chat_settings = ChatSettingsState {
        chat: Some(basic),
        kind: EditableChatKind::BasicGroup,
        loaded: true,
        title: "Basic Group".into(),
        can_change_info: true,
        can_migrate: true,
        ..ChatSettingsState::default()
    };
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("chat-settings-migrate-btn").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::MigrateGroupToSupergroup { .. })),
        "first click must only arm confirmation, not migrate immediately"
    );

    assert!(robot.find_by_tag("chat-settings-migrate-confirm").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::MigrateGroupToSupergroup { chat } if *chat == basic
    )));
}

#[test]
fn readonly_group_settings_disables_all_mutation_controls() {
    let group = ChatId::Channel(801);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(group, "Readonly SG", false));
    snap.chat_settings = ChatSettingsState {
        chat: Some(group),
        kind: EditableChatKind::Supergroup,
        loaded: true,
        title: "Readonly SG".into(),
        about: "Bio".into(),
        username: Some("readonly_sg".into()),
        can_set_username: false,
        can_change_info: false,
        ..ChatSettingsState::default()
    };
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("chat-settings-readonly").assert_exists();
    for tag in [
        "chat-settings-save-identity",
        "chat-settings-username-check",
        "chat-settings-username-save",
        "chat-settings-username-clear",
        "chat-settings-prehistory-toggle",
        "chat-settings-noforwards-toggle",
    ] {
        let _ = robot.find_by_tag(tag).click();
    }
    robot.wait_for_motion();
    assert!(
        commands.borrow().is_empty(),
        "read-only settings must disable all edit, username, and toggle actions, got {:?}",
        *commands.borrow()
    );
}
