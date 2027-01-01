//! Stream discovery uses the data center of the broadcast. A reply belongs
//! to one room visit, even when the person leaves and reopens the same call.

use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};

use super::{
    PendingRpc, TelegramClient,
    group_calls::input_group_call,
    tracked_rpc,
    transfers::{self, MediaDcAuth, MediaRpcKind},
};
use crate::{DirtySlices, GroupCallRef, GroupCallStreamChannelView};

#[derive(Default)]
pub(super) struct Discovery {
    sequence: u64,
    request: Option<Request>,
}

#[derive(Clone, Copy)]
struct Request {
    call: GroupCallRef,
    dc: i16,
    id: u64,
}

pub(super) fn cancel(c: &mut TelegramClient) {
    c.broadcast.request = None;
    c.group_call.stream_channels_loading = false;
}

pub(super) fn refresh(c: &mut TelegramClient) {
    if c.group_call.open
        && !c.group_call.loading
        && let Some(room) = &c.group_call.room
    {
        if room.stream_dc_id.is_none() {
            super::group_calls::handle_load_room(c, room.chat, room.call_ref);
        } else {
            load(c);
        }
    }
}

pub(super) fn load(c: &mut TelegramClient) {
    let Some(room) = c.group_call.room.as_ref() else {
        return;
    };
    if !c.group_call.open || c.group_call.loading || c.group_call.stream_channels_loading {
        return;
    }
    let Some(dc) = room.stream_dc_id else {
        c.group_call.error =
            Some("This room has no stream yet. Refresh the room to try again.".into());
        c.mark_dirty_slices(DirtySlices::CALL);
        return;
    };
    let id = c.broadcast.sequence.wrapping_add(1);
    c.broadcast.sequence = id;
    let call = room.call_ref;
    c.broadcast.request = Some(Request { call, dc, id });
    c.group_call.stream_channels_loading = true;
    c.group_call.error = None;
    c.mark_dirty_slices(DirtySlices::CALL);
    if !c.link.is_ready() {
        fail(c, id, "Reconnect to load the broadcast.".into());
    } else if dc == c.session.home_dc.bare_id() {
        let req = functions::phone::GetGroupCallStreamChannels {
            call: input_group_call(call),
        };
        if let Err(reason) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::GetGroupCallStreamChannels { id },
        ) {
            fail(c, id, reason);
        }
    } else {
        if crangram_mtproto::dc_endpoint(c.session.env, crangram_mtproto::DcId(dc)).is_none() {
            fail(c, id, "The broadcast data center is unavailable.".into());
            return;
        }
        transfers::ensure_media_link(c, dc);
        media_ready(c, dc);
    }
}

pub(super) fn media_ready(c: &mut TelegramClient, dc: i16) {
    let Some(request) = c.broadcast.request.filter(|req| req.dc == dc) else {
        return;
    };
    let Some(entry) = c.media_links.get_mut(&dc) else {
        return;
    };
    if entry.auth != MediaDcAuth::Authorized || !entry.link.is_ready() {
        return;
    }
    let req = functions::phone::GetGroupCallStreamChannels {
        call: input_group_call(request.call),
    };
    match entry.link.send_rpc(&req) {
        Ok(message) => {
            entry
                .pending_rpcs
                .insert(message, (request.id, MediaRpcKind::StreamChannels));
        }
        Err(_) => media_failed(c, dc),
    }
}

pub(super) fn media_failed(c: &mut TelegramClient, dc: i16) {
    if let Some(request) = c.broadcast.request.filter(|req| req.dc == dc) {
        fail(
            c,
            request.id,
            "Could not connect to the broadcast. Try again.".into(),
        );
    }
}

fn finish(c: &mut TelegramClient, id: u64) -> bool {
    let Some(active) = c.broadcast.request.filter(|req| req.id == id) else {
        return false;
    };
    cancel(c);
    c.mark_dirty_slices(DirtySlices::CALL);
    c.group_call.open
        && c.group_call.room.as_ref().is_some_and(|room| {
            room.call_ref == active.call && room.stream_dc_id == Some(active.dc)
        })
}

pub(super) fn fail(c: &mut TelegramClient, id: u64, reason: String) {
    if finish(c, id) {
        c.group_call.error = Some(reason);
    }
}

pub(super) fn receive(c: &mut TelegramClient, id: u64, body: &[u8]) {
    if !finish(c, id) {
        return;
    }
    let Ok(resp) = types::phone::GroupCallStreamChannels::from_bytes(body) else {
        c.group_call.error = Some("Could not read the broadcast channels. Try again.".into());
        return;
    };
    let Some(room) = &mut c.group_call.room else {
        return;
    };
    room.stream_channels = resp
        .channels
        .into_iter()
        .filter(|ch| ch.last_timestamp_ms > 0 && ch.channel > 0)
        .map(|ch| GroupCallStreamChannelView {
            channel: ch.channel,
            scale: ch.scale,
            last_timestamp_ms: ch.last_timestamp_ms,
        })
        .collect();
    room.replay_timestamp_ms = room.replay_position(room.replay_timestamp_ms);
}
