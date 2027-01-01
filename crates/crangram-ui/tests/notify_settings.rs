//! Headless UI tests for Notification Category Defaults in Settings, exceptions list,
//! 2-step Reset All confirmation, and Per-Chat Notification Settings modal in Chat Info (`C09`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    AccountProfile, ChatId, ChatInfoView, ClientCommand, NotifyCategory, NotifyExceptionEntry,
    NotifyMutePreset, NotifySettingsPatch, NotifySettingsSlot, NotifySettingsState, NotifySound,
    NotifyTarget, PeerNotifyConfig, RingtoneSaveAction, SavedRingtone, SharedMediaTab,
};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

fn settings_snapshot(notify_settings: NotifySettingsState) -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 7,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: Some("notmyname2".into()),
        phone: None,
        dc_id: 2,
        environment: "Production".into(),
        secret_chat_count: 0,
        cached_blobs: 0,
        push_status: "Inactive".into(),
        avatar_bytes: None,
    });
    snap.notify_settings = notify_settings;
    snap
}

#[test]
fn settings_notifications_guards_unloaded_switches_categories_patches_and_confirms_reset() {
    // 1. Unloaded state hides toggles and dispatches LoadAllNotifyCategories.
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(
        settings_snapshot(NotifySettingsState::default()),
        move |cmd| sink.borrow_mut().push(cmd),
    );
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-notify-loading", 700.0);
    robot.find_by_tag("settings-notify-loading").assert_exists();
    assert!(!robot.find_by_tag("notify-toggle-previews").exists());
    assert!(robot.find_by_tag("settings-notify-load").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadAllNotifyCategories))
    );
    drop(robot);

    // 2. Loaded state lets user edit Groups category, view exceptions, and confirm Reset All in 2 steps.
    let loaded = NotifySettingsState {
        users: NotifySettingsSlot {
            loaded: true,
            config: PeerNotifyConfig::default(),
            ..NotifySettingsSlot::default()
        },
        chats: NotifySettingsSlot {
            loaded: true,
            config: PeerNotifyConfig {
                show_previews: true,
                silent: false,
                mute_until: 0,
                sound: NotifySound::Default,
                stories_muted: false,
                stories_hide_sender: false,
                stories_sound: NotifySound::Default,
            },
            ..NotifySettingsSlot::default()
        },
        broadcasts: NotifySettingsSlot {
            loaded: true,
            config: PeerNotifyConfig::default(),
            ..NotifySettingsSlot::default()
        },
        exceptions_category: Some(NotifyCategory::Chats),
        exceptions: vec![NotifyExceptionEntry {
            chat: ChatId::Channel(880),
            title: "Rust Core".into(),
            config: PeerNotifyConfig {
                silent: true,
                ..PeerNotifyConfig::default()
            },
        }],
        ..NotifySettingsState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(settings_snapshot(loaded), move |cmd| {
        sink.borrow_mut().push(cmd);
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-notify-tab-chats", 700.0);
    assert!(robot.find_by_tag("settings-notify-tab-chats").click());
    robot.wait_for_motion();

    // Toggle story mute on Groups category.
    scroll_to(&mut robot, "notify-toggle-stories-muted", 700.0);
    assert!(robot.find_by_tag("notify-toggle-stories-muted").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateNotifySettings {
            target: NotifyTarget::Category(NotifyCategory::Chats),
            patch: NotifySettingsPatch {
                stories_muted: Some(true),
                ..
            }
        }
    )));

    // Exception row appears for Groups tab.
    scroll_to(
        &mut robot,
        &format!(
            "settings-notify-exception-{}",
            ChatId::Channel(880).stable_key()
        ),
        700.0,
    );
    robot
        .find_by_tag(&format!(
            "settings-notify-exception-{}",
            ChatId::Channel(880).stable_key()
        ))
        .assert_exists();

    // 2-step Reset All Notifications confirmation.
    scroll_to(&mut robot, "settings-notify-reset", 700.0);
    assert!(robot.find_by_tag("settings-notify-reset").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ResetAllNotifySettings)),
        "first reset click must arm confirmation without resetting immediately"
    );
    assert!(robot.find_by_tag("settings-notify-reset-confirm").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::ResetAllNotifySettings))
    );
}

#[test]
fn chat_info_peer_notify_dialog_guards_unloaded_and_dispatches_per_chat_patch() {
    let mut snap = conversation();
    snap.chat_info = Some(ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat: CHAT,
        title: "Alice".into(),
        username: Some("alice".into()),
        phone: None,
        bio: String::new(),
        member_count: None,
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
    });
    snap.notify_settings = NotifySettingsState {
        peer_target: Some(CHAT),
        peer: NotifySettingsSlot {
            loaded: true,
            config: PeerNotifyConfig {
                mute_until: 1,
                ..PeerNotifyConfig::default()
            },
            ..NotifySettingsSlot::default()
        },
        ..NotifySettingsState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot.find_by_tag("peer-notify-dialog").assert_exists();
    robot.find_by_text("Mute schedule (Active)").assert_exists();
    assert!(robot.find_by_tag("notify-mute-1h").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateNotifySettings {
            target: NotifyTarget::Peer(chat),
            patch: NotifySettingsPatch {
                mute_preset: Some(NotifyMutePreset::OneHour),
                ..
            }
        } if *chat == CHAT
    )));

    assert!(robot.find_by_tag("notify-toggle-sound").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateNotifySettings {
            target: NotifyTarget::Peer(chat),
            patch: NotifySettingsPatch {
                sound: Some(NotifySound::None),
                ..
            }
        } if *chat == CHAT
    )));
}

#[test]
fn settings_custom_ringtones_sound_selection_and_exception_management() {
    let tone = SavedRingtone {
        id: 7771,
        access_hash: 88_123,
        file_reference: vec![3, 4],
        title: "Ocean Chime".into(),
        mime_type: "audio/mpeg".into(),
        size: 16_384,
        duration_ms: Some(2_400),
    };
    let loaded = NotifySettingsState {
        users: NotifySettingsSlot {
            loaded: true,
            config: PeerNotifyConfig::default(),
            ..NotifySettingsSlot::default()
        },
        chats: NotifySettingsSlot {
            loaded: true,
            config: PeerNotifyConfig::default(),
            ..NotifySettingsSlot::default()
        },
        broadcasts: NotifySettingsSlot {
            loaded: true,
            config: PeerNotifyConfig::default(),
            ..NotifySettingsSlot::default()
        },
        exceptions_category: Some(NotifyCategory::Users),
        exceptions: vec![NotifyExceptionEntry {
            chat: ChatId::User(909),
            title: "Bob".into(),
            config: PeerNotifyConfig {
                sound: NotifySound::Ringtone(7771),
                ..PeerNotifyConfig::default()
            },
        }],
        ringtones_loaded: true,
        ringtones: vec![tone],
        ..NotifySettingsState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(settings_snapshot(loaded), move |cmd| {
        sink.borrow_mut().push(cmd);
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();

    // 1. Assign uploaded ringtone 7771 as the Private Chats default sound.
    scroll_to(&mut robot, "notify-sound-ringtone-7771", 700.0);
    assert!(robot.find_by_tag("notify-sound-ringtone-7771").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateNotifySettings {
            target: NotifyTarget::Category(NotifyCategory::Users),
            patch: NotifySettingsPatch {
                sound: Some(NotifySound::Ringtone(7771)),
                ..
            }
        }
    )));

    // 2. Refresh saved ringtones and remove tone 7771.
    scroll_to(&mut robot, "settings-ringtones-load", 700.0);
    assert!(robot.find_by_tag("settings-ringtones-load").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadSavedRingtones))
    );

    scroll_to(&mut robot, "settings-ringtone-remove-7771", 700.0);
    assert!(robot.find_by_tag("settings-ringtone-remove-7771").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SaveRingtone {
            id: 7771,
            access_hash: 88_123,
            action: RingtoneSaveAction::Remove,
            ..
        }
    )));

    // 3. Edit and reset an existing per-chat exception from Settings.
    let bob_key = ChatId::User(909).stable_key();
    scroll_to(
        &mut robot,
        &format!("settings-notify-exception-edit-{bob_key}"),
        700.0,
    );
    assert!(
        robot
            .find_by_tag(&format!("settings-notify-exception-edit-{bob_key}"))
            .click()
    );
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadPeerNotifySettings(chat) if *chat == ChatId::User(909)
    )));

    assert!(
        robot
            .find_by_tag(&format!("settings-notify-exception-reset-{bob_key}"))
            .click()
    );
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ResetPeerNotifyException(chat) if *chat == ChatId::User(909)
    )));

    // 4. Add Exception picker lists candidate chats in Private Chats and opens PeerNotifyDialog.
    scroll_to(&mut robot, "settings-notify-exception-add-toggle", 700.0);
    assert!(
        robot
            .find_by_tag("settings-notify-exception-add-toggle")
            .click()
    );
    robot.wait_for_motion();
    let alice_key = CHAT.stable_key();
    scroll_to(
        &mut robot,
        &format!("settings-notify-exception-pick-{alice_key}"),
        700.0,
    );
    assert!(
        robot
            .find_by_tag(&format!("settings-notify-exception-pick-{alice_key}"))
            .click()
    );
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadPeerNotifySettings(chat) if *chat == CHAT
    )));
}
