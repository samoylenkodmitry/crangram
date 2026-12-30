//! Pure-Rust offline archive parser and search engine for CranGram JSON exports
//! (`crangram-export.json`) and Telegram Desktop exports (`result.json`) (`README.md:1037`).

use std::collections::BTreeMap;

use thiserror::Error;

/// Maximum UTF-8 JSON export size accepted by the offline archive browser (32 MiB).
pub const MAX_OFFLINE_EXPORT_BYTES: usize = 32 * 1024 * 1024;

const MAX_JSON_DEPTH: usize = 32;

/// Failure returned when reading or parsing an offline export archive.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum OfflineExportError {
    /// Archive payload is empty.
    #[error("Export archive is empty.")]
    Empty,
    /// Archive exceeds [`MAX_OFFLINE_EXPORT_BYTES`].
    #[error("Export archive exceeds the 32 MiB offline browser limit.")]
    TooLarge,
    /// Archive is not valid UTF-8 text.
    #[error("Export archive must be valid UTF-8 JSON.")]
    InvalidUtf8,
    /// JSON syntax or nesting error.
    #[error("Invalid export JSON: {0}")]
    InvalidJson(&'static str),
    /// Parsed JSON contained no profile, contacts, dialogs, or chats sections.
    #[error("JSON file does not contain any CranGram or Telegram export sections.")]
    UnrecognizedSchema,
}

/// Account profile metadata read from an offline export archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfflineExportProfile {
    /// Telegram user identifier.
    pub user_id: i64,
    /// Display name recorded in the export.
    pub name: String,
    /// Username without leading `@`.
    pub username: String,
    /// Phone number if exported.
    pub phone: String,
}

/// Contact entry read from an offline export archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfflineExportContact {
    /// Contact user identifier.
    pub id: i64,
    /// Display name.
    pub name: String,
    /// Username without leading `@`.
    pub username: String,
}

/// Dialog summary entry read from an offline export archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfflineExportDialog {
    /// Stable chat identifier.
    pub id: i64,
    /// Chat display title.
    pub title: String,
}

/// Single exported message readable offline.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfflineExportMessage {
    /// Message identifier inside the chat.
    pub id: i64,
    /// Unix timestamp in seconds (`0` when absent in legacy exports).
    pub date: i32,
    /// Sender display name.
    pub sender: String,
    /// Plain message text.
    pub text: String,
    /// Optional attachment summary label (e.g. `"Photo"`, `"Video"`, `"File: report.pdf"`).
    pub attachment: Option<String>,
}

/// Exported chat transcript readable offline.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfflineExportChat {
    /// Stable chat identifier.
    pub chat_id: i64,
    /// Chat display title.
    pub title: String,
    /// Whether messages were omitted due to Telegram content protection.
    pub protected: bool,
    /// Chronological list of exported messages.
    pub messages: Vec<OfflineExportMessage>,
}

/// Search hit inside an [`OfflineExportArchive`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfflineExportSearchHit {
    /// Chat index in [`OfflineExportArchive::chats`].
    pub chat_index: usize,
    /// Chat identifier.
    pub chat_id: i64,
    /// Chat title.
    pub chat_title: String,
    /// Matching message identifier.
    pub message_id: i64,
    /// Message timestamp.
    pub date: i32,
    /// Message sender display name.
    pub sender: String,
    /// Message body text.
    pub text: String,
}

/// Parsed offline account export archive ready for browsing and local search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfflineExportArchive {
    /// Exported account profile metadata, if included.
    pub profile: Option<OfflineExportProfile>,
    /// Exported contacts list.
    pub contacts: Vec<OfflineExportContact>,
    /// Exported dialogs index.
    pub dialogs: Vec<OfflineExportDialog>,
    /// Exported chats and their messages.
    pub chats: Vec<OfflineExportChat>,
}

impl OfflineExportArchive {
    /// Parses UTF-8 JSON bytes produced by CranGram (`crangram-export.json`) or
    /// Telegram Desktop (`result.json`).
    pub fn parse_json(bytes: &[u8]) -> Result<Self, OfflineExportError> {
        if bytes.is_empty() {
            return Err(OfflineExportError::Empty);
        }
        if bytes.len() > MAX_OFFLINE_EXPORT_BYTES {
            return Err(OfflineExportError::TooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| OfflineExportError::InvalidUtf8)?;
        let mut parser = JsonParser::new(text);
        let root = parser.parse_value(0)?;
        parser.skip_ws();
        if parser.pos < parser.src.len() {
            return Err(OfflineExportError::InvalidJson(
                "trailing tokens after JSON value",
            ));
        }
        let JsonValue::Object(map) = root else {
            return Err(OfflineExportError::InvalidJson(
                "root must be a JSON object",
            ));
        };
        let profile = map.get("profile").and_then(parse_profile).or_else(|| {
            map.get("personal_information")
                .and_then(parse_tdesktop_profile)
        });
        let contacts = parse_contacts(&map);
        let dialogs = parse_dialogs(&map);
        let chats = parse_chats(&map);

        if profile.is_none() && contacts.is_empty() && dialogs.is_empty() && chats.is_empty() {
            let has_known_key = map.contains_key("profile")
                || map.contains_key("personal_information")
                || map.contains_key("contacts")
                || map.contains_key("dialogs")
                || map.contains_key("chats");
            if !has_known_key {
                return Err(OfflineExportError::UnrecognizedSchema);
            }
        }
        Ok(Self {
            profile,
            contacts,
            dialogs,
            chats,
        })
    }

    /// Total number of messages across all exported chats.
    #[must_use]
    pub fn total_messages(&self) -> usize {
        self.chats.iter().map(|chat| chat.messages.len()).sum()
    }

    /// Performs case-insensitive offline search across message bodies, senders, attachments, and chat titles.
    #[must_use]
    pub fn search_messages(&self, query: &str) -> Vec<OfflineExportSearchHit> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        for (chat_index, chat) in self.chats.iter().enumerate() {
            let title_match = chat.title.to_lowercase().contains(&needle);
            for msg in &chat.messages {
                let text_match = msg.text.to_lowercase().contains(&needle);
                let sender_match = msg.sender.to_lowercase().contains(&needle);
                let attach_match = msg
                    .attachment
                    .as_deref()
                    .is_some_and(|label| label.to_lowercase().contains(&needle));
                if title_match || text_match || sender_match || attach_match {
                    hits.push(OfflineExportSearchHit {
                        chat_index,
                        chat_id: chat.chat_id,
                        chat_title: chat.title.clone(),
                        message_id: msg.id,
                        date: msg.date,
                        sender: msg.sender.clone(),
                        text: msg.text.clone(),
                    });
                }
            }
        }
        hits
    }
}

#[derive(Debug)]
enum JsonValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Vec<Self>),
    Object(BTreeMap<String, Self>),
}

impl JsonValue {
    fn as_object(&self) -> Option<&BTreeMap<String, Self>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            Self::Float(f) if f.is_finite() => Some(*f as i64),
            Self::Str(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            src: text.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len()
            && matches!(self.src[self.pos], b' ' | b'\n' | b'\r' | b'\t')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, OfflineExportError> {
        if depth > MAX_JSON_DEPTH {
            return Err(OfflineExportError::InvalidJson("nesting depth exceeded"));
        }
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'"') => self.parse_string().map(JsonValue::Str),
            Some(b't') => self.consume_literal(b"true", JsonValue::Bool(true)),
            Some(b'f') => self.consume_literal(b"false", JsonValue::Bool(false)),
            Some(b'n') => self.consume_literal(b"null", JsonValue::Null),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            _ => Err(OfflineExportError::InvalidJson("unexpected token")),
        }
    }

    fn consume_literal(
        &mut self,
        expected: &[u8],
        value: JsonValue,
    ) -> Result<JsonValue, OfflineExportError> {
        if self.src.get(self.pos..self.pos + expected.len()) == Some(expected) {
            self.pos += expected.len();
            Ok(value)
        } else {
            Err(OfflineExportError::InvalidJson("malformed literal"))
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, OfflineExportError> {
        self.pos += 1;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(OfflineExportError::InvalidJson(
                    "expected object key string",
                ));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(OfflineExportError::InvalidJson(
                    "expected ':' after object key",
                ));
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => return Err(OfflineExportError::InvalidJson("expected ',' or '}'")),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, OfflineExportError> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(OfflineExportError::InvalidJson("expected ',' or ']'")),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, OfflineExportError> {
        self.pos += 1;
        let mut out = String::new();
        let mut start = self.pos;
        while self.pos < self.src.len() {
            let byte = self.src[self.pos];
            if byte == b'"' {
                let slice = std::str::from_utf8(&self.src[start..self.pos])
                    .map_err(|_| OfflineExportError::InvalidUtf8)?;
                out.push_str(slice);
                self.pos += 1;
                return Ok(out);
            }
            if byte == b'\\' {
                let slice = std::str::from_utf8(&self.src[start..self.pos])
                    .map_err(|_| OfflineExportError::InvalidUtf8)?;
                out.push_str(slice);
                self.pos += 1;
                let esc = self.parse_escape()?;
                out.push(esc);
                start = self.pos;
                continue;
            }
            if byte < 0x20 {
                return Err(OfflineExportError::InvalidJson(
                    "unescaped control character in string",
                ));
            }
            self.pos += 1;
        }
        Err(OfflineExportError::InvalidJson("unterminated string"))
    }

    fn parse_escape(&mut self) -> Result<char, OfflineExportError> {
        let Some(esc) = self.peek() else {
            return Err(OfflineExportError::InvalidJson("truncated escape sequence"));
        };
        self.pos += 1;
        match esc {
            b'"' => Ok('"'),
            b'\\' => Ok('\\'),
            b'/' => Ok('/'),
            b'b' => Ok('\u{0008}'),
            b'f' => Ok('\u{000C}'),
            b'n' => Ok('\n'),
            b'r' => Ok('\r'),
            b't' => Ok('\t'),
            b'u' => self.parse_unicode_escape(),
            _ => Err(OfflineExportError::InvalidJson("invalid escape sequence")),
        }
    }

    fn parse_unicode_escape(&mut self) -> Result<char, OfflineExportError> {
        let code = self.read_hex_u16()?;
        if (0xD800..=0xDBFF).contains(&code) {
            if self.src.get(self.pos..self.pos + 2) != Some(b"\\u") {
                return Ok(char::REPLACEMENT_CHARACTER);
            }
            self.pos += 2;
            let low = self.read_hex_u16()?;
            if (0xDC00..=0xDFFF).contains(&low) {
                let cp = 0x10000 + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                return Ok(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
            }
            return Ok(char::REPLACEMENT_CHARACTER);
        }
        Ok(char::from_u32(u32::from(code)).unwrap_or(char::REPLACEMENT_CHARACTER))
    }

    fn read_hex_u16(&mut self) -> Result<u16, OfflineExportError> {
        let Some(hex) = self.src.get(self.pos..self.pos + 4) else {
            return Err(OfflineExportError::InvalidJson("truncated unicode escape"));
        };
        self.pos += 4;
        let text = std::str::from_utf8(hex).map_err(|_| OfflineExportError::InvalidUtf8)?;
        u16::from_str_radix(text, 16)
            .map_err(|_| OfflineExportError::InvalidJson("invalid hex in unicode escape"))
    }

    fn parse_number(&mut self) -> Result<JsonValue, OfflineExportError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut is_float = false;
        while let Some(b) = self.peek() {
            match b {
                b'0'..=b'9' => self.pos += 1,
                b'.' | b'e' | b'E' | b'+' | b'-' if self.pos > start => {
                    is_float = true;
                    self.pos += 1;
                }
                _ => break,
            }
        }
        let raw = std::str::from_utf8(&self.src[start..self.pos])
            .map_err(|_| OfflineExportError::InvalidUtf8)?;
        if is_float {
            raw.parse::<f64>()
                .map(JsonValue::Float)
                .map_err(|_| OfflineExportError::InvalidJson("invalid floating-point number"))
        } else {
            raw.parse::<i64>()
                .map(JsonValue::Int)
                .or_else(|_| raw.parse::<f64>().map(JsonValue::Float))
                .map_err(|_| OfflineExportError::InvalidJson("invalid integer"))
        }
    }
}

fn str_field(map: &BTreeMap<String, JsonValue>, key: &str) -> String {
    map.get(key)
        .and_then(JsonValue::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn parse_profile(value: &JsonValue) -> Option<OfflineExportProfile> {
    let map = value.as_object()?;
    Some(OfflineExportProfile {
        user_id: map.get("user_id").and_then(JsonValue::as_i64).unwrap_or(0),
        name: str_field(map, "name"),
        username: str_field(map, "username"),
        phone: str_field(map, "phone"),
    })
}

fn parse_tdesktop_profile(value: &JsonValue) -> Option<OfflineExportProfile> {
    let map = value.as_object()?;
    let first = str_field(map, "first_name");
    let last = str_field(map, "last_name");
    let name = format!("{first} {last}").trim().to_owned();
    Some(OfflineExportProfile {
        user_id: map.get("user_id").and_then(JsonValue::as_i64).unwrap_or(0),
        name,
        username: str_field(map, "username"),
        phone: str_field(map, "phone_number"),
    })
}

fn parse_contacts(root: &BTreeMap<String, JsonValue>) -> Vec<OfflineExportContact> {
    let Some(raw) = root.get("contacts") else {
        return Vec::new();
    };
    let items = raw
        .as_array()
        .or_else(|| raw.as_object().and_then(|o| o.get("list")?.as_array()))
        .unwrap_or(&[]);
    items
        .iter()
        .filter_map(|item| {
            let map = item.as_object()?;
            let id = map
                .get("id")
                .or_else(|| map.get("user_id"))
                .and_then(JsonValue::as_i64)
                .unwrap_or(0);
            let name = if let Some(n) = map.get("name").and_then(JsonValue::as_str) {
                n.to_owned()
            } else {
                let first = str_field(map, "first_name");
                let last = str_field(map, "last_name");
                format!("{first} {last}").trim().to_owned()
            };
            Some(OfflineExportContact {
                id,
                name,
                username: str_field(map, "username"),
            })
        })
        .collect()
}

fn parse_dialogs(root: &BTreeMap<String, JsonValue>) -> Vec<OfflineExportDialog> {
    let Some(items) = root.get("dialogs").and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let map = item.as_object()?;
            Some(OfflineExportDialog {
                id: map.get("id").and_then(JsonValue::as_i64).unwrap_or(0),
                title: str_field(map, "title"),
            })
        })
        .collect()
}

fn parse_chats(root: &BTreeMap<String, JsonValue>) -> Vec<OfflineExportChat> {
    let Some(raw) = root.get("chats") else {
        return Vec::new();
    };
    let items = raw
        .as_array()
        .or_else(|| raw.as_object().and_then(|o| o.get("list")?.as_array()))
        .unwrap_or(&[]);
    items
        .iter()
        .filter_map(|item| {
            let map = item.as_object()?;
            let chat_id = map
                .get("chat_id")
                .or_else(|| map.get("id"))
                .and_then(JsonValue::as_i64)
                .unwrap_or(0);
            let title = map
                .get("title")
                .or_else(|| map.get("name"))
                .and_then(JsonValue::as_str)
                .unwrap_or("Untitled Chat")
                .to_owned();
            let protected = map
                .get("protected")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false);
            let messages = map
                .get("messages")
                .and_then(JsonValue::as_array)
                .map_or_default(|list| list.iter().filter_map(parse_message).collect());
            Some(OfflineExportChat {
                chat_id,
                title,
                protected,
                messages,
            })
        })
        .collect()
}

fn parse_message(value: &JsonValue) -> Option<OfflineExportMessage> {
    let map = value.as_object()?;
    let id = map.get("id").and_then(JsonValue::as_i64).unwrap_or(0);
    let date = map
        .get("date")
        .or_else(|| map.get("date_unixtime"))
        .and_then(JsonValue::as_i64)
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0);
    let sender = map
        .get("sender")
        .or_else(|| map.get("from"))
        .and_then(JsonValue::as_str)
        .unwrap_or_default()
        .to_owned();
    let text = map.get("text").map_or_default(extract_rich_text);
    let attachment = map
        .get("attachment")
        .or_else(|| map.get("media_type"))
        .or_else(|| map.get("file"))
        .and_then(JsonValue::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    Some(OfflineExportMessage {
        id,
        date,
        sender,
        text,
        attachment,
    })
}

fn extract_rich_text(value: &JsonValue) -> String {
    match value {
        JsonValue::Str(s) => s.clone(),
        JsonValue::Array(parts) => {
            let mut out = String::new();
            for part in parts {
                match part {
                    JsonValue::Str(s) => out.push_str(s),
                    JsonValue::Object(obj) => {
                        if let Some(s) = obj.get("text").and_then(JsonValue::as_str) {
                            out.push_str(s);
                        }
                    }
                    _ => {}
                }
            }
            out
        }
        _ => String::new(),
    }
}
