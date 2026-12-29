//! Telegram confirms each device change before it appears in Settings.
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{functions, types},
};

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{ActiveSessionSummary, AuthStage, DeviceSetting, DirtySlices};

pub(crate) enum Request {
    List,
    Change(i64, DeviceSetting),
    Revoke(i64),
    RevokeOthers,
}

fn send(c: &mut TelegramClient, method: &impl TlFunction, request: Request) {
    if c.sessions_loading || !matches!(c.auth_stage, AuthStage::Authorized) {
        return;
    }
    if !c.link.is_ready() {
        failed(c, "Connect to manage your devices".into());
        return;
    }
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        method,
        PendingRpc::Devices(request),
    ) {
        failed(c, reason);
        return;
    }
    c.sessions_loading = true;
    c.mark_dirty_slices(DirtySlices::SESSIONS);
}

pub(super) fn load(c: &mut TelegramClient) {
    send(c, &functions::account::GetAuthorizations, Request::List);
}

pub(super) fn change(c: &mut TelegramClient, hash: i64, setting: DeviceSetting) {
    let Some(device) = c
        .active_sessions
        .iter()
        .find(|d| !d.current && d.hash == hash)
    else {
        return;
    };
    if !device.can_change(setting) {
        return;
    }
    let mut req = functions::account::ChangeAuthorizationSettings {
        hash,
        confirmed: false,
        encrypted_requests_disabled: None,
        call_requests_disabled: None,
    };
    match setting {
        DeviceSetting::ConfirmLogin => req.confirmed = true,
        DeviceSetting::Calls(allow) => req.call_requests_disabled = Some(!allow),
        DeviceSetting::SecretChats(allow) => req.encrypted_requests_disabled = Some(!allow),
    }
    send(c, &req, Request::Change(hash, setting));
}

pub(super) fn revoke(c: &mut TelegramClient, hash: i64) {
    if c.active_sessions
        .iter()
        .any(|d| d.hash == hash && !d.current)
    {
        send(
            c,
            &functions::account::ResetAuthorization { hash },
            Request::Revoke(hash),
        );
    }
}

pub(super) fn revoke_others(c: &mut TelegramClient) {
    if c.active_sessions.iter().any(|d| !d.current) {
        send(
            c,
            &functions::auth::ResetAuthorizations,
            Request::RevokeOthers,
        );
    }
}

pub(super) fn failed(c: &mut TelegramClient, reason: String) {
    c.sessions_loading = false;
    c.status_banner = Some(reason);
    c.mark_dirty_slices(DirtySlices::SESSIONS.union(DirtySlices::BANNER));
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    if c.sessions_loading {
        failed(
            c,
            "Connection lost. Reload devices to check their status.".into(),
        );
    }
}

pub(super) fn receive(c: &mut TelegramClient, request: Request, body: &[u8]) {
    c.sessions_loading = false;
    c.mark_dirty_slices(DirtySlices::SESSIONS);
    if matches!(request, Request::List) {
        list(c, body);
        return;
    }
    if !matches!(bool::from_bytes(body), Ok(true)) {
        failed(c, "Telegram did not confirm the device change".into());
        return;
    }
    let notice = match request {
        Request::List => return,
        Request::Change(hash, setting) => {
            let Some(device) = c
                .active_sessions
                .iter_mut()
                .find(|d| !d.current && d.hash == hash)
            else {
                return;
            };
            match setting {
                DeviceSetting::ConfirmLogin => device.unconfirmed = false,
                DeviceSetting::Calls(allow) => device.accepts_calls = allow,
                DeviceSetting::SecretChats(allow) => device.accepts_secret_chats = allow,
            }
            "Device settings updated"
        }
        Request::Revoke(hash) => {
            c.active_sessions.retain(|s| s.hash != hash);
            "Session terminated"
        }
        Request::RevokeOthers => {
            c.active_sessions.retain(|s| s.current);
            "All other sessions terminated"
        }
    };
    c.status_banner = Some(notice.into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

fn list(c: &mut TelegramClient, body: &[u8]) {
    let Ok(resp) = types::account::Authorizations::from_bytes(body) else {
        failed(c, "Could not read the device list".into());
        return;
    };
    let mut sessions: Vec<ActiveSessionSummary> = resp
        .authorizations
        .into_iter()
        .map(|auth| ActiveSessionSummary {
            hash: auth.hash,
            current: auth.current,
            unconfirmed: auth.unconfirmed,
            accepts_calls: !auth.call_requests_disabled,
            accepts_secret_chats: !auth.encrypted_requests_disabled,
            device_model: auth.device_model,
            platform: auth.platform,
            app_name: auth.app_name,
            app_version: auth.app_version,
            country: auth.country,
            ip: auth.ip,
            date_active: auth.date_active,
        })
        .collect();
    sessions.sort_by(|a, b| {
        b.current
            .cmp(&a.current)
            .then_with(|| b.unconfirmed.cmp(&a.unconfirmed))
            .then_with(|| b.date_active.cmp(&a.date_active))
    });
    c.active_sessions = sessions;
}
