// Contact creation, renaming, deletion, and opt-in address-book sync controls (`D05`).

use crangram_client::{ContactSummary, ContactsSyncState};
use cranpose::{
    prelude::{
        Column, ColumnSpec, FileFilter, FilePickerOptions, ImeAction, KeyboardOptions,
        KeyboardType, LinearArrangement, Modifier, Row, RowSpec, Text, TextFieldState,
        VerticalAlignment, composable, remember, rememberMutableStateOf, rememberOpenFileLauncher,
    },
    text::FontWeight,
};
use cranpose_coroflow::{Handle, StateFlowCollect, rememberCoroutineScope};
use cranpose_services::{
    ContactsStatus, ContactsWatch, refresh_contacts, rememberDeviceContacts,
    request_contacts_permission,
};

use crate::{
    presentation::{NewChatViewModel, SettingsViewModel},
    switch_row::{SwitchLabel, SwitchRow},
    theme::{CrangramPalette, text_style},
    widgets::{Callback, ConfirmActionRow, InputFieldSpec, PillButton, StyledTextField},
};

#[composable]
pub(crate) fn AddContactCard(palette: CrangramPalette, vm: Handle<NewChatViewModel>) {
    let expanded = rememberMutableStateOf(|| false);
    let first_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let last_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let phone_state = remember(|| TextFieldState::new("")).with(|s| *s);
    let sync_state = vm.get().contacts_sync().collectAsStateWithLifecycle().get();

    Column(
        Modifier::empty().fill_max_width(),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let is_open = expanded.get();
            PillButton(
                if is_open {
                    "Hide New Contact".to_owned()
                } else {
                    "+ New Contact".to_owned()
                },
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("new-contact-toggle"),
                move || expanded.set(!is_open),
            );
            if is_open {
                Column(
                    crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
                        .padding(12.0)
                        .test_tag("new-contact-form"),
                    ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
                    move || {
                        StyledTextField(
                            first_state,
                            InputFieldSpec::single_line("First name")
                                .with_ime_action(ImeAction::Next),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("new-contact-first"),
                            palette,
                        );
                        StyledTextField(
                            last_state,
                            InputFieldSpec::single_line("Last name (optional)")
                                .with_ime_action(ImeAction::Next),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("new-contact-last"),
                            palette,
                        );
                        StyledTextField(
                            phone_state,
                            InputFieldSpec::single_line("Phone (+15551234567)").with_keyboard(
                                KeyboardOptions {
                                    keyboard_type: KeyboardType::Phone,
                                    ime_action: ImeAction::Done,
                                    ..KeyboardOptions::default()
                                },
                            ),
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("new-contact-phone"),
                            palette,
                        );
                        PillButton(
                            "Add Contact".to_owned(),
                            palette.accent,
                            palette.text_on_accent,
                            Modifier::empty()
                                .fill_max_width()
                                .test_tag("new-contact-submit"),
                            move || {
                                vm.get().on_create_contact_by_phone(
                                    phone_state.text(),
                                    first_state.text(),
                                    last_state.text(),
                                );
                            },
                        );
                    },
                );
            }
            if let Some(err) = sync_state.error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("contacts-manage-error"),
                    text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                );
            } else if let Some(msg) = sync_state.status_message.clone() {
                Text(
                    msg,
                    Modifier::empty().test_tag("contacts-manage-status"),
                    text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                );
            }
        },
    );
}

#[composable]
pub(crate) fn EditContactCard(
    contact: ContactSummary,
    palette: CrangramPalette,
    vm: Handle<NewChatViewModel>,
    on_close: Callback,
) {
    let (initial_first, initial_last) = split_contact_name(&contact.name);
    let initial_phone = contact.phone.clone().unwrap_or_default();
    let uid = contact.user_id;
    let hash = contact.access_hash;

    let first_state = remember(|| TextFieldState::new(initial_first)).with(|s| *s);
    let last_state = remember(|| TextFieldState::new(initial_last)).with(|s| *s);
    let phone_state = remember(|| TextFieldState::new(initial_phone)).with(|s| *s);
    let confirm_delete = rememberMutableStateOf(|| false);

    Column(
        crate::glass::card(Modifier::empty().fill_max_width(), 12.0, palette)
            .padding(12.0)
            .test_tag("edit-contact-form"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            let close_hdr = on_close.clone();
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Edit Contact",
                        Modifier::empty(),
                        text_style(13.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    let c = close_hdr.clone();
                    Text(
                        "Cancel",
                        Modifier::empty()
                            .clickable(move |_| c.call())
                            .test_tag("edit-contact-cancel"),
                        text_style(12.0, FontWeight::SEMI_BOLD, palette.text_secondary),
                    );
                },
            );
            StyledTextField(
                first_state,
                InputFieldSpec::single_line("First name").with_ime_action(ImeAction::Next),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("edit-contact-first"),
                palette,
            );
            StyledTextField(
                last_state,
                InputFieldSpec::single_line("Last name").with_ime_action(ImeAction::Next),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("edit-contact-last"),
                palette,
            );
            StyledTextField(
                phone_state,
                InputFieldSpec::single_line("Phone").with_keyboard(KeyboardOptions {
                    keyboard_type: KeyboardType::Phone,
                    ime_action: ImeAction::Done,
                    ..KeyboardOptions::default()
                }),
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("edit-contact-phone"),
                palette,
            );
            let close_save = on_close.clone();
            PillButton(
                "Save Name".to_owned(),
                palette.accent,
                palette.text_on_accent,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("edit-contact-save"),
                move || {
                    vm.get().on_save_contact(
                        uid,
                        hash,
                        first_state.text(),
                        last_state.text(),
                        phone_state.text(),
                    );
                    close_save.call();
                },
            );
            if confirm_delete.get() {
                let close_del = on_close.clone();
                ConfirmActionRow(
                    "Remove from Telegram contacts?",
                    "Confirm Delete",
                    palette,
                    move || {
                        vm.get().on_delete_contact(uid);
                        confirm_delete.set(false);
                        close_del.call();
                    },
                    move || confirm_delete.set(false),
                );
            } else {
                PillButton(
                    "Delete Contact".to_owned(),
                    palette.surface,
                    palette.danger_red,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("edit-contact-delete"),
                    move || confirm_delete.set(true),
                );
            }
        },
    );
}

#[composable]
pub(crate) fn ContactsSyncSettingsCard(
    sync_state: ContactsSyncState,
    palette: CrangramPalette,
    vm: Handle<SettingsViewModel>,
) {
    let confirm_reset = rememberMutableStateOf(|| false);
    let reset_owner = rememberMutableStateOf(|| None::<crangram_client::AccountKey>);
    let import_error = vm
        .get()
        .contacts_import_error()
        .collectAsStateWithLifecycle()
        .get();
    let enabled = sync_state.sync_enabled;
    let busy = sync_state.busy || sync_state.loading_saved;
    let loading_saved = sync_state.loading_saved;
    let saved_count = sync_state.saved_contacts.len();
    let checked = sync_state.saved_checked || saved_count > 0;
    let status = sync_state.status_message;
    let error = import_error.or(sync_state.error);
    let device_contacts = rememberDeviceContacts(ContactsWatch::Paused).value();
    let device_status = device_contacts.status;
    let device_count = device_contacts.contacts.len();
    let device_status_text = match device_status {
        ContactsStatus::Ready => format!("Device address book: Ready ({device_count} contacts)"),
        ContactsStatus::Loading => "Device address book: Reading contacts…".to_owned(),
        ContactsStatus::Idle => "Device address book: Permitted".to_owned(),
        ContactsStatus::NeedsPermission => {
            "Device address book: Permission required for automatic sync".to_owned()
        }
        ContactsStatus::Denied => {
            "Device address book: Access denied in system settings".to_owned()
        }
        ContactsStatus::Unavailable => {
            "Device address book: File import mode (.vcf / .csv)".to_owned()
        }
    };

    Column(
        crate::row_group::group_part().test_tag("settings-contacts-sync-section"),
        ColumnSpec::new().vertical_arrangement(LinearArrangement::SpacedBy(8.0)),
        move || {
            Row(
                Modifier::empty().fill_max_width(),
                RowSpec::new()
                    .horizontal_arrangement(LinearArrangement::SpaceBetween)
                    .vertical_alignment(VerticalAlignment::CenterVertically),
                move || {
                    Text(
                        "Contacts & Address Book",
                        Modifier::empty(),
                        text_style(14.5, FontWeight::SEMI_BOLD, palette.text_primary),
                    );
                    Text(
                        if loading_saved {
                            "Checking…".to_owned()
                        } else if checked {
                            format!("{saved_count} saved")
                        } else {
                            "Not checked".to_owned()
                        },
                        Modifier::empty().test_tag("settings-contacts-saved-count"),
                        text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
                    );
                },
            );
            Text(
                "Sync sends new and changed names and phone numbers to Telegram. You can also import a vCard or CSV file.",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            Text(
                device_status_text.clone(),
                Modifier::empty().test_tag("settings-contacts-device-status"),
                text_style(12.0, FontWeight::MEDIUM, palette.text_muted),
            );
            if matches!(
                device_status,
                ContactsStatus::NeedsPermission | ContactsStatus::Denied
            ) {
                PillButton(
                    "Allow Address-Book Access".to_owned(),
                    palette.accent_soft,
                    palette.accent_text,
                    Modifier::empty()
                        .fill_max_width()
                        .test_tag("settings-contacts-allow-btn"),
                    request_contacts_permission,
                );
            }
            SwitchRow(
                SwitchLabel::new("Address-book sync", "settings-contacts-sync-toggle")
                    .enabled(!busy),
                enabled,
                palette,
                move |enabled| vm.get().on_set_address_book_sync_enabled(enabled),
            );
            if enabled {
                if matches!(
                    device_status,
                    ContactsStatus::Idle | ContactsStatus::Ready | ContactsStatus::Loading
                ) {
                    PillButton(
                        "Sync Device Contacts Now".to_owned(),
                        palette.accent_soft,
                        palette.accent_text,
                        Modifier::empty()
                            .fill_max_width()
                            .test_tag("settings-contacts-sync-now-btn"),
                        move || {
                            if !busy {
                                let error = refresh_contacts()
                                    .err()
                                    .map(|err| format!("Could not refresh contacts: {err}"));
                                vm.get().on_contacts_import_status(error);
                            }
                        },
                    );
                }
                cranpose::prelude::key(vm.get().contacts_owner(), move || {
                    ImportContactsButton(vm, busy, palette);
                });
            }
            Text(
                "Telegram may notify your other devices when you request a contacts export. This check only requests contacts.",
                Modifier::empty(),
                text_style(12.0, FontWeight::NORMAL, palette.text_secondary),
            );
            PillButton(
                "Check Saved Count via Export".to_owned(),
                palette.surface,
                palette.accent_text,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-contacts-refresh-saved"),
                move || {
                    if !busy {
                        vm.get().on_load_saved_contacts();
                    }
                },
            );
            PillButton(
                "Remove Numbers Without Telegram Accounts".to_owned(),
                palette.surface,
                palette.danger_red,
                Modifier::empty()
                    .fill_max_width()
                    .test_tag("settings-contacts-reset-saved"),
                move || {
                    if !busy {
                        reset_owner.set(vm.get().contacts_owner());
                        confirm_reset.set(true);
                    }
                },
            );
            crate::widgets::ConfirmActionDialog(
                confirm_reset,
                "contacts-reset",
                "Turn off sync and remove saved numbers without Telegram accounts? Your Telegram contacts and device contacts will stay.",
                "Confirm Delete Synced",
                palette,
                move || {
                    if !busy
                        && reset_owner
                            .get_non_reactive()
                            .is_some_and(|owner| Some(owner) == vm.get().contacts_owner())
                    {
                        vm.get().on_delete_synced_contacts();
                    }
                },
            );
            if let Some(msg) = status.clone() {
                Text(
                    msg,
                    Modifier::empty().test_tag("settings-contacts-status"),
                    text_style(11.5, FontWeight::MEDIUM, palette.accent_text),
                );
            }
            if let Some(err) = error.clone() {
                Text(
                    err,
                    Modifier::empty().test_tag("settings-contacts-error"),
                    text_style(11.5, FontWeight::MEDIUM, palette.danger_red),
                );
            }
        },
    );
}

fn split_contact_name(name: &str) -> (String, String) {
    let trimmed = name.trim();
    match trimmed.split_once(char::is_whitespace) {
        Some((first, rest)) => (first.trim().to_owned(), rest.trim().to_owned()),
        None => (trimmed.to_owned(), String::new()),
    }
}

// Leaving settings or disabling sync ends this chooser and its reader.
#[composable]
fn ImportContactsButton(vm: Handle<SettingsViewModel>, busy: bool, palette: CrangramPalette) {
    let scope = std::rc::Rc::downgrade(&rememberCoroutineScope().get());
    let pending = rememberMutableStateOf(|| None::<crate::data::PickerAccess>);
    let reading = rememberMutableStateOf(|| false);
    let picker = rememberOpenFileLauncher("crangram.import-contacts", move |picked| {
        let Some(scope) = scope.upgrade() else {
            return;
        };
        let Some(access) = pending.update(Option::take) else {
            return;
        };
        let settings = vm.get();
        if settings.contacts_file_access().as_ref() != Some(&access) {
            return;
        }
        let handle = match picked {
            Ok(Some(handle)) => handle,
            Ok(None) => return,
            Err(_) => {
                vm.get().on_contacts_import_status(Some(
                    "Could not select the contacts file.".to_owned(),
                ));
                return;
            }
        };
        reading.set(true);
        scope.launch(async move {
            let file = crate::data::IncomingFile::picked(handle, "contacts.csv", || {
                settings.can_read_contacts(&access)
            })
            .await;
            reading.set(false);
            settings.on_contacts_file(&access, file);
        });
    });
    let loading = reading.get();
    crate::widgets::PillButtonEnabled(
        if loading {
            "Reading contacts…"
        } else {
            "Import Address Book (.vcf / .csv)"
        }
        .to_owned(),
        palette.accent,
        palette.text_on_accent,
        !busy && !loading,
        Modifier::empty()
            .fill_max_width()
            .test_tag("settings-contacts-import-btn"),
        move || {
            if !picker.is_in_flight()
                && !reading.get_non_reactive()
                && let Some(access) = vm.get().contacts_file_access()
            {
                pending.set(Some(access));
                vm.get().on_contacts_import_status(None);
                picker.launch(
                    FilePickerOptions::default()
                        .with_title("Import contacts")
                        .with_filter(
                            FileFilter::new("Contacts", &["vcf", "vcard", "csv"]).with_mime_types(
                                &[
                                    "text/vcard",
                                    "text/x-vcard",
                                    "text/csv",
                                    "text/comma-separated-values",
                                ],
                            ),
                        ),
                );
            }
        },
    );
}
