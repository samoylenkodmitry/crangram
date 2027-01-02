//! Contact creation, renaming, deletion, opt-in address-book import, and deletion of
//! previously synced contacts (`D05`).

mod csv_import;
pub use csv_import::parse_csv_contacts;

/// An address-book action authorized for one signed-in account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddressBookAction {
    /// Persist the user's device sync preference.
    SetSync(bool),
    /// Submit an opted-in device snapshot.
    SyncDevice(Vec<AddressBookContact>),
    /// Import only the file selected by the user.
    ImportFile(Vec<AddressBookContact>),
    /// Check the saved count through a contacts-only export.
    CheckSaved,
    /// Stop sync and remove numbers without Telegram accounts.
    RemoveSavedNumbers,
    /// Also remove the exact set of Telegram contacts from the confirmation screen.
    RemoveAll {
        /// Contact IDs shown before confirmation, excluding the signed-in user.
        reviewed: Vec<i64>,
    },
}

/// One address-book contact entry supplied for opt-in Telegram import (`contacts.importContacts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressBookContact {
    /// International phone number (digits and optional leading `+`).
    pub phone: String,
    /// Contact first name (required by Telegram).
    pub first_name: String,
    /// Optional contact last name.
    pub last_name: String,
}

/// One previously synced phone contact returned by `contacts.getSaved`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPhoneContact {
    /// Phone number stored on Telegram's server.
    pub phone: String,
    /// Stored first name.
    pub first_name: String,
    /// Stored last name.
    pub last_name: String,
    /// Unix timestamp when Telegram recorded the synced contact.
    pub date: i32,
}

/// Account-wide contact management & opt-in address-book sync state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContactsSyncState {
    /// Whether the user has explicitly opted in to address-book contact syncing.
    pub sync_enabled: bool,
    /// Whether a contact create/rename/delete/import/reset RPC is currently in flight.
    pub busy: bool,
    /// Whether `contacts.getSaved` is currently loading.
    pub loading_saved: bool,
    /// A complete saved list has arrived for this account.
    pub saved_checked: bool,
    /// Telegram requires a user-requested export before it can return the list.
    pub export_required: bool,
    /// Previously synced contacts currently stored on Telegram's server (`contacts.getSaved`).
    pub saved_contacts: Vec<SavedPhoneContact>,
    /// Number of contacts imported in the most recent address-book sync run.
    pub last_imported_count: usize,
    /// Number of entries Telegram asked to retry in the most recent import.
    pub last_retry_count: usize,
    /// Latest human-readable status message from a contact operation.
    pub status_message: Option<String>,
    /// Latest RPC, validation, or connectivity error message.
    pub error: Option<String>,
}

/// Normalizes a phone string for deduplication and Telegram submission.
#[must_use]
pub fn normalize_phone(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut out = String::with_capacity(trimmed.len());
    for (idx, ch) in trimmed.chars().enumerate() {
        if ch.is_ascii_digit() || (ch == '+' && idx == 0) {
            out.push(ch);
        }
    }
    out
}

/// Parses contacts from a vCard (`.vcf`) or CSV (`.csv`) address-book export.
///
/// # Errors
/// Returns an error string when the file is not valid UTF-8 or contains no usable phone contacts.
pub fn parse_contacts_file(
    file_name: &str,
    bytes: &[u8],
) -> Result<Vec<AddressBookContact>, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Contact file must be valid UTF-8 text (.vcf or .csv)".to_owned())?;
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let lower = file_name.to_ascii_lowercase();
    let contacts = if lower.ends_with(".vcf")
        || lower.ends_with(".vcard")
        || text
            .lines()
            .next()
            .is_some_and(|line| line.trim().eq_ignore_ascii_case("BEGIN:VCARD"))
    {
        parse_vcard_contacts(text)
    } else {
        parse_csv_contacts(text)
    };
    if contacts.is_empty() {
        return Err("No contacts with a name and phone number were found in that file".to_owned());
    }
    Ok(contacts)
}

/// Parses vCard 2.1/3.0/4.0 contact entries with line unfolding.
#[must_use]
pub fn parse_vcard_contacts(input: &str) -> Vec<AddressBookContact> {
    let mut unfolded = Vec::<String>::new();
    for raw_line in input.trim_start_matches('\u{feff}').lines() {
        let line = raw_line.trim_end_matches('\r');
        if (line.starts_with(' ') || line.starts_with('\t'))
            && let Some(last) = unfolded.last_mut()
        {
            last.push_str(line.trim_start());
        } else {
            unfolded.push(line.to_owned());
        }
    }

    let mut contacts = Vec::new();
    let mut in_card = false;
    let mut first_name = String::new();
    let mut last_name = String::new();
    let mut full_name = String::new();
    let mut phones = Vec::<String>::new();

    for line in unfolded {
        let upper = line.to_ascii_uppercase();
        if upper == "BEGIN:VCARD" {
            in_card = true;
            first_name.clear();
            last_name.clear();
            full_name.clear();
            phones.clear();
            continue;
        }
        if upper == "END:VCARD" {
            if in_card {
                let (resolved_first, resolved_last) =
                    contact_names(&first_name, &last_name, &full_name);
                if !resolved_first.is_empty() {
                    for phone in &phones {
                        contacts.push(AddressBookContact {
                            phone: phone.clone(),
                            first_name: resolved_first.clone(),
                            last_name: resolved_last.clone(),
                        });
                    }
                }
            }
            in_card = false;
            continue;
        }
        if !in_card {
            continue;
        }
        let Some((key_part, value_raw)) = line.split_once(':') else {
            continue;
        };
        let prop = key_part
            .split(';')
            .next()
            .unwrap_or_default()
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_uppercase();
        let value = value_raw.trim();
        match prop.as_str() {
            "FN" if full_name.is_empty() => {
                value.clone_into(&mut full_name);
            }
            "N" => {
                let mut parts = value.split(';');
                let family = parts.next().unwrap_or_default().trim();
                let given = parts.next().unwrap_or_default().trim();
                if !given.is_empty() {
                    given.clone_into(&mut first_name);
                }
                if !family.is_empty() {
                    family.clone_into(&mut last_name);
                }
            }
            "TEL" => {
                if let Some(number) = contact_number(value) {
                    phones.push(number);
                }
            }
            _ => {}
        }
    }
    contacts
}

// A telephone URI may carry an extension or dial pauses. Those digits
// belong to the local switchboard, never to the Telegram account.
fn contact_number(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let value = raw
        .get(..4)
        .filter(|s| s.eq_ignore_ascii_case("tel:"))
        .map_or(raw, |_| &raw[4..]);
    let number = value.split([';', ',']).next()?.trim();
    if !number.chars().all(|c| {
        c.is_ascii_digit() || c.is_whitespace() || matches!(c, '+' | '-' | '(' | ')' | '.')
    }) || number.strip_prefix('+').unwrap_or(number).contains('+')
    {
        return None;
    }
    let phone = normalize_phone(number);
    (phone.trim_start_matches('+').len() >= 5).then_some(phone)
}

fn contact_names(first: &str, last: &str, full: &str) -> (String, String) {
    if !first.is_empty() {
        return (first.to_owned(), last.to_owned());
    }
    if !full.is_empty() {
        return split_full_name(full);
    }
    (last.to_owned(), String::new())
}

fn split_full_name(full: &str) -> (String, String) {
    let trimmed = full.trim();
    match trimmed.split_once(char::is_whitespace) {
        Some((first, rest)) => (first.trim().to_owned(), rest.trim().to_owned()),
        None => (trimmed.to_owned(), String::new()),
    }
}
