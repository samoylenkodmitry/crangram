//! Headless UI tests for account usernames and profile photo/video history (`D06`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    AccountProfile, ClientCommand, ProfileMediaState, ProfilePhotoEntry, ProfilePhotoVisibility,
    ProfileUsernameCheckState, PublicUsername,
};
use scroll::scroll_to;
use support::{conversation, render};

fn settings_snapshot(profile_media: ProfileMediaState) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 5,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: Some("primary_dev".into()),
        phone: None,
        dc_id: 2,
        push_status: "Disabled".into(),
        cached_blobs: 0,
        secret_chat_count: 0,
        environment: "Production".into(),
        avatar_bytes: None,
    });
    snap.profile_media = profile_media;
    snap
}

#[test]
fn settings_profile_media_checks_saves_toggles_and_reorders_usernames() {
    let snap = settings_snapshot(ProfileMediaState {
        usernames: vec![
            PublicUsername {
                username: "primary_dev".into(),
                editable: true,
                active: true,
            },
            PublicUsername {
                username: "frag_handle".into(),
                editable: false,
                active: true,
            },
        ],
        username_check: ProfileUsernameCheckState::Available {
            username: "fresh_name".into(),
        },
        photos_loaded: true,
        ..ProfileMediaState::default()
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("settings-profile-media").click());
    robot.wait_for_motion();

    robot.find_by_tag("profile-media-dialog").assert_exists();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadProfilePhotos { load_more: false }))
    );
    robot
        .find_by_text("@fresh_name is available")
        .assert_exists();

    assert!(robot.find_by_tag("profile-username-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("rust_coder"));
    robot.wait_for_motion();

    assert!(robot.find_by_tag("profile-username-check").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::CheckAccountUsername(name) if name.contains("rust_coder")
    )));

    assert!(robot.find_by_tag("profile-username-save").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateAccountUsername(name) if name.contains("rust_coder")
    )));

    assert!(
        robot
            .find_by_tag("profile-username-toggle-frag_handle")
            .click()
    );
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::TogglePublicUsername {
            username,
            active: false,
        } if username == "frag_handle"
    )));

    assert!(robot.find_by_tag("profile-username-up-frag_handle").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ReorderPublicUsernames(order)
            if order == &["frag_handle".to_owned(), "primary_dev".to_owned()]
    )));
}

#[test]
fn settings_profile_media_manages_photo_history_visibility_and_2step_delete() {
    let snap = settings_snapshot(ProfileMediaState {
        photos: vec![
            ProfilePhotoEntry {
                id: 501,
                access_hash: 11,
                file_reference: vec![1],
                date: 1_700_000_001,
                dc_id: 2,
                is_video: false,
                is_active: true,
                thumb_bytes: None,
            },
            ProfilePhotoEntry {
                id: 502,
                access_hash: 22,
                file_reference: vec![2],
                date: 1_700_000_000,
                dc_id: 2,
                is_video: true,
                is_active: false,
                thumb_bytes: None,
            },
        ],
        photos_loaded: true,
        photos_has_more: true,
        ..ProfileMediaState::default()
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("settings-profile-media").click());
    robot.wait_for_motion();

    robot.find_by_tag("profile-photo-card-501").assert_exists();
    robot.find_by_tag("profile-photo-card-502").assert_exists();
    assert!(!robot.find_by_tag("profile-photo-set-main-501").exists());
    robot
        .find_by_tag("profile-photo-set-main-502")
        .assert_exists();

    assert!(robot.find_by_tag("profile-vis-fallback").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Public fallback photo is shown to people restricted from your main photo.")
        .assert_exists();

    assert!(robot.find_by_tag("profile-photo-set-main-502").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetActiveProfilePhoto {
            photo_id: 502,
            visibility: ProfilePhotoVisibility::Main,
        }
    )));

    assert!(robot.find_by_tag("profile-photo-set-fallback-501").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetActiveProfilePhoto {
            photo_id: 501,
            visibility: ProfilePhotoVisibility::PublicFallback,
        }
    )));

    // 2-step delete confirmation prevents accidental removal on first tap.
    assert!(robot.find_by_tag("profile-photo-delete-502").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteProfilePhotos(_)))
    );
    assert!(robot.find_by_text("Confirm Delete").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteProfilePhotos(ids) if ids == &[502]
    )));

    let dialog_bounds = robot
        .find_by_tag("profile-media-dialog")
        .bounds()
        .expect("profile media dialog");
    scroll_to(
        &mut robot,
        "profile-photos-more",
        dialog_bounds.y + dialog_bounds.height - 16.0,
    );
    assert!(robot.find_by_tag("profile-photos-more").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadProfilePhotos { load_more: true }))
    );
}

#[test]
fn stars_balance_is_requested_only_from_settings() {
    let snap = settings_snapshot(ProfileMediaState::default());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    robot.find_by_text("My Stars").assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::LoadStarsBalance))
    );
    assert!(robot.find_by_tag("settings-stars-balance").click());
    robot.wait_for_motion();
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|c| matches!(c, ClientCommand::LoadStarsBalance))
            .count(),
        1
    );
}

#[test]
fn settings_hides_the_last_failure_until_requested_and_offers_retry() {
    let mut snap = settings_snapshot(ProfileMediaState::default());
    snap.self_extended_profile.stars_balance = crangram_client::StarsBalance::Unavailable;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    robot.find_by_text("My Stars").assert_exists();
    assert!(robot.find_by_tag("settings-stars-balance").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Stars unavailable · Retry")
        .assert_exists();
    assert!(robot.find_by_tag("settings-stars-balance").click());
    robot.wait_for_motion();
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|c| matches!(c, ClientCommand::LoadStarsBalance))
            .count(),
        2
    );
}

#[test]
fn settings_shows_the_exact_fraction_and_blocks_a_second_request_while_loading() {
    use crangram_client::{StarAmount, StarsBalance};
    let amount = StarAmount::from_parts(42, 750_000_000).expect("valid amount");
    for state in [StarsBalance::Available(amount), StarsBalance::Loading] {
        let mut snap = settings_snapshot(ProfileMediaState::default());
        snap.self_extended_profile.stars_balance = state;
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
        assert!(robot.find_by_tag("open-settings-btn").click());
        robot.wait_for_motion();
        assert!(!robot.find_by_text("42.75 Stars · Refresh").exists());
        assert!(robot.find_by_tag("settings-stars-balance").click());
        robot.wait_for_motion();
        let requested = commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::LoadStarsBalance));
        if state == StarsBalance::Loading {
            assert!(!requested);
            robot.find_by_text("Loading Stars…").assert_exists();
        } else {
            assert!(requested);
            robot.find_by_text("42.75 Stars · Refresh").assert_exists();
        }
    }
}
