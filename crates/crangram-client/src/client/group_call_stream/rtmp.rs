//! Broadcast credentials belong to one open host panel in one unlocked visit.

use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};
use zeroize::Zeroizing;

use crate::{
    ContentAccess, DirtySlices, GroupCallRtmpConfig, RtmpField, RtmpKeyVisibility, RtmpTarget,
    RtmpUrlAction,
    client::{PendingRpc, TelegramClient, group_calls::set_error, tracked_rpc},
};

#[derive(Default)]
pub(in crate::client) struct State {
    revision: u64,
    session: Option<Session>,
}

struct Session {
    target: RtmpTarget,
    access: ContentAccess,
    visit: u64,
    key: Option<Zeroizing<String>>,
}

fn current(c: &TelegramClient) -> Option<RtmpTarget> {
    if !c.group_call.open || !c.app_lock.visible() {
        return None;
    }
    let target = c.group_call.room.as_ref()?.rtmp_target()?;
    c.group_call
        .target_chat
        .is_none_or(|chat| chat == target.chat)
        .then_some(target)
}

fn valid(c: &TelegramClient, target: RtmpTarget) -> bool {
    current(c) == Some(target)
        && c.rtmp.session.as_ref().is_some_and(|s| {
            s.target == target
                && c.app_lock.content_access().as_ref() == Some(&s.access)
                && c.app_lock.visits().value().0 == s.visit
        })
}

pub(in crate::client) fn clear(c: &mut TelegramClient) {
    c.rtmp.session = None;
    if let Some(room) = c.group_call.room.as_mut()
        && room.rtmp.take().is_some()
    {
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(in crate::client) fn discard_stale(c: &mut TelegramClient) {
    if c.rtmp.session.as_ref().is_some_and(|s| !valid(c, s.target)) {
        clear(c);
    }
}

pub(in crate::client) fn load(c: &mut TelegramClient, target: RtmpTarget, action: RtmpUrlAction) {
    discard_stale(c);
    if current(c) != Some(target) || c.group_call.busy || c.group_call.loading {
        return;
    }
    if (action.revoke() || target.revision.is_some())
        && c.rtmp_value(target, RtmpField::Server).is_none()
    {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to configure external broadcasting");
        return;
    }
    let Some(peer) = c.input_peer_for(target.chat) else {
        set_error(c, "Broadcast peer is unavailable");
        return;
    };
    let Some(access) = c.app_lock.content_access() else {
        return;
    };
    let Some(room) = c.group_call.room.as_mut() else {
        return;
    };
    let revoked_count = room.rtmp.as_ref().map_or(0, |cfg| cfg.revoked_count);
    c.rtmp.revision = c.rtmp.revision.wrapping_add(1);
    let revision = c.rtmp.revision;
    let target = RtmpTarget {
        revision: Some(revision),
        ..target
    };
    room.rtmp = Some(GroupCallRtmpConfig {
        revision,
        loading: true,
        revoked_count,
        ..Default::default()
    });
    c.rtmp.session = Some(Session {
        target,
        access,
        visit: c.app_lock.visits().value().0,
        key: None,
    });
    c.group_call.error = None;
    c.group_call.status_message = None;
    c.mark_dirty_slices(DirtySlices::CALL);
    let req = functions::phone::GetGroupCallStreamRtmpUrl {
        live_story: false,
        peer,
        revoke: action.revoke(),
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::GetGroupCallRtmpUrl { target, action },
    ) {
        failed(c, target, reason);
    }
}

pub(in crate::client) fn received(
    c: &mut TelegramClient,
    target: RtmpTarget,
    action: RtmpUrlAction,
    body: &[u8],
) {
    discard_stale(c);
    if !valid(c, target) {
        return;
    }
    let Ok(rtmp) = types::phone::GroupCallStreamRtmpUrl::from_bytes(body) else {
        failed(c, target, "Failed to decode RTMP stream credentials".into());
        return;
    };
    let key = Zeroizing::new(rtmp.key);
    if key.is_empty() || rtmp.url.is_empty() {
        failed(
            c,
            target,
            "Telegram returned incomplete RTMP settings".into(),
        );
        return;
    }
    let Some(session) = c.rtmp.session.as_mut() else {
        return;
    };
    let Some(cfg) = c
        .group_call
        .room
        .as_mut()
        .and_then(|r| r.rtmp.as_mut())
        .filter(|cfg| cfg.loading)
    else {
        return;
    };
    session.key = Some(key);
    cfg.url = rtmp.url;
    cfg.loading = false;
    cfg.key_ready = true;
    cfg.visibility = RtmpKeyVisibility::Masked;
    if action.revoke() {
        cfg.revoked_count = cfg.revoked_count.saturating_add(1);
        c.group_call.status_message = Some("Stream key replaced. Update your encoder.".into());
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(in crate::client) fn failed(c: &mut TelegramClient, target: RtmpTarget, reason: String) {
    discard_stale(c);
    if valid(c, target) {
        clear(c);
        set_error(c, &reason);
    }
}

pub(in crate::client) fn visibility(
    c: &mut TelegramClient,
    target: RtmpTarget,
    visibility: RtmpKeyVisibility,
) {
    if valid(c, target)
        && let Some(cfg) = c.group_call.room.as_mut().and_then(|r| r.rtmp.as_mut())
        && cfg.key_ready
        && cfg.visibility != visibility
    {
        cfg.visibility = visibility;
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

impl TelegramClient {
    /// Resolves a host action at the time of the tap. A stale panel cannot access a later key.
    #[must_use]
    pub fn rtmp_value(&self, target: RtmpTarget, field: RtmpField) -> Option<&str> {
        if !valid(self, target) {
            return None;
        }
        let cfg = self.group_call.room.as_ref()?.rtmp.as_ref()?;
        if !cfg.key_ready || cfg.loading {
            return None;
        }
        match field {
            RtmpField::Server => Some(&cfg.url),
            RtmpField::VisibleKey if cfg.visibility != RtmpKeyVisibility::Revealed => None,
            RtmpField::CopyKey | RtmpField::VisibleKey => self
                .rtmp
                .session
                .as_ref()?
                .key
                .as_ref()
                .map(|value| value.as_str()),
        }
    }
}
