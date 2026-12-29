//! Keep website revocations separate from device logouts and bot blocking.
use std::{collections::HashMap, sync::Arc};

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{functions::account, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, tracked_rpc};
use crate::{
    AuthStage, DirtySlices, Website, WebsiteAccess, WebsiteId, WebsiteRevocation, WebsiteStatus,
    updates::extract_user_record,
};

pub(crate) enum Request {
    List,
    Revoke(WebsiteRevocation),
}

fn status(c: &mut TelegramClient, next: WebsiteStatus) {
    Arc::make_mut(&mut c.websites).status = next;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn failed(c: &mut TelegramClient) {
    let next = match c.websites.status {
        WebsiteStatus::Loading => WebsiteStatus::LoadFailed,
        WebsiteStatus::Revoking(_) => WebsiteStatus::RevokeFailed,
        _ => return,
    };
    status(c, next);
}

fn send(c: &mut TelegramClient, method: &impl TlFunction, request: Request) {
    if c.websites.status.busy() || !matches!(c.auth_stage, AuthStage::Authorized) {
        return;
    }
    let next = match request {
        Request::List => WebsiteStatus::Loading,
        Request::Revoke(target) => WebsiteStatus::Revoking(target),
    };
    status(c, next);
    if !c.link.is_ready()
        || tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            method,
            PendingRpc::Websites(request),
        )
        .is_err()
    {
        failed(c);
    }
}

pub(super) fn load(c: &mut TelegramClient) {
    send(c, &account::GetWebAuthorizations, Request::List);
}

pub(super) fn revoke(c: &mut TelegramClient, target: WebsiteRevocation) {
    match target {
        WebsiteRevocation::One(id) if c.websites.sites.iter().any(|s| s.id == id) => {
            send(
                c,
                &account::ResetWebAuthorization { hash: id.0 },
                Request::Revoke(target),
            );
        }
        WebsiteRevocation::All if !c.websites.sites.is_empty() => {
            send(c, &account::ResetWebAuthorizations, Request::Revoke(target));
        }
        _ => {}
    }
}

pub(super) fn receive(c: &mut TelegramClient, request: Request, body: &[u8]) {
    match request {
        Request::List => list(c, body),
        Request::Revoke(target) => {
            if !matches!(bool::from_bytes(body), Ok(true)) {
                failed(c);
                return;
            }
            let sites = &mut Arc::make_mut(&mut c.websites).sites;
            match target {
                WebsiteRevocation::One(id) => sites.retain(|s| s.id != id),
                WebsiteRevocation::All => sites.clear(),
            }
            status(c, WebsiteStatus::Ready);
        }
    }
}

fn list(c: &mut TelegramClient, body: &[u8]) {
    let Ok(response) = types::account::WebAuthorizations::from_bytes(body) else {
        failed(c);
        return;
    };
    let now = unix_time_secs() as i32;
    let names: HashMap<_, _> = response
        .users
        .iter()
        .filter_map(|u| extract_user_record(u, now))
        .map(|u| (u.id, u.display_name()))
        .collect();
    let mut sites: Vec<_> = response
        .authorizations
        .into_iter()
        .map(|web| Website {
            id: WebsiteId(web.hash),
            domain: web.domain,
            bot: names.get(&web.bot_id).cloned(),
            browser: web.browser,
            platform: web.platform,
            region: web.region,
            ip: web.ip,
            created: web.date_created,
            active: web.date_active,
        })
        .collect();
    sites.sort_by_key(|s| core::cmp::Reverse(s.active));
    c.websites = Arc::new(WebsiteAccess {
        sites,
        status: WebsiteStatus::Ready,
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
