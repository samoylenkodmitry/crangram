//! Headless UI tests for group/channel moderation modal (`G05`):
//! unloaded guard, default permissions, slow mode presets, admin title + 2-step demote,
//! restricted member tag + 2-step ban, and banned unban via `GroupModerationViewModel`.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    AdminMemberEntry, AdminPermissions, ChatId, ChatInfoView, ClientCommand, GroupModerationState,
    MemberRestrictions, ModerationParticipantKind, RestrictedMemberEntry, SharedMediaTab,
};
use support::{conversation, render};

fn group_info(chat: ChatId) -> ChatInfoView {
    ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat,
        title: "Moderation Group".into(),
        username: None,
        phone: None,
        bio: String::new(),
        member_count: Some(40),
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
        avatar_color: 3,
    }
}

#[test]
fn moderation_modal_guards_unloaded_and_dispatches_permissions_slowmode_admins_and_bans() {
    let group = ChatId::Channel(810);

    // 1. Unloaded state hides editable controls.
    let mut unloaded = conversation();
    unloaded.chat_info = Some(group_info(group));
    unloaded.group_moderation = GroupModerationState {
        chat: Some(group),
        loaded: false,
        loading: true,
        ..GroupModerationState::default()
    };
    let mut robot = render(unloaded, |_| {});
    robot
        .find_by_tag("group-moderation-loading")
        .assert_exists();
    assert!(!robot.find_by_tag("mod-slowmode-300").exists());
    drop(robot);

    // 2. Loaded state exercises permissions, slow mode, admins (with 2-step demote), restricted, banned.
    let mut loaded = conversation();
    loaded.chat_info = Some(group_info(group));
    loaded.group_moderation = GroupModerationState {
        chat: Some(group),
        loaded: true,
        slow_mode_seconds: 30,
        antispam_user_id: Some(602),
        can_ban_users: true,
        can_add_admins: true,
        can_manage_ranks: true,
        admins: vec![AdminMemberEntry {
            user_id: 301,
            name: "Alice Mod".into(),
            username: Some("alicemod".into()),
            is_creator: false,
            can_edit: true,
            rank: "Mod".into(),
            rights: AdminPermissions {
                delete_messages: true,
                ..AdminPermissions::default()
            },
        }],
        has_more_admins: true,
        restricted: vec![RestrictedMemberEntry {
            user_id: 401,
            name: "Charlie".into(),
            username: None,
            banned: false,
            rank: "Muted".into(),
            restrictions: MemberRestrictions {
                send_media: true,
                ..MemberRestrictions::default()
            },
        }],
        banned: vec![RestrictedMemberEntry {
            user_id: 501,
            name: "Spammer".into(),
            username: None,
            banned: true,
            rank: String::new(),
            restrictions: MemberRestrictions {
                view_messages: true,
                ..MemberRestrictions::default()
            },
        }],
        ..GroupModerationState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(loaded, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("mod-default-send-polls").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateDefaultPermissions { chat, restrictions }
            if *chat == group && restrictions.send_polls
    )));

    assert!(robot.find_by_tag("mod-slowmode-300").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetSlowMode { chat, seconds: 300 } if *chat == group
    )));

    // Switch to Admins tab: save title, confirm demote, load more.
    assert!(robot.find_by_tag("mod-tab-admins").click());
    robot.wait_for_motion();
    robot.find_by_tag("mod-native-antispam-602").assert_exists();
    assert!(!robot.find_by_tag("mod-admin-demote-602").exists());
    assert!(robot.find_by_tag("mod-admin-save-title-301").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditAdminRole { chat, user_id: 301, rank, .. }
            if *chat == group && rank == "Mod"
    )));

    assert!(robot.find_by_tag("mod-admin-demote-301").click());
    robot.wait_for_motion();
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditAdminRole { user_id: 301, rights, .. } if rights.is_empty()
    )));
    assert!(robot.find_by_tag("mod-admin-demote-confirm-301").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditAdminRole { chat, user_id: 301, rights, .. }
            if *chat == group && rights.is_empty()
    )));

    assert!(robot.find_by_tag("mod-load-more-admins").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMoreModerationParticipants {
            chat,
            kind: ModerationParticipantKind::Admins
        } if *chat == group
    )));

    // Switch to Restricted tab: save tag & 2-step ban confirmation.
    assert!(robot.find_by_tag("mod-tab-restricted").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mod-member-save-tag-401").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditMemberRank { chat, user_id: 401, rank }
            if *chat == group && rank == "Muted"
    )));
    assert!(robot.find_by_tag("mod-member-ban-401").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mod-member-ban-confirm-401").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditMemberRestriction { chat, user_id: 401, restrictions }
            if *chat == group && restrictions.view_messages
    )));

    // Switch to Banned tab: unban 501.
    assert!(robot.find_by_tag("mod-tab-banned").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mod-member-unban-501").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditMemberRestriction { chat, user_id: 501, restrictions }
            if *chat == group && restrictions.is_unrestricted()
    )));
}

#[test]
fn moderation_readonly_disables_default_permissions_slowmode_and_noneditable_admin() {
    let group = ChatId::Channel(820);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(group));
    snap.group_moderation = GroupModerationState {
        chat: Some(group),
        loaded: true,
        can_ban_users: false,
        can_add_admins: false,
        can_manage_ranks: false,
        admins: vec![AdminMemberEntry {
            user_id: 303,
            name: "Locked Admin".into(),
            username: None,
            is_creator: false,
            can_edit: false,
            rank: "Mod".into(),
            rights: AdminPermissions::default(),
        }],
        ..GroupModerationState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("mod-readonly-notice").assert_exists();
    let _ = robot.find_by_tag("mod-default-send-polls").click();
    let _ = robot.find_by_tag("mod-slowmode-300").click();
    assert!(robot.find_by_tag("mod-tab-admins").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("mod-admin-demote-303").exists());
    assert!(
        commands.borrow().is_empty(),
        "read-only moderation must dispatch zero mutation commands, got {:?}",
        *commands.borrow()
    );
}

#[test]
fn losing_admin_rights_cancels_the_open_demotion_even_if_rights_return() {
    let group = ChatId::Channel(830);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(group));
    snap.group_moderation = GroupModerationState {
        chat: Some(group),
        loaded: true,
        can_add_admins: true,
        admins: vec![AdminMemberEntry {
            user_id: 303,
            name: "Moderator".into(),
            username: None,
            is_creator: false,
            can_edit: true,
            rank: "Mod".into(),
            rights: AdminPermissions::default(),
        }],
        ..Default::default()
    };
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(cmd, ClientCommand::EditAdminRole { .. }));
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    assert!(robot.find_by_tag("mod-tab-admins").click());
    robot.wait_for_motion();
    for revoke_target in [false, true] {
        assert!(robot.find_by_tag("mod-admin-demote-303").click());
        robot.wait_for_motion();
        robot
            .find_by_tag("mod-admin-demote-confirm-303")
            .assert_exists();
        let mut revoked = snap.clone();
        if revoke_target {
            revoked.group_moderation.admins[0].can_edit = false;
        } else {
            revoked.group_moderation.can_add_admins = false;
        }
        updates.set(revoked);
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("mod-admin-demote-confirm-303").exists());
        updates.set(snap.clone());
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("mod-admin-demote-confirm-303").exists());
        robot.find_by_tag("mod-admin-demote-303").assert_exists();
    }
    // Telegram may include the native account on a participant page too.
    assert!(robot.find_by_tag("mod-admin-demote-303").click());
    robot.wait_for_motion();
    let mut identified = snap.clone();
    identified.group_moderation.antispam_user_id = Some(303);
    updates.set(identified);
    robot.wait_for_motion();
    robot.find_by_tag("mod-native-antispam-303").assert_exists();
    assert!(!robot.find_by_tag("mod-admin-303").exists());
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("mod-native-antispam-303").exists());
    assert!(!robot.find_by_tag("mod-admin-demote-confirm-303").exists());
    robot.find_by_tag("mod-admin-demote-303").assert_exists();
}

#[test]
fn moderation_rechecks_a_member_who_became_a_protected_administrator() {
    let group = ChatId::Channel(831);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(group));
    snap.group_moderation = GroupModerationState {
        chat: Some(group),
        loaded: true,
        can_ban_users: true,
        can_manage_ranks: true,
        restricted: vec![RestrictedMemberEntry {
            user_id: 402,
            name: "Member".into(),
            username: None,
            banned: false,
            rank: "".into(),
            restrictions: MemberRestrictions {
                send_media: true,
                ..Default::default()
            },
        }],
        ..Default::default()
    };
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::EditMemberRank { .. } | ClientCommand::EditMemberRestriction { .. }
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    assert!(robot.find_by_tag("mod-tab-restricted").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mod-member-ban-402").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("mod-member-ban-confirm-402")
        .assert_exists();
    let mut locked = snap.clone();
    locked.group_moderation.admins.push(AdminMemberEntry {
        user_id: 402,
        name: "Member".into(),
        username: None,
        is_creator: false,
        can_edit: false,
        rank: "Admin".into(),
        rights: AdminPermissions::default(),
    });
    updates.set(locked);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("mod-member-ban-confirm-402").exists());
    assert!(!robot.find_by_tag("mod-member-tag-input-402").exists());
    for tag in [
        "mod-member-save-tag-402",
        "mod-member-ban-402",
        "mod-member-unrestrict-402",
    ] {
        let _ = robot.find_by_tag(tag).click();
        robot.wait_for_motion();
    }
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("mod-member-ban-confirm-402").exists());
    robot
        .find_by_tag("mod-member-tag-input-402")
        .assert_exists();
}

#[test]
fn moderation_keeps_confirmation_labels_readable_on_a_narrow_phone() {
    let group = ChatId::Channel(832);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(group));
    snap.appearance_prefs.text_scale_percent = 130;
    snap.group_moderation = GroupModerationState {
        chat: Some(group),
        loaded: true,
        can_manage_ranks: true,
        can_ban_users: true,
        can_add_admins: true,
        admins: vec![AdminMemberEntry {
            user_id: 304,
            name: "Moderator".into(),
            username: None,
            is_creator: false,
            can_edit: true,
            rank: "Moderator".into(),
            rights: AdminPermissions::default(),
        }],
        restricted: vec![RestrictedMemberEntry {
            user_id: 403,
            name: "Member".into(),
            username: None,
            banned: false,
            rank: String::new(),
            restrictions: MemberRestrictions {
                send_media: true,
                ..Default::default()
            },
        }],
        ..Default::default()
    };
    let mut robot = render(snap, |_| {});
    for (tab, select, confirmation) in [
        (
            "mod-tab-admins",
            "mod-admin-demote-304",
            "mod-admin-demote-confirm-304",
        ),
        (
            "mod-tab-restricted",
            "mod-member-ban-403",
            "mod-member-ban-confirm-403",
        ),
    ] {
        robot.set_viewport(640, 800);
        robot.wait_for_motion();
        assert!(robot.find_by_tag(tab).click());
        robot.wait_for_motion();
        assert!(robot.find_by_tag(select).click());
        robot.wait_for_motion();
        let full = robot
            .find_by_tag(confirmation)
            .bounds()
            .expect("wide confirmation");
        robot.set_viewport(320, 720);
        robot.wait_for_motion();
        let small = robot
            .find_by_tag(confirmation)
            .bounds()
            .expect("phone confirmation");
        assert!(
            small.width >= full.width && small.x >= 0.0 && small.x + small.width <= 320.0,
            "{confirmation} changed from {full:?} to {small:?}"
        );
        let close = robot
            .find_by_tag("group-moderation-close")
            .bounds()
            .expect("close");
        assert!(
            close.width >= 32.0 && close.x + close.width <= 320.0,
            "{close:?}"
        );
    }
}
