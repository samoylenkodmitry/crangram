//! Headless UI tests for member & administrator search, invite picker, privacy-restriction banner,
//! pagination, and 2-step removal modal (`G04`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    ChatId, ChatInfoView, ClientCommand, ContactSummary, GroupMemberEntry, GroupMemberRole,
    InvitePrivacyRestriction, MemberActionsState, MemberSearchFilter, SharedMediaTab,
};
use support::{conversation, render};

fn group_info(chat: ChatId) -> ChatInfoView {
    ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat,
        title: "Rust Group".into(),
        username: None,
        phone: None,
        bio: String::new(),
        member_count: Some(42),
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
fn member_actions_modal_guards_unloaded_and_dispatches_search_invite_pagination_and_removal() {
    let group = ChatId::Channel(950);

    // 1. Unloaded state renders loading indicator and hides search/invite/remove controls.
    let mut unloaded = conversation();
    unloaded.chat_info = Some(group_info(group));
    unloaded.member_actions = MemberActionsState {
        chat: Some(group),
        loaded: false,
        loading: true,
        ..MemberActionsState::default()
    };
    let mut robot = render(unloaded, |_| {});
    robot.find_by_tag("members-loading").assert_exists();
    assert!(!robot.find_by_tag("members-search-submit").exists());
    drop(robot);

    // 2. Loaded state exposes filter switch, pagination, invite from contacts, privacy notice, and 2-step removal.
    let mut loaded = conversation();
    loaded.chat_info = Some(group_info(group));
    loaded.contacts = vec![ContactSummary {
        user_id: 503,
        access_hash: 50_300,
        name: "Carol".into(),
        username: Some("carol".into()),
        phone: None,
        online: true,
    }];
    loaded.member_actions = MemberActionsState {
        chat: Some(group),
        filter: MemberSearchFilter::AllMembers,
        query: String::new(),
        loaded: true,
        can_invite_members: true,
        can_remove_members: true,
        total_count: 10,
        has_more: true,
        members: vec![
            GroupMemberEntry {
                user_id: 501,
                name: "Alice".into(),
                username: Some("alice".into()),
                role: GroupMemberRole::Creator,
                rank: "Founder".into(),
                removable: false,
            },
            GroupMemberEntry {
                user_id: 502,
                name: "Bob".into(),
                username: Some("bob".into()),
                role: GroupMemberRole::Member,
                rank: String::new(),
                removable: true,
            },
        ],
        privacy_restrictions: vec![InvitePrivacyRestriction {
            user_id: 504,
            name: "Dave".into(),
            premium_would_allow_invite: true,
            premium_required_for_pm: false,
            reason: "Privacy settings restrict direct invites.".into(),
        }],
        ..MemberActionsState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(loaded, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("member-actions-dialog").assert_exists();
    robot.find_by_tag("members-privacy-notice").assert_exists();
    robot
        .find_by_tag("members-privacy-item-504")
        .assert_exists();
    assert!(!robot.find_by_tag("members-remove-501").exists());

    // Switch filter to Administrators.
    assert!(robot.find_by_tag("members-filter-admins").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SearchGroupMembers {
            chat,
            filter: MemberSearchFilter::Administrators,
            ..
        } if *chat == group
    )));

    // Open invite picker and invite Carol (503).
    assert!(robot.find_by_tag("members-invite-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("members-invite-pick-503").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::InviteGroupMembers { chat, user_ids }
            if *chat == group && user_ids == &vec![503]
    )));

    // Load more pagination.
    assert!(robot.find_by_tag("members-load-more").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMoreGroupMembers { chat } if *chat == group
    )));

    // 2-step removal for Bob (502).
    assert!(robot.find_by_tag("members-remove-502").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::RemoveGroupMember { .. })),
        "first remove click must arm confirmation without removing immediately"
    );
    assert!(robot.find_by_tag("members-remove-confirm-502").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::RemoveGroupMember {
            chat,
            user_id: 502,
            revoke_history: false,
        } if *chat == group
    )));
}

#[test]
fn readonly_member_actions_hides_invite_and_remove_controls() {
    let group = ChatId::Channel(960);
    let mut readonly = conversation();
    readonly.chat_info = Some(group_info(group));
    readonly.member_actions = MemberActionsState {
        chat: Some(group),
        filter: MemberSearchFilter::AllMembers,
        query: String::new(),
        loaded: true,
        can_invite_members: false,
        can_remove_members: false,
        total_count: 2,
        members: vec![
            GroupMemberEntry {
                user_id: 501,
                name: "Alice".into(),
                username: Some("alice".into()),
                role: GroupMemberRole::Creator,
                rank: "Founder".into(),
                removable: false,
            },
            GroupMemberEntry {
                user_id: 502,
                name: "Bob".into(),
                username: Some("bob".into()),
                role: GroupMemberRole::Member,
                rank: String::new(),
                removable: false,
            },
        ],
        ..MemberActionsState::default()
    };

    let mut robot = render(readonly, |_| {});
    robot.find_by_tag("members-readonly-notice").assert_exists();
    assert!(!robot.find_by_tag("members-invite-toggle").exists());
    assert!(!robot.find_by_tag("members-remove-501").exists());
    assert!(!robot.find_by_tag("members-remove-502").exists());
}
