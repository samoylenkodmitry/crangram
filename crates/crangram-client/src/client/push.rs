//! Reconcile Telegram's account registrations with Cranpose permission and token events.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crangram_tl::{TlDeserialize, api::functions::account};
use cranpose_services::{
    InboxObserver, PushPlatform, PushToken, default_notifier, observe_push_token_changes,
    push_token, request_push_registration,
};

use super::{PendingRpc, TelegramClient};
use crate::model::{AuthStage, DirtySlices};

#[derive(PartialEq, Eq)]
pub(crate) enum Change {
    Register(PushToken, Vec<i64>),
    Remove(PushToken),
}

pub(super) struct Registration {
    allowed: bool,
    // Keep superseded registrations until Telegram confirms their removal.
    confirmed: Vec<(PushToken, Vec<i64>)>,
    failed: Vec<Change>,
    changed: Arc<AtomicBool>,
    _observer: InboxObserver,
}

impl Registration {
    pub(super) fn new(wake: coroflow::Sender<()>) -> Self {
        let changed = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&changed);
        let observer = observe_push_token_changes(move || {
            signal.store(true, Ordering::Release);
            let _ = wake.try_send(());
        });
        Self {
            allowed: default_notifier().allowed(),
            confirmed: Vec::new(),
            failed: Vec::new(),
            changed,
            _observer: observer,
        }
    }

    pub(super) fn take_change(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    pub(super) fn disconnected(&mut self) {
        self.failed.clear();
    }

    pub(super) fn reset_account(&mut self) {
        self.confirmed.clear();
        self.failed.clear();
    }

    fn desired(&self) -> Option<PushToken> {
        if !self.allowed {
            return None;
        }
        push_token().filter(|t| !t.token.trim().is_empty() && push_type(t.platform).is_some())
    }

    fn next(&self, c: &TelegramClient) -> Option<Change> {
        let desired = self.desired();
        for (old, _) in &self.confirmed {
            if Some(old) != desired.as_ref()
                && !self
                    .failed
                    .iter()
                    .any(|f| matches!(f, Change::Remove(t) if t == old))
            {
                return Some(Change::Remove(old.clone()));
            }
        }
        let token = desired?;
        let others = other_push_accounts(c);
        if self
            .confirmed
            .iter()
            .any(|(t, ids)| t == &token && ids == &others)
        {
            return None;
        }
        let register = Change::Register(token, others);
        (!self.failed.contains(&register)).then_some(register)
    }
}

pub(super) fn granted(c: &mut TelegramClient) {
    c.push.allowed = true;
    request_push_registration();
    resume(c);
}

pub(super) fn revoked(c: &mut TelegramClient) {
    c.push.allowed = false;
    c.posted_alerts.clear();
    c.stories.withdraw_alerts();
    resume(c);
}

pub(super) fn resume(c: &mut TelegramClient) {
    c.push.failed.clear();
    token_changed(c);
}

pub(super) fn token_changed(c: &mut TelegramClient) {
    c.mark_dirty_slices(DirtySlices::PROFILE);
    reconcile(c);
}

fn pending(c: &TelegramClient) -> Option<&Change> {
    c.pending_rpcs.values().find_map(|rpc| match rpc {
        PendingRpc::Push(change) => Some(change),
        _ => None,
    })
}

fn removal(c: &TelegramClient, token: &PushToken) -> Option<account::UnregisterDevice> {
    Some(account::UnregisterDevice {
        token_type: push_type(token.platform)?,
        token: token.token.clone(),
        other_uids: other_push_accounts(c),
    })
}

pub(super) fn reconcile(c: &mut TelegramClient) {
    if !matches!(c.auth_stage, AuthStage::Authorized) || !c.link.is_ready() || pending(c).is_some()
    {
        return;
    }
    let Some(change) = c.push.next(c) else {
        return;
    };
    match &change {
        Change::Register(token, other_uids) => {
            let Some(token_type) = push_type(token.platform) else {
                return;
            };
            let request = account::RegisterDevice {
                no_muted: false,
                token_type,
                token: token.token.clone(),
                app_sandbox: false,
                secret: Vec::new(),
                other_uids: other_uids.clone(),
            };
            c.send_rpc_tracked(&request, PendingRpc::Push(change));
        }
        Change::Remove(token) => {
            if let Some(request) = removal(c, token) {
                c.send_rpc_tracked(&request, PendingRpc::Push(change));
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::PROFILE);
}

pub(super) fn result(c: &mut TelegramClient, change: Change, response: Option<&[u8]>) {
    if response.is_some_and(|body| bool::from_bytes(body).unwrap_or(false)) {
        match change {
            Change::Register(token, others) => {
                c.push.confirmed.retain(|(t, _)| t != &token);
                c.push.confirmed.push((token, others));
            }
            Change::Remove(token) => c.push.confirmed.retain(|(t, _)| t != &token),
        }
    } else {
        // Never retry the same rejected RPC from its own response.
        c.push.failed.push(change);
    }
    // Permission, the device token or the list of accounts can change in flight.
    token_changed(c);
}

pub(super) fn sign_out(c: &mut TelegramClient) {
    let registering = match pending(c) {
        Some(Change::Register(token, _)) => Some(token.clone()),
        _ => None,
    };
    let mut known = std::mem::take(&mut c.push.confirmed);
    if let Some(token) = registering
        && !known.iter().any(|(t, _)| t == &token)
    {
        known.push((token, Vec::new()));
    }
    for (token, _) in known {
        if let Some(request) = removal(c, &token)
            && super::request_id(&mut c.link, &request).is_err()
        {
            log::warn!("Could not send push removal before sign-out");
        }
    }
}

pub(super) fn status(c: &TelegramClient) -> String {
    if !c.push.allowed {
        return "Disabled".to_owned();
    }
    let desired = c.push.desired();
    if c.push
        .confirmed
        .iter()
        .any(|(t, _)| Some(t) != desired.as_ref())
    {
        return "Old registration pending removal".to_owned();
    }
    let Some(token) = desired else {
        return "Local only".to_owned();
    };
    let state = if pending(c).is_some() {
        "updating"
    } else if c
        .push
        .confirmed
        .iter()
        .any(|(t, ids)| t == &token && ids == &other_push_accounts(c))
    {
        "registered"
    } else {
        "not registered"
    };
    format!("{:?} {state}", token.platform)
}

fn push_type(platform: PushPlatform) -> Option<i32> {
    match platform {
        PushPlatform::Apns => Some(1),
        PushPlatform::Fcm => Some(2),
        PushPlatform::ApnsVoip => Some(9),
        PushPlatform::WebPush => Some(10),
        PushPlatform::LocalOnly => None,
    }
}

fn other_push_accounts(c: &TelegramClient) -> Vec<i64> {
    c.accounts
        .accounts
        .iter()
        .map(|account| account.key)
        .filter(|key| key.env == c.session.env && Some(key.user_id) != c.session.user_id)
        .map(|key| key.user_id)
        .collect()
}
