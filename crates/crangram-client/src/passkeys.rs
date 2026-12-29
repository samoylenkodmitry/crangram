//! Telegram Passkey sign-in (`auth.initPasskeyLogin`, `auth.finishPasskeyLogin`)
//! and account passkey management (`account.getPasskeys`, `account.initPasskeyRegistration`,
//! `account.registerPasskey`, `account.deletePasskey`) (`A04`).

use core::fmt;

/// One registered passkey returned by `account.getPasskeys` or `account.registerPasskey`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasskeyEntry {
    /// Opaque credential identifier.
    pub id: String,
    /// Human-readable authenticator / provider name (e.g. `"iCloud Keychain"`, `"YubiKey"`).
    pub name: String,
    /// Unix creation timestamp in seconds.
    pub created_at: i32,
    /// Optional custom emoji document ID representing the passkey provider.
    pub software_emoji_id: Option<i64>,
    /// Optional Unix timestamp of the last sign-in using this passkey.
    pub last_used_at: Option<i32>,
}

/// Public-key credential assertion payload for `auth.finishPasskeyLogin` (redacted in `Debug`).
#[derive(Clone, PartialEq, Eq)]
pub struct PasskeyLoginAssertion {
    /// Base64url credential ID.
    pub id: String,
    /// Raw credential ID string.
    pub raw_id: String,
    /// JSON-serialized WebAuthn `clientDataJSON`.
    pub client_data_json: String,
    /// Raw CBOR/WebAuthn authenticator data bytes.
    pub authenticator_data: Vec<u8>,
    /// Raw WebAuthn assertion signature bytes.
    pub signature: Vec<u8>,
    /// WebAuthn `userHandle` returned by the authenticator (encodes DC & user info).
    pub user_handle: String,
    /// Optional cross-DC migration origin `(dc_id, auth_key_id)` pair (TL `flags.0`).
    pub migration_origin: Option<(i32, i64)>,
}

impl fmt::Debug for PasskeyLoginAssertion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyLoginAssertion")
            .field("id", &self.id)
            .field("raw_id_len", &self.raw_id.len())
            .field("client_data_len", &self.client_data_json.len())
            .field("authenticator_data_len", &self.authenticator_data.len())
            .field("signature_len", &self.signature.len())
            .field("has_user_handle", &!self.user_handle.is_empty())
            .field("migration_origin", &self.migration_origin.is_some())
            .finish()
    }
}

/// Public-key credential attestation payload for `account.registerPasskey` (redacted in `Debug`).
#[derive(Clone, PartialEq, Eq)]
pub struct PasskeyRegistrationCredential {
    /// Base64url credential ID.
    pub id: String,
    /// Raw credential ID string.
    pub raw_id: String,
    /// JSON-serialized WebAuthn `clientDataJSON`.
    pub client_data_json: String,
    /// Raw CBOR/WebAuthn attestation object bytes.
    pub attestation_data: Vec<u8>,
}

impl fmt::Debug for PasskeyRegistrationCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyRegistrationCredential")
            .field("id", &self.id)
            .field("raw_id_len", &self.raw_id.len())
            .field("client_data_len", &self.client_data_json.len())
            .field("attestation_len", &self.attestation_data.len())
            .finish()
    }
}

/// Active WebAuthn ceremony challenge returned by Telegram (`initPasskeyLogin` or `initPasskeyRegistration`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasskeyChallengeView {
    /// Relying party ID extracted from the challenge JSON, if present (e.g. `"telegram.org"`).
    pub rp_id: Option<String>,
    /// Extracted challenge preview length (the full raw WebAuthn options JSON is passed to the platform authenticator).
    pub challenge_present: bool,
    /// Raw WebAuthn `PublicKeyCredential*Options` JSON returned by Telegram.
    pub options_json: String,
}

/// Account passkey management and pre-auth passkey login state (`A04`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PasskeysState {
    /// Whether `account.getPasskeys` has completed at least once.
    pub loaded: bool,
    /// Whether `account.getPasskeys` is in flight.
    pub loading: bool,
    /// Whether registration init, registration commit, or passkey login is in flight.
    pub busy: bool,
    /// Passkey ID currently being deleted via `account.deletePasskey`, if any.
    pub deleting_id: Option<String>,
    /// Registered passkeys on the signed-in account.
    pub passkeys: Vec<PasskeyEntry>,
    /// Active registration challenge options from `account.initPasskeyRegistration`, if pending.
    pub pending_registration: Option<PasskeyChallengeView>,
    /// Active pre-auth sign-in challenge options from `auth.initPasskeyLogin`, if pending.
    pub pending_login: Option<PasskeyChallengeView>,
    /// Latest passkey validation or RPC error.
    pub error: Option<String>,
    /// Latest confirmed passkey status message.
    pub status_message: Option<String>,
}

/// Extracts basic metadata (`rp.id` / `rpId` and `challenge`) from Telegram's WebAuthn JSON options.
#[must_use]
pub fn parse_passkey_challenge(options_json: String) -> PasskeyChallengeView {
    let rp_id = extract_json_str(&options_json, "\"rpId\"")
        .or_else(|| extract_json_str(&options_json, "\"id\""));
    let challenge_present =
        extract_json_str(&options_json, "\"challenge\"").is_some_and(|c| !c.trim().is_empty());
    PasskeyChallengeView {
        rp_id,
        challenge_present,
        options_json,
    }
}

fn extract_json_str(json: &str, key: &str) -> Option<String> {
    let pos = json.find(key)?;
    let rest = &json[pos + key.len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    let stripped = after_colon.strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for ch in stripped.chars() {
        if escaped {
            out.push(ch);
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
