//! Telegram Passport secure identity vault models, JSON codecs, and `tg://passport`
//! deep-link parsing (`README.md:1137`).

use crangram_tl::api::{enums, types};

/// Categories of identity records supported by Telegram Passport.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PassportValueKind {
    /// Legal name, birth date, gender, and residence country.
    PersonalDetails,
    /// International passport metadata and scans.
    Passport,
    /// Driver license metadata and scans.
    DriverLicense,
    /// National identity card metadata and scans.
    IdentityCard,
    /// Residential street address, city, postal code, and country.
    Address,
    /// Utility bill proof of address.
    UtilityBill,
    /// Bank statement proof of address.
    BankStatement,
    /// Verified phone number.
    Phone,
    /// Verified email address.
    Email,
}

impl PassportValueKind {
    /// All selectable document kinds shown in the Passport vault.
    pub const ALL: &'static [Self] = &[
        Self::PersonalDetails,
        Self::Passport,
        Self::DriverLicense,
        Self::IdentityCard,
        Self::Address,
        Self::UtilityBill,
        Self::BankStatement,
        Self::Phone,
        Self::Email,
    ];

    /// Human-readable title displayed in the vault and bot review sheets.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PersonalDetails => "Personal Details",
            Self::Passport => "Passport",
            Self::DriverLicense => "Driver License",
            Self::IdentityCard => "Identity Card",
            Self::Address => "Residential Address",
            Self::UtilityBill => "Utility Bill",
            Self::BankStatement => "Bank Statement",
            Self::Phone => "Phone Number",
            Self::Email => "Email Address",
        }
    }

    /// Telegram Passport JSON key name used inside `SecureCredentialsEncrypted`.
    #[must_use]
    pub const fn scope_key(self) -> &'static str {
        match self {
            Self::PersonalDetails => "personal_details",
            Self::Passport => "passport",
            Self::DriverLicense => "driver_license",
            Self::IdentityCard => "identity_card",
            Self::Address => "address",
            Self::UtilityBill => "utility_bill",
            Self::BankStatement => "bank_statement",
            Self::Phone => "phone_number",
            Self::Email => "email",
        }
    }

    /// Parses a Telegram Passport scope key or TL `SecureValueType` name.
    #[must_use]
    pub fn from_scope_key(key: &str) -> Option<Self> {
        match key.trim() {
            "personal_details" => Some(Self::PersonalDetails),
            "passport" => Some(Self::Passport),
            "driver_license" => Some(Self::DriverLicense),
            "identity_card" => Some(Self::IdentityCard),
            "address" => Some(Self::Address),
            "utility_bill" => Some(Self::UtilityBill),
            "bank_statement" => Some(Self::BankStatement),
            "phone" | "phone_number" => Some(Self::Phone),
            "email" => Some(Self::Email),
            _ => None,
        }
    }

    /// Converts into the TL `SecureValueType` constructor.
    #[must_use]
    pub fn to_tl(self) -> enums::SecureValueType {
        match self {
            Self::PersonalDetails => {
                enums::SecureValueType::PersonalDetails(types::SecureValueTypePersonalDetails)
            }
            Self::Passport => enums::SecureValueType::Passport(types::SecureValueTypePassport),
            Self::DriverLicense => {
                enums::SecureValueType::DriverLicense(types::SecureValueTypeDriverLicense)
            }
            Self::IdentityCard => {
                enums::SecureValueType::IdentityCard(types::SecureValueTypeIdentityCard)
            }
            Self::Address => enums::SecureValueType::Address(types::SecureValueTypeAddress),
            Self::UtilityBill => {
                enums::SecureValueType::UtilityBill(types::SecureValueTypeUtilityBill)
            }
            Self::BankStatement => {
                enums::SecureValueType::BankStatement(types::SecureValueTypeBankStatement)
            }
            Self::Phone => enums::SecureValueType::Phone(types::SecureValueTypePhone),
            Self::Email => enums::SecureValueType::Email(types::SecureValueTypeEmail),
        }
    }

    /// Maps a TL `SecureValueType` into a [`PassportValueKind`].
    #[must_use]
    pub fn from_tl(ty: &enums::SecureValueType) -> Option<Self> {
        match ty {
            enums::SecureValueType::PersonalDetails(_) => Some(Self::PersonalDetails),
            enums::SecureValueType::Passport(_) | enums::SecureValueType::InternalPassport(_) => {
                Some(Self::Passport)
            }
            enums::SecureValueType::DriverLicense(_) => Some(Self::DriverLicense),
            enums::SecureValueType::IdentityCard(_) => Some(Self::IdentityCard),
            enums::SecureValueType::Address(_)
            | enums::SecureValueType::PassportRegistration(_)
            | enums::SecureValueType::TemporaryRegistration(_) => Some(Self::Address),
            enums::SecureValueType::UtilityBill(_) | enums::SecureValueType::RentalAgreement(_) => {
                Some(Self::UtilityBill)
            }
            enums::SecureValueType::BankStatement(_) => Some(Self::BankStatement),
            enums::SecureValueType::Phone(_) => Some(Self::Phone),
            enums::SecureValueType::Email(_) => Some(Self::Email),
        }
    }

    /// Whether this record stores plain (unencrypted) server-verified contact data.
    #[must_use]
    pub const fn is_plain_contact(self) -> bool {
        matches!(self, Self::Phone | Self::Email)
    }
}

/// Structured fields edited for one Telegram Passport identity document or detail record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassportFieldValues {
    /// Legal given name (`personal_details`).
    pub first_name: String,
    /// Legal family name (`personal_details`).
    pub last_name: String,
    /// Birth date (`DD.MM.YYYY`, `personal_details`).
    pub birth_date: String,
    /// ISO 3166-1 alpha-2 country code (`country_code`).
    pub country_code: String,
    /// Document serial / passport number (`document_no`).
    pub document_no: String,
    /// Document expiry date (`DD.MM.YYYY`, `expiry_date`).
    pub expiry_date: String,
    /// Street address line (`street_line1`).
    pub street_line1: String,
    /// City name (`city`).
    pub city: String,
    /// Postal / ZIP code (`post_code`).
    pub post_code: String,
    /// Verified phone number or email address (`Phone` / `Email`).
    pub contact_value: String,
}

impl PassportFieldValues {
    /// Serializes populated fields into a Telegram Passport JSON object.
    #[must_use]
    pub fn to_passport_json(&self) -> String {
        let mut pairs: Vec<(&str, &str)> = Vec::new();
        for (key, val) in [
            ("first_name", self.first_name.trim()),
            ("last_name", self.last_name.trim()),
            ("birth_date", self.birth_date.trim()),
            ("country_code", self.country_code.trim()),
            ("document_no", self.document_no.trim()),
            ("expiry_date", self.expiry_date.trim()),
            ("street_line1", self.street_line1.trim()),
            ("city", self.city.trim()),
            ("post_code", self.post_code.trim()),
        ] {
            if !val.is_empty() {
                pairs.push((key, val));
            }
        }
        let mut out = String::from("{");
        for (idx, (k, v)) in pairs.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            out.push('"');
            out.push_str(k);
            out.push_str("\":\"");
            push_json_escaped(&mut out, v);
            out.push('"');
        }
        out.push('}');
        out
    }

    /// Parses Telegram Passport JSON back into [`PassportFieldValues`].
    #[must_use]
    pub fn from_passport_json(json: &str) -> Self {
        Self {
            first_name: extract_json_field(json, "first_name").unwrap_or_default(),
            last_name: extract_json_field(json, "last_name").unwrap_or_default(),
            birth_date: extract_json_field(json, "birth_date").unwrap_or_default(),
            country_code: extract_json_field(json, "country_code").unwrap_or_default(),
            document_no: extract_json_field(json, "document_no").unwrap_or_default(),
            expiry_date: extract_json_field(json, "expiry_date").unwrap_or_default(),
            street_line1: extract_json_field(json, "street_line1").unwrap_or_default(),
            city: extract_json_field(json, "city").unwrap_or_default(),
            post_code: extract_json_field(json, "post_code").unwrap_or_default(),
            contact_value: String::new(),
        }
    }

    /// Short human-readable summary shown in the Passport vault list.
    #[must_use]
    pub fn summary(&self, kind: PassportValueKind) -> String {
        match kind {
            PassportValueKind::PersonalDetails => {
                let name = format!("{} {}", self.first_name.trim(), self.last_name.trim())
                    .trim()
                    .to_owned();
                if name.is_empty() {
                    "Personal details saved".to_owned()
                } else {
                    name
                }
            }
            PassportValueKind::Passport
            | PassportValueKind::DriverLicense
            | PassportValueKind::IdentityCard => {
                if self.document_no.trim().is_empty() {
                    format!("{} saved", kind.label())
                } else {
                    format!("No. {}", self.document_no.trim())
                }
            }
            PassportValueKind::Address
            | PassportValueKind::UtilityBill
            | PassportValueKind::BankStatement => {
                let parts: Vec<&str> = [
                    self.street_line1.trim(),
                    self.city.trim(),
                    self.country_code.trim(),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
                if parts.is_empty() {
                    format!("{} saved", kind.label())
                } else {
                    parts.join(", ")
                }
            }
            PassportValueKind::Phone | PassportValueKind::Email => {
                if self.contact_value.trim().is_empty() {
                    format!("{} verified", kind.label())
                } else {
                    self.contact_value.trim().to_owned()
                }
            }
        }
    }
}

/// One stored Telegram Passport entry in the user's encrypted vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassportVaultEntry {
    /// Category of the stored value.
    pub kind: PassportValueKind,
    /// Decrypted fields (empty when the vault is locked or value is encrypted-only).
    pub fields: PassportFieldValues,
    /// Server-side `SecureValue.hash` required when authorizing a bot.
    pub value_hash: Vec<u8>,
    /// `data_hash` of the encrypted JSON blob (empty for plain phone/email).
    pub data_hash: Vec<u8>,
    /// Whether the value's encrypted payload has been decrypted with the user's master secret.
    pub decrypted: bool,
}

/// Parsed incoming `tg://passport?...` or `https://t.me/passport?...` authorization request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassportAuthRequest {
    /// Requesting bot user ID.
    pub bot_id: i64,
    /// JSON scope string requested by the bot (e.g. `{"data":["personal_details","passport"],"v":1}`).
    pub scope: String,
    /// Bot's RSA PEM public key used to encrypt the credentials secret.
    pub public_key: String,
    /// Nonce or legacy payload returned inside `SecureCredentialsEncrypted`.
    pub nonce: String,
    /// Optional callback URL opened after approval.
    pub callback_url: Option<String>,
}

/// One requirement displayed on the Passport bot authorization review sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassportRequiredItem {
    /// Identity value kind requested by the bot.
    pub kind: PassportValueKind,
    /// Whether the user's vault already contains a matching record.
    pub present_in_vault: bool,
    /// Optional validation error returned by the bot for this record.
    pub error_message: Option<String>,
}

/// Loaded bot authorization review form (`account.AuthorizationForm`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassportAuthFormView {
    /// Original request parameters.
    pub request: PassportAuthRequest,
    /// Human-readable requesting bot title.
    pub bot_name: String,
    /// Optional bot privacy policy URL.
    pub privacy_policy_url: Option<String>,
    /// Required identity records and whether each is ready to share.
    pub required_items: Vec<PassportRequiredItem>,
    /// Whether authorization has been accepted and transmitted.
    pub accepted: bool,
}

/// Snapshot of Telegram Passport vault & bot request review state (`README.md:1137`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassportState {
    /// Whether the Passport modal is currently open.
    pub open: bool,
    /// Whether the user has unlocked the Passport master secret in this session.
    pub unlocked: bool,
    /// Whether an RPC (`getAllSecureValues`, `saveSecureValue`, `getAuthorizationForm`, etc.) is active.
    pub busy: bool,
    /// Stored vault entries.
    pub entries: Vec<PassportVaultEntry>,
    /// Active bot authorization review request, if opened from a `tg://passport` link.
    pub auth_form: Option<PassportAuthFormView>,
    /// Latest Passport status confirmation.
    pub status_message: Option<String>,
    /// Latest Passport validation or RPC error.
    pub error: Option<String>,
}

/// Parses a `tg://passport?...` or `https://t.me/passport?...` authorization link.
#[must_use]
pub fn parse_passport_deep_link(uri: &str) -> Option<PassportAuthRequest> {
    let trimmed = uri.trim();
    let query = trimmed
        .strip_prefix("tg://passport?")
        .or_else(|| trimmed.strip_prefix("https://t.me/passport?"))
        .or_else(|| trimmed.strip_prefix("http://t.me/passport?"))?;
    let mut bot_id: Option<i64> = None;
    let mut scope: Option<String> = None;
    let mut public_key: Option<String> = None;
    let mut nonce: Option<String> = None;
    let mut callback_url: Option<String> = None;

    for pair in query.split('&') {
        let Some((raw_k, raw_v)) = pair.split_once('=') else {
            continue;
        };
        let v = percent_decode(raw_v);
        match raw_k {
            "bot_id" => bot_id = v.parse::<i64>().ok(),
            "scope" => scope = Some(v),
            "public_key" => public_key = Some(v),
            "nonce" | "payload" => {
                if nonce.is_none() || raw_k == "nonce" {
                    nonce = Some(v);
                }
            }
            "callback_url" => {
                if !v.is_empty() {
                    callback_url = Some(v);
                }
            }
            _ => {}
        }
    }

    let bot_id = bot_id.filter(|&id| id > 0)?;
    let scope = scope.filter(|s| !s.trim().is_empty())?;
    let public_key = public_key.filter(|k| !k.trim().is_empty())?;
    let nonce = nonce.unwrap_or_default();
    Some(PassportAuthRequest {
        bot_id,
        scope,
        public_key,
        nonce,
        callback_url,
    })
}

/// Formats the inner Telegram Passport `SecureCredentialsEncrypted` JSON bundle for a bot.
#[must_use]
pub fn build_credentials_json(
    items: &[(PassportValueKind, [u8; 32], [u8; 32])],
    nonce: &str,
) -> String {
    let mut out = String::from(r#"{"secure_data":{"#);
    for (idx, (kind, data_hash, secret)) in items.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(kind.scope_key());
        out.push_str(r#"":{"data":{"data_hash":""#);
        out.push_str(&encode_base64_std(data_hash));
        out.push_str(r#"","secret":""#);
        out.push_str(&encode_base64_std(secret));
        out.push_str(r#""}}"#);
    }
    out.push_str(r#"},"nonce":""#);
    push_json_escaped(&mut out, nonce);
    out.push_str(r#""}"#);
    out
}

fn push_json_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
}

fn extract_json_field(json: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\"");
    let pos = json.find(&needle)?;
    let rest = &json[pos + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start().strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for ch in after.chars() {
        if escaped {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            return Some(out);
        }
        out.push(ch);
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn encode_base64_std(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}
