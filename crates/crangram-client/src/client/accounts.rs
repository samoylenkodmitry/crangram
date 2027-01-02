// Multi-account registry restoration, account switching, cancelable onboarding, and independent sign-out (`A05`).

use std::collections::HashMap;

use crangram_mtproto::DcId;
use crangram_tl::api::functions;
use cranpose_services::unix_time_ms;

use super::{
    PendingRpc, TelegramClient, auth, contacts_manage, data_usage, downloads, search_history,
    secret,
};
use crate::{
    AccountKey, AccountProfile, AccountSummary, AccountsRegistry, AccountsState, AuthStage,
    ConnectionStatus, DirtySlices, MAX_FREE_ACCOUNTS,
    dc_link::DcAuthState,
    load_accounts_registry, save_accounts_registry,
    storage::{
        AudioQueueCleanup, SessionRecord, clear_account_blobs, load_account_session,
        load_default_reaction_for_session, load_draft_preview_prefs_for_session,
        load_drafts_for_session, load_secrets_for_session, load_send_as_defaults_for_session,
        load_topic_drafts_for_session, load_translation_prefs_for_session,
        migrate_legacy_account_blobs, save_account_session, save_session,
    },
    updates::{SyncState, UserRecord},
};

pub(crate) fn restore_on_startup(session: &mut SessionRecord) -> AccountsState {
    let loaded = load_accounts_registry().unwrap_or_else(|err| {
        log::warn!("failed to load accounts registry: {err}");
        None
    });

    match loaded {
        None => {
            let mut state = AccountsState::default();
            if let Some(key) = session.account_key() {
                if let Err(err) = migrate_legacy_account_blobs(key) {
                    log::warn!("failed to migrate legacy account blobs: {err}");
                }
                if let Err(err) = save_account_session(key, session) {
                    log::warn!("failed to persist initial account session: {err}");
                }
                state
                    .accounts
                    .push(AccountSummary::placeholder(key, session.home_dc.bare_id()));
                state.set_active_flags(Some(key));
                persist_registry(&state);
            }
            state
        }
        Some(reg) => {
            let mut state = AccountsState {
                accounts: reg.accounts,
                active_account: reg.active,
                return_to_account: None,
                error: None,
            };
            if let Some(key) = session.account_key() {
                if let Err(err) = save_account_session(key, session) {
                    log::warn!("failed to sync active account session: {err}");
                }
                upsert_placeholder(&mut state.accounts, key, session.home_dc.bare_id());
                state.set_active_flags(Some(key));
                persist_registry(&state);
            } else if session.user_id.is_none()
                && let Some(active_key) = state.active_account
                && let Ok(Some(saved)) = load_account_session(active_key)
                && saved.account_key() == Some(active_key)
            {
                *session = saved;
                session.apply_bundled_api_credentials();
                if let Err(err) = save_session(session) {
                    log::warn!("failed to mirror restored active session: {err}");
                }
                state.set_active_flags(Some(active_key));
            } else {
                state.set_active_flags(None);
            }
            state
        }
    }
}

pub(crate) fn persist_active_session(c: &TelegramClient) {
    // Never overwrite the active account pointer on disk while an uncompleted Add Account flow is in flight.
    if c.accounts.return_to_account.is_some() && c.session.user_id.is_none() {
        return;
    }
    if let Err(err) = save_session(&c.session) {
        log::warn!("failed to persist active session: {err}");
    }
    if let Some(key) = c.session.account_key()
        && let Err(err) = save_account_session(key, &c.session)
    {
        log::warn!("failed to persist scoped account session: {err}");
    }
}

pub(crate) fn on_authorized(c: &mut TelegramClient, user: &UserRecord) {
    let Some(key) = c.session.account_key() else {
        return;
    };
    let summary = AccountSummary {
        key,
        display_name: user.display_name(),
        username: user.username.clone(),
        phone: user.phone.clone(),
        dc_id: c.session.home_dc.bare_id(),
        active: true,
    };
    if let Some(existing) = c.accounts.accounts.iter_mut().find(|a| a.key == key) {
        *existing = summary;
    } else {
        if c.accounts.accounts.len() >= MAX_FREE_ACCOUNTS {
            c.accounts.accounts.truncate(MAX_FREE_ACCOUNTS - 1);
        }
        c.accounts.accounts.push(summary);
    }
    c.accounts.return_to_account = None;
    c.accounts.error = None;
    c.accounts.set_active_flags(Some(key));
    persist_active_session(c);
    persist_registry(&c.accounts);
    reload_account_stores(c);
}

pub(crate) fn refresh_active_profile(c: &mut TelegramClient, profile: &AccountProfile) {
    let Some(key) = c.session.account_key() else {
        return;
    };
    let Some(entry) = c.accounts.accounts.iter_mut().find(|a| a.key == key) else {
        return;
    };
    let display_name = match (profile.first_name.trim(), profile.last_name.trim()) {
        ("", "") => format!("User {}", profile.user_id),
        (first, "") => first.to_owned(),
        ("", last) => last.to_owned(),
        (first, last) => format!("{first} {last}"),
    };
    let changed = entry.display_name != display_name
        || entry.username != profile.username
        || entry.phone != profile.phone
        || entry.dc_id != profile.dc_id;
    if changed {
        entry.display_name = display_name;
        entry.username.clone_from(&profile.username);
        entry.phone.clone_from(&profile.phone);
        entry.dc_id = profile.dc_id;
        persist_registry(&c.accounts);
    }
}

pub(crate) fn handle_switch_account(c: &mut TelegramClient, target: AccountKey) {
    if c.accounts.active_account == Some(target)
        && matches!(c.auth_stage, AuthStage::Authorized)
        && c.accounts.return_to_account.is_none()
    {
        if c.accounts.error.take().is_some() {
            c.mark_dirty_slices(DirtySlices::AUTH);
        }
        return;
    }
    if !c.accounts.has_account(target) {
        c.accounts.error = Some("That account is no longer signed in on this device.".to_owned());
        c.mark_dirty_slices(DirtySlices::AUTH);
        return;
    }
    let saved = match load_account_session(target) {
        Ok(Some(mut record)) if record.account_key() == Some(target) => {
            record.apply_bundled_api_credentials();
            record
        }
        _ => {
            c.accounts.error = Some(
                "Stored credentials for that account are unavailable. Sign in again.".to_owned(),
            );
            c.mark_dirty_slices(DirtySlices::AUTH);
            return;
        }
    };

    // Persist current account's latest sync cursors before releasing its in-memory state,
    // unless it was just signed out or we are canceling Add Account.
    if c.accounts.return_to_account.is_none()
        && let Some(cur_key) = c.session.account_key()
        && c.accounts.has_account(cur_key)
    {
        c.session.pts = c.sync.pts;
        c.session.qts = c.sync.qts;
        c.session.seq = c.sync.seq;
        c.session.date = c.sync.date;
        persist_active_session(c);
        data_usage::deferred_saves::save_now(c);
    }

    auth::reset_in_memory_session_state(c);
    c.session = saved;
    c.accounts.return_to_account = None;
    c.accounts.error = None;
    c.accounts.set_active_flags(Some(target));
    persist_active_session(c);
    persist_registry(&c.accounts);

    reload_account_stores(c);
    c.sync = SyncState {
        pts: c.session.pts,
        qts: c.session.qts,
        seq: c.session.seq,
        date: c.session.date,
    };

    let saved_auth = c.session.auth_key.map(|auth_key| DcAuthState {
        auth_key,
        server_salt: c.session.server_salt,
        time_offset_secs: c.session.time_offset_secs,
    });
    c.link.set_api_id(c.session.api_id);
    c.link
        .switch_target(c.session.env, c.session.home_dc, saved_auth);
    c.link.connect_now(unix_time_ms());
    c.auth_stage = AuthStage::Authorized;
    c.connection = ConnectionStatus::Connecting;
    c.mark_dirty();
}

pub(crate) fn handle_start_add_account(c: &mut TelegramClient) {
    if !c.accounts.can_add_account() {
        c.accounts.error = Some(format!(
            "Free Telegram accounts support up to {MAX_FREE_ACCOUNTS} signed-in accounts."
        ));
        c.mark_dirty_slices(DirtySlices::AUTH);
        return;
    }
    if c.accounts.return_to_account.is_some() && !matches!(c.auth_stage, AuthStage::Authorized) {
        return;
    }
    if c.session.account_key().is_some() {
        c.session.pts = c.sync.pts;
        c.session.qts = c.sync.qts;
        c.session.seq = c.sync.seq;
        c.session.date = c.sync.date;
        persist_active_session(c);
        data_usage::deferred_saves::save_now(c);
        persist_registry(&c.accounts);
    }

    let return_to = c.accounts.active_account;
    let preserved_api_id = c.session.api_id;
    let preserved_api_hash = c.session.api_hash.clone();
    let preserved_env = c.session.env;

    auth::reset_in_memory_session_state(c);
    c.accounts.return_to_account = return_to;
    c.accounts.error = None;
    c.session = SessionRecord {
        api_id: preserved_api_id,
        api_hash: preserved_api_hash,
        env: preserved_env,
        home_dc: DcId(2),
        ..SessionRecord::default()
    };
    c.session.apply_bundled_api_credentials();

    c.link.set_api_id(c.session.api_id);
    c.link.switch_target(c.session.env, c.session.home_dc, None);
    if c.session.has_api_credentials() {
        c.link.connect_now(unix_time_ms());
        c.auth_stage = AuthStage::EnterPhone { env: c.session.env };
        c.connection = ConnectionStatus::Connecting;
    } else {
        c.auth_stage = AuthStage::NeedsApiCredentials { env: c.session.env };
        c.connection = ConnectionStatus::Disconnected;
    }
    c.mark_dirty();
}

pub(crate) fn handle_cancel_add_account(c: &mut TelegramClient) {
    let Some(previous) = c.accounts.return_to_account.take() else {
        return;
    };
    if c.accounts.has_account(previous) {
        handle_switch_account(c, previous);
    } else if let Some(fallback) = c.accounts.accounts.first().map(|a| a.key) {
        handle_switch_account(c, fallback);
    }
}

pub(crate) fn handle_sign_out_active(c: &mut TelegramClient) {
    if let Some(active) = c.accounts.active_account
        && c.accounts.return_to_account.is_none()
    {
        handle_sign_out_account(c, active);
    } else {
        if c.link.is_ready() {
            super::push::sign_out(c);
            c.send_rpc_tracked(&functions::auth::LogOut, PendingRpc::LogOut);
        }
        if let Some(account) = c.session.account_key() {
            if crate::storage::giveaway::forget_account(account).is_err() {
                log::warn!("Could not remove giveaway reminders on logout");
            }
            if crate::storage::ConsumedMedia::forget_account(account).is_err() {
                log::warn!("Could not remove one-time media receipts on logout");
            }
        }
        auth::clear_local_auth_state(c);
    }
}

pub(crate) fn handle_sign_out_account(c: &mut TelegramClient, target: AccountKey) {
    let is_active = c.accounts.active_account == Some(target)
        && matches!(c.auth_stage, AuthStage::Authorized)
        && c.accounts.return_to_account.is_none();

    if !is_active && !c.accounts.has_account(target) {
        return;
    }

    if is_active && c.link.is_ready() {
        super::push::sign_out(c);
        c.send_rpc_tracked(&functions::auth::LogOut, PendingRpc::LogOut);
    }

    super::ringtone_files::sign_out(c, target);
    c.accounts.accounts.retain(|entry| entry.key != target);
    let shares_user_id = c
        .accounts
        .accounts
        .iter()
        .any(|entry| entry.key.user_id == target.user_id);
    let audio_cleanup = if shares_user_id {
        AudioQueueCleanup::KeepShared
    } else {
        AudioQueueCleanup::Remove
    };
    if let Err(err) = clear_account_blobs(target, audio_cleanup) {
        log::warn!("failed to clear local stores for signed-out account: {err}");
    }
    if c.pending_notification
        .is_some_and(|link| link.account_key() == target)
    {
        c.pending_notification = None;
    }
    c.accounts.error = None;

    if is_active {
        if let Some(next_key) = c.accounts.accounts.first().map(|entry| entry.key) {
            c.accounts.set_active_flags(None);
            handle_switch_account(c, next_key);
            c.status_banner = Some("Signed out previous account and switched accounts.".to_owned());
            c.mark_dirty_slices(DirtySlices::BANNER);
        } else {
            c.accounts.return_to_account = None;
            c.accounts.set_active_flags(None);
            persist_registry(&c.accounts);
            auth::clear_local_auth_state(c);
        }
        return;
    }

    if target.env == c.session.env {
        super::push::resume(c);
    }
    if c.accounts.return_to_account == Some(target) {
        c.accounts.return_to_account = c.accounts.accounts.first().map(|entry| entry.key);
    }
    persist_registry(&c.accounts);
    c.status_banner = Some("Signed out account and cleared its local stores.".to_owned());
    c.mark_dirty_slices(
        DirtySlices::AUTH
            .union(DirtySlices::PROFILE)
            .union(DirtySlices::BANNER),
    );
}

pub(crate) fn reload_account_stores(c: &mut TelegramClient) {
    c.default_folder_id = crate::storage::load_default_launch_folder_for_session(&c.session)
        .unwrap_or_else(|err| {
            log::warn!("failed to load launch folder for account: {err}");
            None
        });
    c.active_folder_id = c.default_folder_id.unwrap_or_default();
    c.folder_manually_selected = false;
    super::outgoing::restore(c);
    c.secret_chats = load_secrets_for_session(&c.session).unwrap_or_else(|err| {
        log::warn!("failed to load secret chats for account: {err}");
        Vec::new()
    });
    c.secret_messages.clear();
    c.secret_expiry_ms.clear();
    secret::restore_secret_messages(c);
    secret::seed_secret_dialogs(c);

    c.drafts = load_drafts_for_session(&c.session).unwrap_or_else(|err| {
        log::warn!("failed to load drafts for account: {err}");
        crate::storage::DraftCache::default()
    });
    c.topic_drafts = load_topic_drafts_for_session(&c.session).unwrap_or_else(|err| {
        log::warn!("failed to load forum drafts for account: {err}");
        crate::storage::DraftCache::default()
    });
    c.draft_preview_prefs =
        load_draft_preview_prefs_for_session(&c.session).unwrap_or_else(|err| {
            log::warn!("failed to load draft preview prefs for account: {err}");
            HashMap::new()
        });
    c.send_as_defaults = load_send_as_defaults_for_session(&c.session).unwrap_or_else(|err| {
        log::warn!("failed to load send_as defaults for account: {err}");
        HashMap::new()
    });
    c.transcribe_translate.clear_session();
    if let Ok(Some(prefs)) = load_translation_prefs_for_session(&c.session) {
        c.transcribe_translate.load_preferences(prefs);
    }
    c.default_reaction = load_default_reaction_for_session(&c.session)
        .unwrap_or_else(|err| {
            log::warn!("failed to load default reaction for account: {err}");
            None
        })
        .unwrap_or_default();
    c.contacts_sync.sync_enabled =
        contacts_manage::load_persisted_sync_opt_in_for_session(&c.session);
    data_usage::reload_for_session(c);
    c.device_locations = super::DeviceLocations::restore(&c.session);
    c.consumed_ephemeral = crate::storage::ConsumedMedia::restore(&c.session);
    c.recent_searches = search_history::RecentSearches::restore(&c.session);
    c.file_downloads.clear();
    downloads::restore::load(c);
    data_usage::prune_expired_on_startup(c);
}

fn upsert_placeholder(accounts: &mut Vec<AccountSummary>, key: AccountKey, dc_id: i16) {
    if let Some(existing) = accounts.iter_mut().find(|entry| entry.key == key) {
        existing.dc_id = dc_id;
        return;
    }
    if accounts.len() >= MAX_FREE_ACCOUNTS {
        accounts.truncate(MAX_FREE_ACCOUNTS - 1);
    }
    accounts.push(AccountSummary::placeholder(key, dc_id));
}

fn persist_registry(state: &AccountsState) {
    let registry = AccountsRegistry {
        active: state.active_account,
        accounts: state.accounts.clone(),
    };
    if let Err(err) = save_accounts_registry(&registry) {
        log::warn!("failed to persist accounts registry: {err}");
    }
}
