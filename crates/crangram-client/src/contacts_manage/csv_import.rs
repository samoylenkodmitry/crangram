//! Named exports can place phone numbers after unrelated fields such as a
//! birthday. Only phone columns may supply numbers when a header is present.
use csv::{ReaderBuilder, StringRecord, Trim};

use super::{AddressBookContact, contact_names, contact_number};

#[derive(Default)]
struct Columns {
    first: Option<usize>,
    last: Option<usize>,
    full: Option<usize>,
    phones: Vec<usize>,
}

impl Columns {
    fn from_header(row: &StringRecord) -> Option<Self> {
        let mut cols = Self::default();
        for (index, field) in row.iter().enumerate() {
            // Phone 1 - Value and Phone 2 - Value both hold numbers.
            let heading = field
                .chars()
                .filter(char::is_ascii_alphabetic)
                .collect::<String>()
                .to_ascii_lowercase();
            match heading.as_str() {
                "firstname" | "givenname" => cols.first = Some(index),
                "lastname" | "familyname" | "surname" => cols.last = Some(index),
                "name" | "fullname" | "displayname" => cols.full = Some(index),
                "phone" | "phonevalue" | "phonenumber" | "telephone" | "tel" | "mobile"
                | "mobilephone" | "cellphone" | "homephone" | "businessphone" | "workphone"
                | "otherphone" | "mainphone" => cols.phones.push(index),
                _ => {}
            }
        }
        let named = cols.first.is_some() || cols.last.is_some() || cols.full.is_some();
        (named && !cols.phones.is_empty()).then_some(cols)
    }

    fn append(&self, row: &StringRecord, out: &mut Vec<AddressBookContact>) {
        let field = |index: Option<usize>| index.and_then(|i| row.get(i)).unwrap_or_default();
        let (first_name, last_name) =
            contact_names(field(self.first), field(self.last), field(self.full));
        if first_name.is_empty() {
            return;
        }
        for &column in &self.phones {
            for value in field(Some(column)).split(":::") {
                if let Some(phone) = contact_number(value) {
                    out.push(AddressBookContact {
                        phone,
                        first_name: first_name.clone(),
                        last_name: last_name.clone(),
                    });
                }
            }
        }
    }
}

/// Reads named address-book exports or headerless name and phone records.
#[must_use]
pub fn parse_csv_contacts(input: &str) -> Vec<AddressBookContact> {
    let input = input.trim_start_matches('\u{feff}').trim_start();
    let mut reader = ReaderBuilder::new()
        .has_headers(false)
        .trim(Trim::All)
        .flexible(true)
        .from_reader(input.as_bytes());
    let mut rows = reader.records();
    let Some(Ok(first)) = rows.next() else {
        return Vec::new();
    };
    // Positional import is only safe when the first record is actual
    // contact data. Do not guess the phone column of an unfamiliar export.
    let positional = matches!(first.len(), 2 | 3)
        && first
            .get(first.len() - 1)
            .and_then(contact_number)
            .is_some();
    let mut contacts = Vec::new();
    if positional {
        let full = Columns {
            full: Some(0),
            phones: vec![1],
            ..Default::default()
        };
        let parts = Columns {
            first: Some(0),
            last: Some(1),
            phones: vec![2],
            ..Default::default()
        };
        for row in std::iter::once(first).chain(rows.flatten()) {
            match row.len() {
                2 => full.append(&row, &mut contacts),
                3 => parts.append(&row, &mut contacts),
                _ => {}
            }
        }
    } else if let Some(columns) = Columns::from_header(&first) {
        for row in rows.flatten() {
            if row.len() == first.len() {
                columns.append(&row, &mut contacts);
            }
        }
    }
    contacts
}
