//! A reset of saved phone numbers and a deletion of Telegram contacts use
//! separate RPCs. Never widen either confirmation after an account change.
use std::collections::BTreeSet;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions},
};

use super::{
    DirtySlices, PendingRpc, TelegramClient, format_rpc_error, has_pending_mutations, persist_sync,
    resolve_input_user, sync, tracked_rpc,
};
use crate::{AccountKey, ContentAccess};

struct Review {
    ids: BTreeSet<i64>,
    grant: ContentAccess,
}

enum Stage {
    Check(Review),
    Saved(Option<Review>),
    Contacts(BTreeSet<i64>),
}

pub(crate) struct Request {
    account: AccountKey,
    stage: Stage,
}

const CHANGED: &str = "The contact list changed. Review it again before removing contacts.";
const PARTIAL: &str = "Sync is off. Telegram removed numbers without accounts.";

pub(super) fn pending(c: &TelegramClient) -> bool {
    c.pending_rpcs
        .values()
        .any(|rpc| matches!(rpc, PendingRpc::ContactRemoval(_)))
}

fn error(c: &mut TelegramClient, reason: impl Into<String>) {
    c.contacts_sync.busy = has_pending_mutations(c);
    c.contacts_sync.error = Some(reason.into());
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

fn send(c: &mut TelegramClient, account: AccountKey, stage: Stage, query: &impl TlFunction) {
    let request = PendingRpc::ContactRemoval(Request { account, stage });
    match tracked_rpc(&mut c.link, &mut c.pending_rpcs, query, request) {
        Ok(_) => c.contacts_sync.busy = true,
        Err(reason) => error(c, reason),
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

fn current(c: &TelegramClient, account: AccountKey, review: &Review) -> bool {
    c.app_lock.content_access().as_ref() == Some(&review.grant)
        && c.contacts
            .iter()
            .map(|row| row.user_id)
            .filter(|id| *id != account.user_id)
            .collect::<BTreeSet<_>>()
            == review.ids
        && review
            .ids
            .iter()
            .all(|id| resolve_input_user(c, *id, 0).is_some())
}

pub(super) fn begin(c: &mut TelegramClient, account: AccountKey, reviewed: Option<Vec<i64>>) {
    if has_pending_mutations(c) || c.contacts_sync.loading_saved {
        return;
    }
    let Some(grant) = c.app_lock.content_access() else {
        return;
    };
    c.contacts_sync.status_message = None;
    c.contacts_sync.error = None;
    if let Some(rows) = reviewed {
        if !c.link.is_ready() {
            error(c, "Reconnect to check the contact list before removal.");
            return;
        }
        let review = Review {
            ids: rows.into_iter().collect(),
            grant,
        };
        if review.ids.is_empty() || !current(c, account, &review) {
            error(c, CHANGED);
            return;
        }
        // An unloaded or outdated list cannot authorize a bulk removal.
        send(
            c,
            account,
            Stage::Check(review),
            &functions::contacts::GetContacts { hash: 0 },
        );
    } else {
        reset_numbers(c, account, None);
    }
}

fn reset_numbers(c: &mut TelegramClient, account: AccountKey, review: Option<Review>) {
    if !persist_sync(c, false) {
        return;
    }
    if !c.link.is_ready() {
        error(c, "Sync is off. Reconnect to remove saved numbers.");
        return;
    }
    send(
        c,
        account,
        Stage::Saved(review),
        &functions::contacts::ResetSaved,
    );
}

fn complete(c: &mut TelegramClient, message: String) {
    c.contacts_sync.busy = has_pending_mutations(c);
    c.contacts_sync.error = None;
    c.contacts_sync.status_message = Some(message.clone());
    c.status_banner = Some(message);
    c.send_rpc_tracked(
        &functions::contacts::GetContacts { hash: 0 },
        PendingRpc::GetContacts,
    );
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}

fn numbers_removed(c: &mut TelegramClient, account: AccountKey, review: Option<Review>) {
    c.contacts_sync.saved_contacts.clear();
    c.contacts_sync.saved_checked = false;
    c.contacts_sync.last_imported_count = 0;
    c.contacts_sync.last_retry_count = 0;
    let Some(review) = review else {
        complete(
            c,
            "Sync is off. Telegram removed saved numbers without Telegram accounts.".into(),
        );
        return;
    };
    c.contacts_sync.status_message = Some(PARTIAL.into());
    if !current(c, account, &review) || c.contacts_sync.sync_enabled {
        error(c, CHANGED);
        return;
    }
    let Some(id) = review
        .ids
        .iter()
        .map(|id| resolve_input_user(c, *id, 0))
        .collect::<Option<Vec<_>>>()
    else {
        error(c, CHANGED);
        return;
    };
    send(
        c,
        account,
        Stage::Contacts(review.ids),
        &functions::contacts::DeleteContacts { id },
    );
}

pub(in crate::client) fn receive(
    c: &mut TelegramClient,
    request: Request,
    body: &[u8],
    now_ms: u64,
) {
    let account = request.account;
    if c.session.account_key() != Some(account) {
        return;
    }
    c.contacts_sync.busy = has_pending_mutations(c);
    match request.stage {
        Stage::Check(review) => {
            let Ok(enums::contacts::Contacts::Contacts(data)) =
                enums::contacts::Contacts::from_bytes(body)
            else {
                error(c, "Telegram could not confirm the contact list. Try again.");
                return;
            };
            let server_ids = data
                .contacts
                .iter()
                .map(|row| row.user_id)
                .filter(|id| *id != account.user_id)
                .collect::<BTreeSet<_>>();
            sync::apply_contacts(c, &data);
            if server_ids != review.ids || !current(c, account, &review) || has_pending_mutations(c)
            {
                error(c, CHANGED);
                return;
            }
            reset_numbers(c, account, Some(review));
        }
        Stage::Saved(review) => {
            if matches!(bool::from_bytes(body), Ok(true)) {
                numbers_removed(c, account, review);
            } else {
                error(
                    c,
                    "Sync is off. Telegram did not confirm removal of saved numbers.",
                );
            }
        }
        Stage::Contacts(ids) => {
            if enums::Updates::from_bytes(body).is_err() {
                error(
                    c,
                    "Telegram did not confirm contact removal. Check your contact list.",
                );
                return;
            }
            sync::handle_updates_bytes(c, body, now_ms);
            c.contacts.retain(|row| !ids.contains(&row.user_id));
            complete(
                c,
                format!(
                    "Sync is off. Telegram removed saved numbers and {} contacts.",
                    ids.len()
                ),
            );
        }
    }
}

pub(in crate::client) fn failed(c: &mut TelegramClient, request: Request, err: &RpcErrorInfo) {
    if c.session.account_key() == Some(request.account) {
        error(c, format_rpc_error(err));
    }
}
