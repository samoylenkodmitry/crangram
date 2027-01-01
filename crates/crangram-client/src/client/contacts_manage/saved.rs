//! Telegram can require an export session to return the saved contact list.
//! Only an explicit Settings action may request that session.

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{functions, types},
};

use super::{
    DirtySlices, PendingRpc, SavedPhoneContact, TelegramClient, format_rpc_error, tracked_rpc,
};

pub(crate) enum Request {
    Refresh,
    Begin,
    Read(i64),
    Finish,
}

fn send(c: &mut TelegramClient, query: &impl TlFunction, request: Request) -> Result<(), String> {
    tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        query,
        PendingRpc::SavedContacts(request),
    )
    .map(|_| ())
}

fn finish(c: &mut TelegramClient, id: i64, success: bool) -> Result<(), String> {
    send(
        c,
        &functions::InvokeWithTakeout {
            takeout_id: id,
            query: functions::account::FinishTakeoutSession { success },
        },
        Request::Finish,
    )
}

fn done(c: &mut TelegramClient, error: Option<String>) {
    c.contacts_sync.loading_saved = false;
    if error.is_some() {
        c.contacts_sync.error = error;
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(in crate::client) fn check(c: &mut TelegramClient) {
    if c.contacts_sync.loading_saved || c.contacts_sync.busy {
        return;
    }
    if !c.link.is_ready() {
        done(c, Some("Reconnect to check saved contacts.".into()));
        return;
    }
    c.contacts_sync.error = None;
    c.contacts_sync.status_message = None;
    c.contacts_sync.loading_saved = true;
    let query = functions::account::InitTakeoutSession {
        contacts: true,
        message_users: false,
        message_chats: false,
        message_megagroups: false,
        message_channels: false,
        files: false,
        file_max_size: None,
    };
    if let Err(reason) = send(c, &query, Request::Begin) {
        done(c, Some(reason));
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(super) fn refresh(c: &mut TelegramClient) {
    if c.contacts_sync.loading_saved || c.contacts_sync.export_required {
        return;
    }
    if send(c, &functions::contacts::GetSaved, Request::Refresh).is_ok() {
        c.contacts_sync.loading_saved = true;
    }
}

fn read(c: &mut TelegramClient, id: i64) {
    let query = functions::InvokeWithTakeout {
        takeout_id: id,
        query: functions::contacts::GetSaved,
    };
    if let Err(error) = send(c, &query, Request::Read(id)) {
        c.contacts_sync.error = Some(error);
        if let Err(reason) = finish(c, id, false) {
            done(c, Some(reason));
        }
    }
}

fn replace(c: &mut TelegramClient, body: &[u8]) -> bool {
    let Ok(items) = Vec::<types::SavedPhoneContact>::from_bytes(body) else {
        c.contacts_sync.error = Some("Unexpected saved contacts reply from Telegram.".into());
        return false;
    };
    c.contacts_sync.saved_contacts = items
        .into_iter()
        .map(|saved| SavedPhoneContact {
            phone: saved.phone,
            first_name: saved.first_name,
            last_name: saved.last_name,
            date: saved.date,
        })
        .collect();
    c.contacts_sync.saved_checked = true;
    true
}

pub(in crate::client) fn receive(c: &mut TelegramClient, request: Request, body: &[u8]) {
    match request {
        Request::Refresh => {
            replace(c, body);
            done(c, None);
        }
        Request::Begin => {
            if let Ok(session) = types::account::Takeout::from_bytes(body) {
                c.contacts_sync.export_required = true;
                read(c, session.id);
            } else {
                done(c, Some("Telegram did not start a contacts export.".into()));
            }
        }
        Request::Read(id) => {
            let success = replace(c, body);
            if let Err(reason) = finish(c, id, success) {
                done(c, Some(reason));
            }
        }
        Request::Finish => {
            let error = (!matches!(bool::from_bytes(body), Ok(true)))
                .then(|| "Telegram did not confirm the end of the contacts export.".into());
            done(c, error);
        }
    }
}

pub(in crate::client) fn failed(c: &mut TelegramClient, request: Request, error: &RpcErrorInfo) {
    match request {
        Request::Refresh if error.message == "TAKEOUT_REQUIRED" => {
            c.contacts_sync.export_required = true;
            done(c, None);
        }
        Request::Read(id) => {
            c.contacts_sync.error = Some(format_rpc_error(error));
            if let Err(reason) = finish(c, id, false) {
                done(c, Some(reason));
            }
        }
        _ => {
            let message = error.message.strip_prefix("TAKEOUT_INIT_DELAY_")
                .and_then(|value| value.parse::<u32>().ok())
                .map_or_else(|| format_rpc_error(error), |seconds|
                    format!("Telegram requires a delay. Request the contacts export again in {seconds} seconds."));
            done(c, Some(message));
        }
    }
}
