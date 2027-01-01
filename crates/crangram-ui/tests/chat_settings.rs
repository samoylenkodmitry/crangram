//! Headless UI tests for group/channel settings modal (`G03`):
//! unloaded guard, identity/username save, visibility/signature/protection toggles, and 2-step migration.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    ChatId, ChatInfoView, ChatSettingsState, ClientCommand, EditableChatKind, SharedMediaTab,
};
use scroll::scroll_to;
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

#[test]
fn discussion_picker_checks_the_group_and_requests_the_exact_history_confirmation() {
    use coroflow::{MutableStateFlow, TestScheduler};
    use crangram_client::discussion_link::{
        DiscussionChange, DiscussionPanel as Panel, DiscussionPeerSummary, DiscussionReview,
        DiscussionSettingAction as Action, DiscussionSettings,
    };
    let news = ChatId::Channel(702);
    let group = ChatId::Channel(701);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(news, "News", true));
    snap.chat_settings = ChatSettingsState {
        chat: Some(news),
        kind: EditableChatKind::Channel,
        loaded: true,
        title: "News".into(),
        discussion: Some(DiscussionSettings::default()),
        can_change_info: true,
        ..Default::default()
    };
    let time = Rc::new(TestScheduler::new());
    let updates = MutableStateFlow::new(snap.clone());
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::ManageDiscussion { chat, action } = cmd {
            assert_eq!(chat, news);
            sink.borrow_mut().push(action);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, Some(Rc::clone(&time)));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("discussion-manage").click());
    time.run_current();
    assert_eq!(actions.borrow().as_slice(), [Action::Open]);
    let peer = DiscussionPeerSummary {
        chat: group,
        title: "Readers".into(),
        username: None,
    };
    let update = |snap: &mut crangram_client::AppSnapshot, panel: Panel| {
        snap.chat_settings.discussion.as_mut().expect("link").panel = panel;
        updates.set(snap.clone());
        time.run_current();
    };
    update(&mut snap, Panel::Groups(vec![peer.clone()].into()));
    robot.wait_for_motion();
    robot.find_by_tag("discussion-groups").assert_exists();
    let row = format!("discussion-group-{}", group.stable_key());
    assert!(robot.find_by_tag(&row).click());
    time.run_current();
    assert_eq!(actions.borrow().last(), Some(&Action::Choose(group)));
    let review = DiscussionReview {
        peer,
        change: DiscussionChange::RevealHistoryAndLink,
    };
    update(&mut snap, Panel::Review(review.clone()));
    robot.wait_for_motion();
    robot
        .find_by_tag("discussion-change-notice")
        .assert_exists();
    robot.find_by_text("Show history and link").assert_exists();
    assert!(robot.find_by_tag("discussion-cancel").click());
    time.run_current();
    assert_eq!(
        actions.borrow().as_slice(),
        [Action::Open, Action::Choose(group), Action::Cancel]
    );
    update(&mut snap, Panel::Closed);
    robot.wait_for_motion();
    update(&mut snap, Panel::Review(review.clone()));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("discussion-confirm").click());
    time.run_current();
    assert_eq!(actions.borrow().last(), Some(&Action::Confirm(review)));
    update(&mut snap, Panel::Saving);
    robot.wait_for_motion();
    robot.find_by_tag("discussion-saving").assert_exists();
    assert!(!robot.find_by_tag("discussion-confirm").exists());
    update(
        &mut snap,
        Panel::Failed("Check administrator rights".into()),
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("discussion-retry").click());
    time.run_current();
    assert_eq!(actions.borrow().last(), Some(&Action::Open));
}

#[test]
fn group_admin_can_review_a_linked_channel_and_readers_never_see_link_controls() {
    use crangram_client::discussion_link::{
        DiscussionPeerSummary, DiscussionSettingAction, DiscussionSettings,
    };
    let group = ChatId::Channel(701);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(group, "Readers", false));
    snap.chat_settings = ChatSettingsState {
        chat: Some(group),
        kind: EditableChatKind::Supergroup,
        loaded: true,
        title: "Readers".into(),
        ..Default::default()
    };
    let mut reader = render(snap.clone(), |_| {});
    assert!(!reader.find_by_tag("discussion-manage").exists());
    drop(reader);
    snap.chat_settings.discussion = Some(DiscussionSettings {
        linked: Some(DiscussionPeerSummary {
            chat: ChatId::Channel(702),
            title: "News".into(),
            username: None,
        }),
        ..Default::default()
    });
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut admin = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    admin.find_by_text("Linked channel").assert_exists();
    admin.find_by_tag("discussion-linked-title").assert_exists();
    assert!(admin.find_by_tag("discussion-manage").click());
    admin.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd|matches!(cmd, ClientCommand::ManageDiscussion{chat,action:DiscussionSettingAction::Open} if *chat==group)));
}

#[test]
fn a_supergroup_profile_has_members_and_keeps_its_leave_action() {
    use crangram_client::model::ChannelMembershipAction;
    let group = ChatId::Channel(701);
    let mut snap = conversation();
    let mut info = group_info(group, "Readers", false);
    info.linked_chat_id = Some(ChatId::Channel(702));
    info.linked_chat_title = Some("News".into());
    snap.chat_info = Some(info);
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    robot.find_by_text("10 members").assert_exists();
    robot.find_by_text("Linked channel").assert_exists();
    assert!(robot.find_by_tag("info-more").click());
    robot.wait_for_motion();
    robot.find_by_text("Leave group").assert_exists();
    scroll_to(&mut robot, "info-membership-btn", 600.0);
    assert!(robot.find_by_tag("info-membership-btn").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd|matches!(cmd,ClientCommand::UpdateChannelMembership{chat,action:ChannelMembershipAction::Leave} if *chat==group)));
}

#[test]
fn a_limited_profile_can_browse_saved_media_without_server_actions() {
    let group = ChatId::Channel(701);
    let mut snap = conversation();
    let mut info = group_info(group, "Readers", false);
    info.extended.local_preview = true;
    snap.chat_info = Some(info);
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    robot.find_by_tag("info-local-preview").assert_exists();
    robot
        .find_by_text("No saved items in this tab")
        .assert_exists();
    assert!(!robot.find_by_tag("info-more").exists());
    assert!(!robot.find_by_tag("chat-info-invites").exists());
    assert!(robot.find_by_tag("shared-tab-files").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|cmd|matches!(cmd, ClientCommand::LoadSharedMedia {chat, tab:SharedMediaTab::Files} if *chat == group)));
}
