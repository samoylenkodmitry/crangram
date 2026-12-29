//! Multi-account identity, registry persistence (`CGAC` v1), and snapshot models (`A05`).

use crangram_mtproto::Environment;
use cranpose_services::blob_store;

use crate::{error::ClientError, notification_link::environment_name, storage::STORE_NAMESPACE};

/// Maximum number of free Telegram accounts signed in simultaneously on one device.
pub const MAX_FREE_ACCOUNTS: usize = 3;

const ACCOUNTS_INDEX_KEY: &str = "accounts_index";
const ACCOUNTS_MAGIC: [u8; 4] = *b"CGAC";
const ACCOUNTS_VERSION: u8 = 1;
const MAX_ACCOUNT_TEXT_BYTES: usize = 512;

/// Uniquely identifies one persisted Telegram account by environment and user ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AccountKey {
    /// Production or test Telegram environment.
    pub env: Environment,
    /// Telegram user ID.
    pub user_id: i64,
}

impl AccountKey {
    /// Creates a new [`AccountKey`].
    #[must_use]
    pub const fn new(env: Environment, user_id: i64) -> Self {
        Self { env, user_id }
    }

    /// Stable storage key suffix (`"<Environment>_<user_id>"`) for account-isolated blobs.
    #[must_use]
    pub fn storage_suffix(self) -> String {
        format!("{}_{}", environment_name(self.env), self.user_id)
    }

    /// Human-readable environment label (`"Production"` or `"Test"`).
    #[must_use]
    pub const fn environment_label(self) -> &'static str {
        environment_name(self.env)
    }
}

/// Summary of one signed-in account in the local multi-account registry (`A05`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountSummary {
    /// Environment and Telegram user ID uniquely identifying this account.
    pub key: AccountKey,
    /// Last known display name (falls back to `"User <id>"`).
    pub display_name: String,
    /// Optional `@username` without leading `@`.
    pub username: Option<String>,
    /// Optional phone number string.
    pub phone: Option<String>,
    /// Last known home data center ID.
    pub dc_id: i16,
    /// Whether this account is currently active in the client.
    pub active: bool,
}

impl AccountSummary {
    /// Creates a minimal summary when only the account key and home DC are known.
    #[must_use]
    pub fn placeholder(key: AccountKey, dc_id: i16) -> Self {
        Self {
            key,
            display_name: format!("User {}", key.user_id),
            username: None,
            phone: None,
            dc_id,
            active: false,
        }
    }
}

/// Multi-account registry and add-account onboarding state exposed in [`crate::AppSnapshot`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountsState {
    /// Signed-in accounts persisted on this device (at most [`MAX_FREE_ACCOUNTS`]).
    pub accounts: Vec<AccountSummary>,
    /// Currently active signed-in account, if any.
    pub active_account: Option<AccountKey>,
    /// Previously active account to restore when canceling "Add Account" onboarding.
    pub return_to_account: Option<AccountKey>,
    /// Non-fatal multi-account error message (such as free-tier limit reached).
    pub error: Option<String>,
}

impl AccountsState {
    /// Returns `true` when another free account slot is available.
    #[must_use]
    pub const fn can_add_account(&self) -> bool {
        self.accounts.len() < MAX_FREE_ACCOUNTS
    }

    /// Returns `true` when the user is currently in the cancelable "Add Account" flow.
    #[must_use]
    pub const fn is_adding_account(&self) -> bool {
        self.return_to_account.is_some()
    }

    /// Returns `true` if `key` is a signed-in account in the local registry.
    #[must_use]
    pub fn has_account(&self, key: AccountKey) -> bool {
        self.accounts.iter().any(|entry| entry.key == key)
    }

    /// Looks up one account summary by key.
    #[must_use]
    pub fn find(&self, key: AccountKey) -> Option<&AccountSummary> {
        self.accounts.iter().find(|entry| entry.key == key)
    }

    /// Returns the account that will be restored if the user cancels "Add Account".
    #[must_use]
    pub fn return_account(&self) -> Option<&AccountSummary> {
        self.return_to_account.and_then(|key| self.find(key))
    }

    // Marks `active` as the sole active entry in `accounts`.
    pub(crate) fn set_active_flags(&mut self, active: Option<AccountKey>) {
        self.active_account = active;
        for entry in &mut self.accounts {
            entry.active = Some(entry.key) == active;
        }
    }
}

/// Persisted multi-account registry payload (`CGAC` v1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountsRegistry {
    /// Active account key at last persistence, if any.
    pub active: Option<AccountKey>,
    /// Registered accounts in display order.
    pub accounts: Vec<AccountSummary>,
}

impl AccountsRegistry {
    /// Encodes the registry into the versioned `CGAC` v1 binary format.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.accounts.len() * 48);
        out.extend_from_slice(&ACCOUNTS_MAGIC);
        out.push(ACCOUNTS_VERSION);
        match self.active {
            Some(key) => {
                out.push(1);
                out.push(env_to_byte(key.env));
                out.extend_from_slice(&key.user_id.to_le_bytes());
            }
            None => out.push(0),
        }
        let count = self.accounts.len().min(MAX_FREE_ACCOUNTS);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "count is capped at MAX_FREE_ACCOUNTS (3)"
        )]
        out.push(count as u8);
        for account in self.accounts.iter().take(count) {
            out.push(env_to_byte(account.key.env));
            out.extend_from_slice(&account.key.user_id.to_le_bytes());
            out.extend_from_slice(&account.dc_id.to_le_bytes());
            write_str(&mut out, &account.display_name);
            write_opt_str(&mut out, account.username.as_deref());
            write_opt_str(&mut out, account.phone.as_deref());
        }
        out
    }

    /// Decodes an [`AccountsRegistry`] from a versioned `CGAC` v1 buffer.
    pub fn decode(bytes: &[u8]) -> Result<Self, ClientError> {
        let mut pos = 0usize;
        if read_fixed::<4>(bytes, &mut pos)? != ACCOUNTS_MAGIC {
            return Err(ClientError::InvalidState("invalid accounts registry magic"));
        }
        if read_u8(bytes, &mut pos)? != ACCOUNTS_VERSION {
            return Err(ClientError::InvalidState(
                "unsupported accounts registry version",
            ));
        }
        let active = match read_u8(bytes, &mut pos)? {
            0 => None,
            1 => {
                let env = byte_to_env(read_u8(bytes, &mut pos)?)?;
                let user_id = read_i64(bytes, &mut pos)?;
                Some(AccountKey::new(env, user_id))
            }
            _ => {
                return Err(ClientError::InvalidState(
                    "invalid active account flag in registry",
                ));
            }
        };
        let count = usize::from(read_u8(bytes, &mut pos)?);
        if count > MAX_FREE_ACCOUNTS {
            return Err(ClientError::InvalidState(
                "accounts registry exceeds free account limit",
            ));
        }
        let mut accounts = Vec::with_capacity(count);
        for _ in 0..count {
            let env = byte_to_env(read_u8(bytes, &mut pos)?)?;
            let user_id = read_i64(bytes, &mut pos)?;
            let dc_id = read_i16(bytes, &mut pos)?;
            let display_name = read_str(bytes, &mut pos)?;
            let username = read_opt_str(bytes, &mut pos)?;
            let phone = read_opt_str(bytes, &mut pos)?;
            let key = AccountKey::new(env, user_id);
            if !accounts
                .iter()
                .any(|existing: &AccountSummary| existing.key == key)
            {
                accounts.push(AccountSummary {
                    key,
                    display_name: if display_name.is_empty() {
                        format!("User {user_id}")
                    } else {
                        display_name
                    },
                    username,
                    phone,
                    dc_id,
                    active: Some(key) == active,
                });
            }
        }
        if pos != bytes.len() {
            return Err(ClientError::InvalidState(
                "trailing bytes in accounts registry",
            ));
        }
        let active = active.filter(|k| accounts.iter().any(|a| a.key == *k));
        Ok(Self { active, accounts })
    }
}

/// Loads the persisted multi-account registry, returning `Ok(None)` when absent.
pub fn load_accounts_registry() -> Result<Option<AccountsRegistry>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, ACCOUNTS_INDEX_KEY)? else {
        return Ok(None);
    };
    AccountsRegistry::decode(&bytes).map(Some)
}

/// Persists the multi-account registry atomically and flushes durable storage.
pub fn save_accounts_registry(registry: &AccountsRegistry) -> Result<(), ClientError> {
    let encoded = registry.encode();
    let store = blob_store();
    store.write(STORE_NAMESPACE, ACCOUNTS_INDEX_KEY, &encoded)?;
    store.flush()?;
    Ok(())
}

const fn env_to_byte(env: Environment) -> u8 {
    match env {
        Environment::Production => 0,
        Environment::Test => 1,
    }
}

const fn byte_to_env(byte: u8) -> Result<Environment, ClientError> {
    match byte {
        0 => Ok(Environment::Production),
        1 => Ok(Environment::Test),
        _ => Err(ClientError::InvalidState(
            "invalid environment byte in accounts registry",
        )),
    }
}

fn write_str(out: &mut Vec<u8>, text: &str) {
    let mut len = text.len().min(MAX_ACCOUNT_TEXT_BYTES);
    while len > 0 && !text.is_char_boundary(len) {
        len -= 1;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "len is capped at MAX_ACCOUNT_TEXT_BYTES (512)"
    )]
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&text.as_bytes()[..len]);
}

fn write_opt_str(out: &mut Vec<u8>, text: Option<&str>) {
    match text {
        Some(value) => {
            out.push(1);
            write_str(out, value);
        }
        None => out.push(0),
    }
}

fn read_slice<'a>(bytes: &'a [u8], pos: &mut usize, len: usize) -> Result<&'a [u8], ClientError> {
    let end = pos.checked_add(len).ok_or(ClientError::InvalidState(
        "accounts registry offset overflow",
    ))?;
    let slice = bytes
        .get(*pos..end)
        .ok_or(ClientError::InvalidState("truncated accounts registry"))?;
    *pos = end;
    Ok(slice)
}

fn read_fixed<const N: usize>(bytes: &[u8], pos: &mut usize) -> Result<[u8; N], ClientError> {
    read_slice(bytes, pos, N)?
        .try_into()
        .map_err(|_| ClientError::InvalidState("truncated accounts registry"))
}

fn read_u8(bytes: &[u8], pos: &mut usize) -> Result<u8, ClientError> {
    Ok(read_fixed::<1>(bytes, pos)?[0])
}

fn read_u16(bytes: &[u8], pos: &mut usize) -> Result<u16, ClientError> {
    Ok(u16::from_le_bytes(read_fixed::<2>(bytes, pos)?))
}

fn read_i16(bytes: &[u8], pos: &mut usize) -> Result<i16, ClientError> {
    Ok(i16::from_le_bytes(read_fixed::<2>(bytes, pos)?))
}

fn read_i64(bytes: &[u8], pos: &mut usize) -> Result<i64, ClientError> {
    Ok(i64::from_le_bytes(read_fixed::<8>(bytes, pos)?))
}

fn read_str(bytes: &[u8], pos: &mut usize) -> Result<String, ClientError> {
    let len = usize::from(read_u16(bytes, pos)?);
    if len > MAX_ACCOUNT_TEXT_BYTES {
        return Err(ClientError::InvalidState(
            "accounts registry text exceeds limit",
        ));
    }
    let slice = read_slice(bytes, pos, len)?;
    core::str::from_utf8(slice)
        .map(str::to_owned)
        .map_err(|_| ClientError::InvalidState("accounts registry text is not valid UTF-8"))
}

fn read_opt_str(bytes: &[u8], pos: &mut usize) -> Result<Option<String>, ClientError> {
    match read_u8(bytes, pos)? {
        0 => Ok(None),
        1 => read_str(bytes, pos).map(Some),
        _ => Err(ClientError::InvalidState(
            "invalid optional string flag in accounts registry",
        )),
    }
}
