//! Headless UI tests for creating, renaming, deleting contacts, opt-in address-book sync,
//! and deleting previously synced contacts (`D05`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{ClientCommand, ContactSummary, ContactsSyncState, SavedPhoneContact};
use scroll::scroll_to;
use support::{conversation, render};

#[test]
fn new_chat_dialog_creates_renames_and_deletes_contacts_with_confirmation() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.contacts = vec![ContactSummary {
        user_id: 42,
        access_hash: 9_999,
        name: "Alice Smith".into(),
        username: Some("alice".into()),
        phone: Some("+15551111111".into()),
        online: true,
    }];

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("open-new-chat-btn").click());
    robot.wait_for_motion();

    // Create contact by phone
    assert!(robot.find_by_tag("new-contact-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("new-contact-first").click());
    assert!(robot.shell_mut().on_paste("Bob"));
    assert!(robot.find_by_tag("new-contact-phone").click());
    assert!(robot.shell_mut().on_paste("+15552222222"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("new-contact-submit").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::CreateContactByPhone { phone, first_name, .. }
                if phone == "+15552222222" && first_name == "Bob"
        )),
        "expected CreateContactByPhone: {:?}",
        commands.borrow()
    );

    // Hide new contact form so contact list is directly visible, then open Edit on Alice.
    assert!(robot.find_by_tag("new-contact-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("contact-edit-42").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("edit-contact-save").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SaveContact {
                user_id: 42,
                access_hash: 9_999,
                first_name,
                last_name,
                ..
            } if first_name == "Alice" && last_name == "Smith"
        )),
        "expected SaveContact: {:?}",
        commands.borrow()
    );

    // Re-open Edit on Alice and delete with 2-step confirmation.
    assert!(robot.find_by_tag("contact-edit-42").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("edit-contact-delete").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteContact { .. })),
        "delete contact must require confirmation"
    );
    assert!(robot.find_by_text("Confirm Delete").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteContact { user_id: 42 })),
        "confirmation must dispatch DeleteContact: {:?}",
        commands.borrow()
    );
}

#[test]
fn settings_address_book_sync_opt_in_and_reset_saved_confirmation() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.contacts_sync = ContactsSyncState {
        sync_enabled: false,
        saved_contacts: vec![SavedPhoneContact {
            phone: "+15551111111".into(),
            first_name: "Alice".into(),
            last_name: String::new(),
            date: 1_700_000_000,
        }],
        ..ContactsSyncState::default()
    };

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();

    // Import button stays hidden while opted out.
    scroll_to(&mut robot, "settings-contacts-sync-toggle", 700.0);
    assert!(!robot.find_by_tag("settings-contacts-import-btn").exists());
    assert!(robot.find_by_tag("settings-contacts-sync-toggle").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SetAddressBookSyncEnabled(true))),
        "toggle must opt in: {:?}",
        commands.borrow()
    );

    scroll_to(&mut robot, "settings-contacts-refresh-saved", 700.0);
    assert!(robot.find_by_tag("settings-contacts-refresh-saved").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadSavedContacts)),
        "refresh must dispatch LoadSavedContacts"
    );

    scroll_to(&mut robot, "settings-contacts-reset-saved", 700.0);
    assert!(robot.find_by_tag("settings-contacts-reset-saved").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteSyncedContacts)),
        "delete synced contacts must require confirmation"
    );
    robot.find_by_tag("contacts-reset-dialog").assert_exists();
    assert!(robot.find_by_tag("contacts-reset-cancel").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("contacts-reset-dialog").exists());
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteSyncedContacts))
    );
    assert!(robot.find_by_tag("settings-contacts-reset-saved").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Confirm Delete Synced").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteSyncedContacts)),
        "confirmation must dispatch DeleteSyncedContacts: {:?}",
        commands.borrow()
    );
}
