//! Headless UI tests for extended profiles, groups in common, contact photos, and Settings editor (`D07`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    AccountProfile, ChatId, ChatInfoView, ClientCommand, CommonChatSummary, CommonChatsPage,
    ContactPhotoAction, EmojiStatusSummary, ExtendedProfileView, PeerColorSummary,
    PersonalChannelSummary, ProfileBirthday, ProfileMusicAction, ProfileMusicTrack,
    SelfExtendedProfileState, SharedMediaTab,
};
use scroll::scroll_to;
use support::{conversation, render};

fn settings_snapshot(state: SelfExtendedProfileState) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 5,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: Some("demo".into()),
        phone: None,
        dc_id: 2,
        push_status: "Disabled".into(),
        cached_blobs: 0,
        secret_chat_count: 0,
        environment: "Production".into(),
        avatar_bytes: None,
    });
    snap.self_extended_profile = state;
    snap
}

fn open_extended_profile_from_settings(robot: &mut support::Robot) {
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    let sheet = robot
        .find_by_tag("settings-sheet")
        .bounds()
        .expect("settings sheet");
    scroll_to(
        robot,
        "settings-extended-profile",
        sheet.y + sheet.height - 16.0,
    );
    assert!(robot.find_by_tag("settings-extended-profile").click());
    robot.wait_for_motion();
}

#[test]
fn chat_info_displays_extended_profile_loads_common_chats_and_resets_contact_photo() {
    let mut snap = conversation();
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 5,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: None,
        phone: None,
        dc_id: 2,
        push_status: "Disabled".into(),
        cached_blobs: 0,
        secret_chat_count: 0,
        environment: "Production".into(),
        avatar_bytes: None,
    });
    snap.chat_info = Some(ChatInfoView {
        history_cleanup: Default::default(),
        chat: ChatId::User(401),
        title: "Alice".into(),
        username: Some("alice".into()),
        phone: None,
        bio: "Rustacean".into(),
        member_count: None,
        online_count: None,
        common_chats_count: Some(2),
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
        extended: ExtendedProfileView {
            birthday: Some(ProfileBirthday {
                day: 14,
                month: 5,
                year: Some(1995),
            }),
            personal_channel: Some(PersonalChannelSummary {
                chat: ChatId::Channel(9001),
                title: "Alice Notes".into(),
                username: Some("alice_notes".into()),
                member_count: Some(120),
            }),
            pinned_music: Some(ProfileMusicTrack {
                doc_id: 77,
                access_hash: 770,
                file_reference: vec![1, 2],
                title: "Synthwave".into(),
                performer: Some("Alice".into()),
                duration_secs: 215,
                mime_type: "audio/mpeg".into(),
            }),
            name_color: Some(PeerColorSummary {
                color_id: Some(3),
                background_emoji_id: None,
                collectible_accent_rgb: None,
            }),
            emoji_status: Some(EmojiStatusSummary {
                document_id: 555,
                until: None,
                collectible_title: Some("Plush Pepe".into()),
            }),
            has_personal_photo: true,
            common_chats: vec![CommonChatSummary {
                chat: ChatId::Channel(300),
                title: "Rust Dev".into(),
                username: Some("rust_dev".into()),
                member_count: Some(500),
                avatar_bytes: None,
            }],
            common_chats_loaded: false,
            common_chats_has_more: true,
            ..ExtendedProfileView::default()
        },
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("info-extended-section").assert_exists();
    robot.find_by_tag("info-birthday").assert_exists();
    robot.find_by_text("May 14, 1995").assert_exists();
    robot.find_by_tag("info-appearance-badges").assert_exists();

    assert!(robot.find_by_tag("info-personal-channel").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::OpenChatInfo(ChatId::Channel(9001))))
    );

    assert!(robot.find_by_tag("info-load-music").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadSavedMusic {
            chat: ChatId::User(401)
        }
    )));

    assert!(robot.find_by_tag("info-music-action-77").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateSavedMusic {
            doc_id: 77,
            action: ProfileMusicAction::Save,
            ..
        }
    )));

    scroll_to(&mut robot, "info-contact-photo-reset", 580.0);
    assert!(robot.find_by_tag("info-contact-photo-reset").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Confirm Reset").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetContactProfilePhoto {
            user_id: 401,
            action: ContactPhotoAction::ResetPersonal,
            file_name: None,
            bytes: None,
        }
    )));

    scroll_to(&mut robot, "info-common-chats-load", 580.0);
    assert!(robot.find_by_tag("info-common-chats-load").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadCommonChats {
            chat: ChatId::User(401),
            page: CommonChatsPage::First,
        }
    )));
}

#[test]
fn settings_extended_profile_guards_unloaded_validates_birthday_and_links_channel() {
    // 1. Unloaded state hides editors and dispatches LoadSelfExtendedProfile.
    {
        let snap = settings_snapshot(SelfExtendedProfileState::default());
        let cmds = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&cmds);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

        open_extended_profile_from_settings(&mut robot);

        robot.find_by_tag("extended-profile-dialog").assert_exists();
        robot
            .find_by_tag("extended-profile-unloaded")
            .assert_exists();
        assert!(!robot.find_by_tag("ext-birthday-save").exists());
        assert!(
            cmds.borrow()
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::LoadSelfExtendedProfile))
        );
    }

    // 2. Loaded state validates birthday, links eligible personal channel, and removes saved music.
    let snap = settings_snapshot(SelfExtendedProfileState {
        loaded: true,
        eligible_channels: vec![PersonalChannelSummary {
            chat: ChatId::Channel(8001),
            title: "My Dev Channel".into(),
            username: Some("my_dev".into()),
            member_count: Some(50),
        }],
        saved_music: vec![ProfileMusicTrack {
            doc_id: 91,
            access_hash: 910,
            file_reference: vec![1, 2],
            title: "Track One".into(),
            performer: Some("Artist".into()),
            duration_secs: 180,
            mime_type: "audio/mpeg".into(),
        }],
        ..SelfExtendedProfileState::default()
    });
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    open_extended_profile_from_settings(&mut robot);

    // Invalid birthday (02 / 30) shows local error and dispatches no UpdateBirthday command.
    assert!(robot.find_by_tag("ext-birthday-month").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("2"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("ext-birthday-day").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("30"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("ext-birthday-save").click());
    robot.wait_for_motion();
    robot.find_by_tag("extended-profile-error").assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::UpdateBirthday(_)))
    );

    let dialog = robot
        .find_by_tag("extended-profile-dialog")
        .bounds()
        .expect("extended profile dialog");
    scroll_to(
        &mut robot,
        "ext-channel-8001",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("ext-channel-8001").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::UpdatePersonalChannel(Some(8001))))
    );

    scroll_to(
        &mut robot,
        "ext-music-remove-91",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("ext-music-remove-91").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateSavedMusic {
            doc_id: 91,
            action: ProfileMusicAction::Unsave,
            ..
        }
    )));
}
