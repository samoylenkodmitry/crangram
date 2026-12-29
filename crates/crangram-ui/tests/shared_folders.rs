//! Headless UI tests for shared folder invitations, invite previews,
//! post-join updates, and selective leaving (`D02`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    AppSnapshot, ChatId, ClientCommand, ExportedFolderInvite, FolderInvitePreview, FolderTab,
    FolderUpdatePeers, LeaveFolderSuggestions, SharedFolderPeerSummary, SharedFoldersState,
};
use crangram_ui::PreviewCommands;
use support::{conversation, render, render_commands};

fn shared_folders_snapshot() -> AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.dialogs[0].id = ChatId::Channel(801);
    snap.dialogs[0].title = "Work News".into();
    snap.dialogs[0].is_channel = true;
    snap.folders = vec![
        FolderTab {
            id: 0,
            title: "All Chats".into(),
            unread_count: 0,
        },
        FolderTab {
            id: 2,
            title: "Work".into(),
            unread_count: 0,
        },
        FolderTab {
            id: 3,
            title: "Rust".into(),
            unread_count: 0,
        },
    ];
    snap.shared_folders = SharedFoldersState {
        chatlist_filter_ids: vec![3],
        active_filter_id: Some(2),
        exported_invites: vec![ExportedFolderInvite {
            slug: "team_link".into(),
            title: "Work Team".into(),
            url: "https://t.me/addlist/team_link".into(),
            peer_ids: vec![ChatId::Channel(801)],
        }],
        invite_preview: Some(FolderInvitePreview {
            slug: "design_pack".into(),
            title: "Design Inspo".into(),
            emoticon: Some("🎨".into()),
            existing_filter_id: None,
            already_peers: vec![],
            missing_peers: vec![
                SharedFolderPeerSummary {
                    chat: ChatId::Channel(901),
                    title: "UI Daily".into(),
                    username: Some("ui_daily".into()),
                    is_channel: true,
                    already_joined: false,
                },
                SharedFolderPeerSummary {
                    chat: ChatId::Channel(902),
                    title: "Type Foundry".into(),
                    username: Some("type_foundry".into()),
                    is_channel: true,
                    already_joined: false,
                },
            ],
        }),
        ..SharedFoldersState::default()
    };
    snap
}

#[test]
fn shared_folder_preview_joins_selected_peers_and_manages_share_links() {
    let snap = shared_folders_snapshot();
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("shared-folders-dialog").assert_exists();
    robot
        .find_by_tag("shared-folder-preview-card")
        .assert_exists();

    // Unselect channel 902, then click Add Folder -> joins only channel 901.
    let key_902 = ChatId::Channel(902).stable_key();
    assert!(
        robot
            .find_by_tag(&format!("shared-folder-peer-toggle-{key_902}"))
            .click()
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("shared-folder-join-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::JoinFolderInvite { slug, peers }
            if slug == "design_pack" && peers == &[ChatId::Channel(901)]
    )));
}

#[test]
fn joined_shared_folder_banner_handles_share_revoke_updates_and_selective_leave() {
    let mut snap = shared_folders_snapshot();
    snap.active_folder_id = 3;
    snap.shared_folders.invite_preview = None;
    let server = MutableStateFlow::new(snap.clone());
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render_commands(
        snap,
        PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
            .with_snapshots(server.as_state_flow()),
        None,
    );

    // Open Shared Folders modal from the active shared folder banner.
    robot.find_by_tag("shared-folder-banner").assert_exists();
    assert!(robot.find_by_tag("shared-folder-banner-open").click());
    robot.wait_for_motion();
    robot.find_by_tag("shared-folders-dialog").assert_exists();

    // Revoke existing invite link and create a new link on Share Links tab.
    assert!(robot.find_by_tag("shared-folder-revoke-team_link").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteFolderInvite { slug, .. } if slug == "team_link"
    )));

    let key_801 = ChatId::Channel(801).stable_key();
    assert!(robot.find_by_tag("shared-folder-label-input").click());
    assert!(robot.shell_mut().on_paste("Eng Links"));
    robot.wait_for_motion();
    assert!(
        robot
            .find_by_tag(&format!("shared-folder-share-peer-{key_801}"))
            .click()
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("shared-folder-create-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ExportFolderInvite { title, peers, .. }
            if title == "Eng Links" && peers == &[ChatId::Channel(801)]
    )));

    // Switch to Updates & Leave tab -> Check Updates -> deliver update -> Add New Chats.
    assert!(robot.find_by_tag("shared-tab-manage").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("shared-folder-check-updates-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::CheckFolderUpdates(3)))
    );

    let mut updated = server.value();
    updated.shared_folders.updates = Some(FolderUpdatePeers {
        filter_id: 3,
        missing_peers: vec![SharedFolderPeerSummary {
            chat: ChatId::Channel(905),
            title: "Async News".into(),
            username: Some("async_news".into()),
            is_channel: true,
            already_joined: false,
        }],
    });
    updated.shared_folders.leave_suggestions = Some(LeaveFolderSuggestions {
        filter_id: 3,
        suggested_peers: vec![SharedFolderPeerSummary {
            chat: ChatId::Channel(801),
            title: "Work News".into(),
            username: Some("work_news".into()),
            is_channel: true,
            already_joined: true,
        }],
    });
    server.set(updated);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("shared-folder-join-updates-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::JoinFolderUpdates {
            filter_id: 3,
            peers,
        } if peers == &[ChatId::Channel(905)]
    )));

    // Select channel 801 to leave and confirm leaving shared folder 3.
    assert!(
        robot
            .find_by_tag(&format!("shared-folder-leave-toggle-{key_801}"))
            .click()
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("shared-folder-leave-confirm-btn").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LeaveSharedFolder {
            filter_id: 3,
            peers,
        } if peers == &[ChatId::Channel(801)]
    )));
}
