//! Contact creation, renaming, deletion, opt-in address-book sync, and deletion of previously
//! synced contacts (`D05`) through public client commands against an in-memory MTProto server.

use std::sync::{Arc, Mutex};

use crangram_client::{
    AddressBookAction, AddressBookContact, ClientCommand, parse_contacts_file, parse_csv_contacts,
    parse_vcard_contacts,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::contacts::{AddContact, DeleteContacts, GetSaved, ImportContacts, ResetSaved},
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_user(
    id: i64,
    first_name: &str,
    last_name: Option<&str>,
    phone: Option<&str>,
    access_hash: i64,
) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
        mutual_contact: true,
        deleted: false,
        bot: false,
        bot_chat_history: false,
        bot_nochats: false,
        verified: false,
        restricted: false,
        min: false,
        bot_inline_geo: false,
        support: false,
        scam: false,
        apply_min_photo: false,
        fake: false,
        bot_attach_menu: false,
        premium: false,
        attach_menu_enabled: false,
        bot_can_edit: false,
        close_friend: false,
        stories_hidden: false,
        stories_unavailable: false,
        contact_require_premium: false,
        bot_business: false,
        bot_has_main_app: false,
        bot_forum_view: false,
        bot_forum_can_manage_topics: false,
        bot_can_manage_bots: false,
        bot_guestchat: false,
        bot_guard: false,
        bot_forum_sidebar: false,
        id,
        access_hash: Some(access_hash),
        first_name: Some(first_name.into()),
        last_name: last_name.map(str::to_owned),
        username: None,
        phone: phone.map(str::to_owned),
        photo: None,
        status: None,
        bot_info_version: None,
        restriction_reason: None,
        bot_inline_placeholder: None,
        lang_code: None,
        emoji_status: None,
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        bot_active_users: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_community_id: None,
    }))
}

#[test]
fn contacts_create_rename_delete_opt_in_sync_and_reset_saved() {
    let imported_phones = Arc::new(Mutex::new(Vec::<String>::new()));
    let renamed_names = Arc::new(Mutex::new(Vec::<(i64, String, String)>::new()));
    let deleted_ids = Arc::new(Mutex::new(Vec::<i64>::new()));
    let reset_calls = Arc::new(Mutex::new(0usize));
    let fail_next_delete = Arc::new(Mutex::new(true));
    let saved_cleared = Arc::new(Mutex::new(false));

    let imp_dc = Arc::clone(&imported_phones);
    let ren_dc = Arc::clone(&renamed_names);
    let del_dc = Arc::clone(&deleted_ids);
    let rst_dc = Arc::clone(&reset_calls);
    let fail_del_dc = Arc::clone(&fail_next_delete);
    let saved_dc = Arc::clone(&saved_cleared);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = ImportContacts::from_bytes(data) {
            let mut imported = Vec::new();
            let mut users = Vec::new();
            for (idx, c) in req.contacts.iter().enumerate() {
                lock(&imp_dc).push(c.phone.clone());
                let uid = 500 + idx as i64 + (if c.phone.ends_with("2222") { 10 } else { 0 });
                imported.push(types::ImportedContact {
                    user_id: uid,
                    client_id: c.client_id,
                });
                users.push(sample_user(
                    uid,
                    &c.first_name,
                    (!c.last_name.is_empty()).then_some(c.last_name.as_str()),
                    Some(&c.phone),
                    uid * 100,
                ));
            }
            return Reply::Result(
                types::contacts::ImportedContacts {
                    imported,
                    popular_invites: vec![],
                    retry_contacts: vec![],
                    users,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = AddContact::from_bytes(data) {
            let uid = match req.id {
                enums::InputUser::InputUser(u) => u.user_id,
                _ => 0,
            };
            lock(&ren_dc).push((uid, req.first_name, req.last_name));
            return Reply::Result(enums::Updates::TooLong(types::UpdatesTooLong).to_bytes());
        }
        if let Ok(req) = DeleteContacts::from_bytes(data) {
            for user in &req.id {
                if let enums::InputUser::InputUser(u) = user {
                    lock(&del_dc).push(u.user_id);
                }
            }
            let mut should_fail = lock(&fail_del_dc);
            if *should_fail {
                *should_fail = false;
                return Reply::Error(500, "RPC_CALL_FAIL".into());
            }
            return Reply::Result(enums::Updates::TooLong(types::UpdatesTooLong).to_bytes());
        }
        if GetSaved::from_bytes(data).is_ok() {
            let items = if *lock(&saved_dc) {
                vec![]
            } else {
                vec![types::SavedPhoneContact {
                    phone: "+15551111111".into(),
                    first_name: "Alice".into(),
                    last_name: "Smith".into(),
                    date: 1_700_000_000,
                }]
            };
            return Reply::Result(items.to_bytes());
        }
        if ResetSaved::from_bytes(data).is_ok() {
            *lock(&rst_dc) += 1;
            *lock(&saved_dc) = true;
            return Reply::Result(true.to_bytes());
        }
        Reply::Silence
    });

    let account = app
        .client
        .snapshot_ref()
        .accounts
        .active_account
        .expect("signed in");
    // 1. Address-book import is strictly opt-in: attempting import before enabling fails with zero RPC.
    app.client.dispatch(ClientCommand::AddressBook {
        account,
        action: AddressBookAction::SyncDevice(vec![AddressBookContact {
            phone: "+1 555-222-2222".into(),
            first_name: "Bob".into(),
            last_name: "Jones".into(),
        }]),
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().contacts_sync.error.is_some());
    assert!(lock(&imported_phones).is_empty());

    // 2. Manual single contact creation by phone succeeds via contacts.importContacts.
    app.client.dispatch(ClientCommand::CreateContactByPhone {
        phone: "+1 (555) 111-1111".into(),
        first_name: "Alice".into(),
        last_name: "Smith".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().contacts_sync.busy));
    assert!(
        app.client
            .snapshot_ref()
            .contacts
            .iter()
            .any(|ct| ct.user_id == 500 && ct.name == "Alice Smith")
    );

    // 3. Rename contact via contacts.addContact updates local contact name.
    app.client.dispatch(ClientCommand::SaveContact {
        user_id: 500,
        access_hash: 50_000,
        first_name: "Alicia".into(),
        last_name: "Stone".into(),
        phone: "+15551111111".into(),
        share_phone: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().contacts_sync.busy));
    assert!(
        app.client
            .snapshot_ref()
            .contacts
            .iter()
            .any(|ct| ct.user_id == 500 && ct.name == "Alicia Stone")
    );
    assert_eq!(
        *lock(&renamed_names),
        vec![(500, "Alicia".to_owned(), "Stone".to_owned())]
    );

    // 4. Failed delete keeps contact intact (no premature removal).
    app.client
        .dispatch(ClientCommand::DeleteContact { user_id: 500 });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().contacts_sync.busy));
    assert!(
        app.client
            .snapshot_ref()
            .contacts
            .iter()
            .any(|ct| ct.user_id == 500)
    );
    assert!(app.client.snapshot_ref().contacts_sync.error.is_some());

    // 5. Confirmed delete removes contact.
    app.client
        .dispatch(ClientCommand::DeleteContact { user_id: 500 });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().contacts_sync.busy));
    assert!(
        !app.client
            .snapshot_ref()
            .contacts
            .iter()
            .any(|ct| ct.user_id == 500)
    );

    // 6. Opt-in address-book sync imports deduplicated entries and loads saved count.
    app.client.dispatch(ClientCommand::AddressBook {
        account,
        action: AddressBookAction::SetSync(true),
    });
    app.client.dispatch(ClientCommand::AddressBook {
        account,
        action: AddressBookAction::SyncDevice(vec![
            AddressBookContact {
                phone: "+1 555-222-2222".into(),
                first_name: "Bob".into(),
                last_name: "Jones".into(),
            },
            AddressBookContact {
                phone: "+15552222222".into(),
                first_name: "Bob Duplicate".into(),
                last_name: String::new(),
            },
        ]),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().contacts_sync;
        !s.busy && !s.loading_saved && s.last_imported_count == 1
    }));
    assert_eq!(
        app.client.snapshot_ref().contacts_sync.saved_contacts.len(),
        1
    );

    // The export puts a birthday in column three. Both named phone columns
    // must reach Telegram. A second copy in a vCard must not add the extension.
    let csv = concat!(
        "\u{feff}Family Name,Given Name,Birthday,Notes,Phone 1 - Value,Phone 2 - Value\r\n",
        "Example,Ada,2000-01-01,\"first line,\r\nsecond line\",+1 202 555 0101,+1 202 555 0102\r\n",
    );
    let mut contacts = parse_contacts_file("export.csv", csv.as_bytes()).expect("CSV");
    assert_eq!(contacts[0].first_name, "Ada");
    let vcf = b"BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Ada Example\r\nitem1.TEL;VALUE=uri:tel:+12025550101;ext=42\r\nEND:VCARD\r\n";
    contacts.extend(parse_contacts_file("same.vcf", vcf).expect("vCard"));
    lock(&imported_phones).clear();
    app.client.dispatch(ClientCommand::AddressBook {
        account,
        action: AddressBookAction::ImportFile(contacts),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let state = &c.snapshot_ref().contacts_sync;
        !state.busy && !state.loading_saved && state.last_imported_count == 2
    }));
    assert_eq!(
        *lock(&imported_phones),
        vec!["+12025550101", "+12025550102"]
    );
    assert!(
        parse_contacts_file(
            "no-phone.csv",
            b"Name,Notes,Birthday\nAda,January,2000-01-01"
        )
        .is_err()
    );

    // 7. Delete previously synced contacts calls contacts.resetSaved and clears saved_contacts.
    let other = crangram_client::AccountKey::new(account.env, account.user_id + 1);
    app.client.dispatch(ClientCommand::AddressBook {
        account: other,
        action: AddressBookAction::RemoveSavedNumbers,
    });
    app.client.tick();
    assert_eq!(*lock(&reset_calls), 0);
    assert!(app.client.snapshot_ref().contacts_sync.sync_enabled);
    app.client.dispatch(ClientCommand::AddressBook {
        account,
        action: AddressBookAction::RemoveSavedNumbers,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().contacts_sync.busy));
    assert_eq!(*lock(&reset_calls), 1);
    assert!(
        app.client
            .snapshot_ref()
            .contacts_sync
            .saved_contacts
            .is_empty()
    );
}

#[test]
fn vcard_and_csv_parsers_extract_phone_contacts() {
    let vcf = "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Lovelace;Ada;;;\r\nFN:Ada Lovelace\r\nTEL;TYPE=CELL:+44 7700 900123\r\nEND:VCARD\r\n";
    let parsed_vcf = parse_vcard_contacts(vcf);
    assert_eq!(parsed_vcf.len(), 1);
    assert_eq!(parsed_vcf[0].first_name, "Ada");
    assert_eq!(parsed_vcf[0].last_name, "Lovelace");
    assert_eq!(parsed_vcf[0].phone, "+447700900123");

    let csv = "first_name,last_name,phone\nGrace,Hopper,+1 555-333-4444\n";
    let parsed_csv = parse_csv_contacts(csv);
    assert_eq!(parsed_csv.len(), 1);
    assert_eq!(parsed_csv[0].first_name, "Grace");
    assert_eq!(parsed_csv[0].last_name, "Hopper");
    assert_eq!(parsed_csv[0].phone, "+15553334444");

    assert!(parse_contacts_file("book.vcf", vcf.as_bytes()).is_ok());
    assert!(parse_contacts_file("empty.csv", b"first_name,phone\n").is_err());
}

#[test]
fn contacts_retry_only_import_and_undecodable_save_delete_updates_report_errors() {
    let return_retry_only = Arc::new(Mutex::new(true));
    let retry_dc = Arc::clone(&return_retry_only);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = ImportContacts::from_bytes(data) {
            if *lock(&retry_dc) {
                let retry_contacts: Vec<i64> = req.contacts.iter().map(|c| c.client_id).collect();
                return Reply::Result(
                    types::contacts::ImportedContacts {
                        imported: vec![],
                        popular_invites: vec![],
                        retry_contacts,
                        users: vec![],
                    }
                    .to_bytes(),
                );
            }
            let first = &req.contacts[0];
            return Reply::Result(
                types::contacts::ImportedContacts {
                    imported: vec![types::ImportedContact {
                        user_id: 700,
                        client_id: first.client_id,
                    }],
                    popular_invites: vec![],
                    retry_contacts: vec![],
                    users: vec![sample_user(
                        700,
                        &first.first_name,
                        (!first.last_name.is_empty()).then_some(first.last_name.as_str()),
                        Some(&first.phone),
                        70_000,
                    )],
                }
                .to_bytes(),
            );
        }
        if AddContact::from_bytes(data).is_ok() || DeleteContacts::from_bytes(data).is_ok() {
            // Deliberately undecodable Updates payload.
            return Reply::Result(vec![0xde, 0xad, 0xbe, 0xef]);
        }
        Reply::Silence
    });

    // 1. Single contact creation returning zero imports + retry_contacts must surface error, NOT "Contact added".
    app.client.dispatch(ClientCommand::CreateContactByPhone {
        phone: "+1 555-888-0001".into(),
        first_name: "Retry".into(),
        last_name: "Person".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().contacts_sync.busy));
    assert!(
        app.client.snapshot_ref().contacts_sync.error.is_some(),
        "retry-only single contact import must report an error"
    );
    assert_ne!(
        app.client
            .snapshot_ref()
            .contacts_sync
            .status_message
            .as_deref(),
        Some("Contact added")
    );
    assert_eq!(app.client.snapshot_ref().contacts_sync.last_retry_count, 1);

    let account = app
        .client
        .snapshot_ref()
        .accounts
        .active_account
        .expect("signed in");
    // 2. Address-book import returning zero imports + retry_contacts also reports an error.
    app.client.dispatch(ClientCommand::AddressBook {
        account,
        action: AddressBookAction::SetSync(true),
    });
    app.client.dispatch(ClientCommand::AddressBook {
        account,
        action: AddressBookAction::SyncDevice(vec![AddressBookContact {
            phone: "+1 555-888-0002".into(),
            first_name: "Book".into(),
            last_name: "Retry".into(),
        }]),
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().contacts_sync.busy));
    assert!(app.client.snapshot_ref().contacts_sync.error.is_some());
    assert!(
        app.client
            .snapshot_ref()
            .contacts_sync
            .status_message
            .is_none()
    );

    // Seed contact 700 cleanly so we can test undecodable SaveContact & DeleteContact responses.
    *lock(&return_retry_only) = false;
    app.client.dispatch(ClientCommand::CreateContactByPhone {
        phone: "+1 555-888-0003".into(),
        first_name: "Original".into(),
        last_name: "Name".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.contacts_sync.busy && s.contacts.iter().any(|ct| ct.user_id == 700)
    }));

    // 3. Undecodable Updates reply on SaveContact must report error and NOT rename contact.
    app.client.dispatch(ClientCommand::SaveContact {
        user_id: 700,
        access_hash: 70_000,
        first_name: "Corrupted".into(),
        last_name: "Rename".into(),
        phone: "+15558880003".into(),
        share_phone: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().contacts_sync.busy));
    assert!(app.client.snapshot_ref().contacts_sync.error.is_some());
    assert!(
        app.client
            .snapshot_ref()
            .contacts_sync
            .status_message
            .is_none()
    );
    assert!(
        app.client
            .snapshot_ref()
            .contacts
            .iter()
            .any(|ct| ct.user_id == 700 && ct.name == "Original Name"),
        "undecodable SaveContact reply must not mutate local contact name"
    );

    // 4. Undecodable Updates reply on DeleteContact must report error and NOT delete contact.
    app.client
        .dispatch(ClientCommand::DeleteContact { user_id: 700 });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().contacts_sync.busy));
    assert!(app.client.snapshot_ref().contacts_sync.error.is_some());
    assert!(
        app.client
            .snapshot_ref()
            .contacts_sync
            .status_message
            .is_none()
    );
    assert!(
        app.client
            .snapshot_ref()
            .contacts
            .iter()
            .any(|ct| ct.user_id == 700),
        "undecodable DeleteContact reply must not remove local contact"
    );
}

#[test]
fn a_new_contact_cancels_the_review_before_either_delete_call() {
    use crangram_tl::api::functions::contacts::GetContacts;
    let server = Arc::new(Mutex::new(vec![711_i64]));
    let book = Arc::clone(&server);
    let mutations = Arc::new(Mutex::new(Vec::<Vec<i64>>::new()));
    let received = Arc::clone(&mutations);
    let mut app = SignedIn::new(move |data| {
        if GetContacts::from_bytes(data).is_ok() {
            let ids = lock(&book);
            return Reply::Result(
                types::contacts::Contacts {
                    contacts: ids
                        .iter()
                        .map(|&user_id| types::Contact {
                            user_id,
                            mutual: true,
                        })
                        .collect(),
                    saved_count: ids.len() as i32,
                    users: ids
                        .iter()
                        .map(|&id| sample_user(id, "Example", None, None, id * 100))
                        .collect(),
                }
                .to_bytes(),
            );
        }
        if ResetSaved::from_bytes(data).is_ok() {
            lock(&received).push(Vec::new());
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = DeleteContacts::from_bytes(data) {
            let ids = req
                .id
                .into_iter()
                .map(|user| match user {
                    enums::InputUser::InputUser(input) => input.user_id,
                    _ => panic!("only reviewed user IDs are valid"),
                })
                .collect::<Vec<_>>();
            lock(&book).retain(|id| !ids.contains(id));
            lock(&received).push(ids);
            return Reply::Result(enums::Updates::TooLong(types::UpdatesTooLong).to_bytes());
        }
        Reply::Silence
    });
    app.client.dispatch(ClientCommand::RefreshDialogs);
    assert!(app.tick_until(|c| c.snapshot_ref().contacts.len() == 1));
    let account = app
        .client
        .snapshot_ref()
        .accounts
        .active_account
        .expect("signed in");
    let confirm = |reviewed| ClientCommand::AddressBook {
        account,
        action: AddressBookAction::RemoveAll { reviewed },
    };
    lock(&server).push(712);
    app.client.dispatch(confirm(vec![711]));
    assert!(app.tick_until(|c| {
        let snap = c.snapshot_ref();
        snap.contacts.len() == 2 && !snap.contacts_sync.busy && snap.contacts_sync.error.is_some()
    }));
    assert!(lock(&mutations).is_empty());
    app.client.dispatch(confirm(vec![712, 711]));
    assert!(app.tick_until(
        |c| c.snapshot_ref().contacts.is_empty() && !c.snapshot_ref().contacts_sync.busy
    ));
    assert_eq!(*lock(&mutations), vec![Vec::new(), vec![711, 712]]);
    assert!(!app.client.snapshot_ref().contacts_sync.sync_enabled);
}
