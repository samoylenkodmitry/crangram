//! Headless UI tests for account privacy rules and per-peer exceptions (`A06`).

#![cfg(feature = "preview")]

#[path = "support/choice.rs"]
mod choice;
#[path = "support/scroll.rs"]
mod scroll;
#[path = "support/settings.rs"]
mod settings;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ChatId, ClientCommand, ContactSummary, PrivacyAudience, PrivacySettingKind,
    PrivacySettingsState,
};
use scroll::scroll_to;
use support::{conversation, render};

#[test]
fn settings_privacy_dialog_edits_audience_and_per_peer_exceptions_past_24_contacts() {
    for selected in PrivacySettingKind::ALL {
        if selected != PrivacySettingKind::PhoneDiscovery {
            save_exceptions(selected);
        }
    }
}

fn save_exceptions(selected: PrivacySettingKind) {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.privacy_settings = PrivacySettingsState::default();
    for (_, rule) in &mut snap.privacy_settings.entries {
        rule.loaded = true;
    }
    snap.contacts = (1..=25)
        .map(|i| ContactSummary {
            user_id: i,
            access_hash: i * 100,
            name: format!("Contact {i}"),
            username: None,
            phone: None,
            online: false,
        })
        .collect();
    let mut group = snap.dialogs[0].clone();
    group.id = ChatId::Group(700);
    group.title = "Core Team".into();
    snap.dialogs.push(group);

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    support::open_settings(&mut robot);
    robot.wait_for_motion();

    scroll_to(&mut robot, "settings-privacy", 700.0);
    assert!(robot.find_by_tag("settings-privacy").click());
    robot.wait_for_motion();

    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadPrivacySettings)),
        "opening Privacy must load all categories"
    );
    assert!(!robot.find_by_tag("privacy-kind-phone-discovery").exists());
    for kind in PrivacySettingKind::ALL {
        if kind == PrivacySettingKind::PhoneDiscovery {
            continue;
        }
        assert!(
            robot
                .find_by_tag(&format!("privacy-kind-{}", kind.slug()))
                .exists(),
            "missing privacy category {}",
            kind.slug()
        );
    }

    let category = format!("privacy-kind-{}", selected.slug());
    scroll_to(&mut robot, &category, 700.0);
    assert!(robot.find_by_tag(&category).click());
    robot.wait_for_motion();
    let audience = if selected == PrivacySettingKind::FreeMessages {
        robot.find_by_tag("privacy-fee-info").assert_exists();
        assert!(!robot.find_by_tag("privacy-audience-nobody").exists());
        assert!(!robot.find_by_tag("privacy-add-never").exists());
        PrivacyAudience::MyContacts
    } else {
        assert!(robot.find_by_tag("privacy-audience-nobody").click());
        robot.wait_for_motion();
        PrivacyAudience::Nobody
    };

    // Add 25th contact (verifies no 24-contact truncation) + group chat into Always Allow.
    assert!(robot.find_by_tag("privacy-add-always").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "privacy-always-user-25", 700.0);
    assert!(robot.find_by_tag("privacy-always-user-25").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "privacy-always-chat-700", 700.0);
    assert!(robot.find_by_tag("privacy-always-chat-700").click());
    robot.wait_for_motion();

    scroll_to(&mut robot, "privacy-save", 700.0);
    assert!(robot.find_by_tag("privacy-save").click());
    robot.wait_for_motion();

    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SetPrivacySetting(update)
                if update.kind == selected
                    && update.audience == audience
                    && update.always_allow_users == vec![25]
                    && update.always_allow_chats == vec![700]
        )),
        "expected SetPrivacySetting with user 25 and chat 700: {:?}",
        commands.borrow()
    );
}

#[test]
fn the_editor_waits_for_server_exceptions_and_follows_remote_changes() {
    use coroflow::MutableStateFlow;
    use crangram_client::PrivacyPeerEntry;
    use crangram_ui::PreviewCommands;
    let mut snap = conversation();
    snap.active_chat = None;
    snap.privacy_settings.loading = true;
    let server = MutableStateFlow::new(snap.clone());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = support::render_with_insets(
        snap,
        PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
            .with_snapshots(server.as_state_flow()),
        None,
        cranpose::prelude::EdgeInsets::default(),
    );
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-privacy", 700.0);
    assert!(robot.find_by_tag("settings-privacy").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("privacy-kind-phone-number").click());
    robot.wait_for_motion();
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("privacy-save").exists());
    for tag in ["privacy-back", "privacy-refresh", "privacy-close"] {
        let bounds = robot.find_by_tag(tag).bounds().expect("action");
        assert!(
            bounds.x >= 0.0 && bounds.x + bounds.width <= 320.0,
            "{tag}: {bounds:?}"
        );
    }
    for id in [41, 42] {
        let mut updated = server.value();
        updated.privacy_settings.loading = false;
        let rule = updated
            .privacy_settings
            .rule_mut(PrivacySettingKind::PhoneNumber)
            .expect("phone");
        rule.loaded = true;
        rule.audience = PrivacyAudience::Nobody;
        rule.always_allow_users = vec![PrivacyPeerEntry {
            id,
            name: format!("Person {id}"),
            is_chat: false,
        }];
        server.set(updated);
        robot.wait_for_motion();
        robot.find_by_tag("privacy-editor").assert_exists();
    }
    assert!(robot.find_by_tag("privacy-add-always").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("privacy-always-user-41").exists());
    choice::assert_checkbox(
        &mut robot,
        "privacy-always-user-42",
        choice::Check {
            checked: true,
            enabled: true,
        },
    );
    // This person appears only in the server rule. Moving the exception must remove its opposite.
    assert!(robot.find_by_tag("privacy-add-never").click());
    robot.wait_for_motion();
    choice::assert_checkbox(
        &mut robot,
        "privacy-never-user-42",
        choice::Check {
            checked: false,
            enabled: true,
        },
    );
    assert!(robot.find_by_tag("privacy-never-user-42").click());
    robot.wait_for_motion();
    choice::assert_checkbox(
        &mut robot,
        "privacy-never-user-42",
        choice::Check {
            checked: true,
            enabled: true,
        },
    );
    scroll_to(&mut robot, "privacy-save", 600.0);
    assert!(robot.find_by_tag("privacy-save").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| {
        matches!(
            cmd,
            ClientCommand::SetPrivacySetting(edit)
                if edit.audience == PrivacyAudience::Nobody && edit.never_allow_users == [42] && edit.always_allow_users.is_empty()
        )
    }));
}

#[test]
fn narrow_privacy_editor_returns_to_the_selected_category() {
    let mut snap = conversation();
    snap.active_chat = None;
    for (_, rule) in &mut snap.privacy_settings.entries {
        rule.loaded = true;
    }
    let safe = cranpose::prelude::EdgeInsets::from_components(0.0, 47.0, 0.0, 34.0);
    let mut robot =
        support::render_with_insets(snap, crangram_ui::PreviewCommands::new(|_| {}), None, safe);
    robot.set_viewport(320, 400);
    robot.wait_for_motion();
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    settings::tap_setting(&mut robot, "settings-privacy");
    let sheet = robot.find_by_tag("privacy-sheet").bounds().expect("sheet");
    let category = "privacy-kind-voice-messages";
    let bottom = sheet.y + sheet.height - safe.bottom;
    let start = robot.find_by_tag(category).center().expect("last category");
    assert!(start.y > bottom, "category {start:?}, sheet {sheet:?}");
    scroll_to(&mut robot, category, bottom);
    let at = robot
        .find_by_tag(category)
        .center()
        .expect("voice messages");
    assert!(robot.find_by_tag(category).click());
    robot.wait_for_motion();
    robot.find_by_tag("privacy-editor").assert_exists();
    let back = robot.find_by_tag("privacy-back").bounds().expect("back");
    assert!(back.y >= safe.top, "back action clipped: {back:?}");
    assert!(robot.find_by_tag("privacy-back").click());
    robot.wait_for_motion();
    let returned = robot
        .find_by_tag(category)
        .center()
        .expect("voice messages");
    assert_eq!(returned, at);
    let tree =
        cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("categories");
    let row = tree.find_by_tag(category).expect("voice messages");
    assert!(row.clickable && row.focusable);
    assert_eq!(row.widget_role, Some(cranpose::SemanticsWidgetRole::Button));
    assert!(robot.find_by_tag(category).click());
    robot.wait_for_motion();
    let tree = cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("editor");
    let header = tree.find_by_tag("privacy-title").expect("title");
    assert!(header.focusable && !header.clickable);
    use cranpose::prelude::{Key, KeyEvent};
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("privacy-editor").exists());
    assert_eq!(robot.find_by_tag(category).center(), Some(at));
}

#[test]
fn a_hidden_phone_number_has_its_own_discovery_audience_without_exceptions() {
    let mut snap = conversation();
    snap.active_chat = None;
    for (kind, rule) in &mut snap.privacy_settings.entries {
        rule.loaded = true;
        rule.audience = if *kind == PrivacySettingKind::PhoneNumber {
            PrivacyAudience::Nobody
        } else {
            PrivacyAudience::Everybody
        };
    }
    let sent = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::SetPrivacySetting(update) = cmd {
            log.borrow_mut().push(update);
        }
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-privacy", 700.0);
    assert!(robot.find_by_tag("settings-privacy").click());
    robot.wait_for_motion();
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("privacy-kind-phone-discovery").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("privacy-add-always").exists());
    assert!(!robot.find_by_tag("privacy-add-never").exists());
    assert!(!robot.find_by_tag("privacy-audience-nobody").exists());
    assert!(robot.find_by_tag("privacy-audience-contacts").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("privacy-save").click());
    robot.wait_for_motion();
    let saved = sent.borrow();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].kind.slug(), "phone-discovery");
    assert_eq!(saved[0].audience, PrivacyAudience::MyContacts);
    assert_eq!(saved[0].original.audience, PrivacyAudience::Everybody);
}
