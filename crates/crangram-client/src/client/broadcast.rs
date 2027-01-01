//! Stream discovery uses the data center of the broadcast. A reply belongs
//! to one room visit, even when the person leaves and reopens the same call.

mod segment;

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
    kind: Fetch,
}

#[derive(Clone, Copy)]
enum Fetch {
    Channels,
    Media(i64),
}

pub(super) fn cancel(c: &mut TelegramClient) {
    c.group_call.broadcast = None;
    c.broadcast.request = None;
    c.group_call.stream_channels_loading = false;
}

pub(super) fn refresh(c: &mut TelegramClient) {
    if c.group_call.broadcast.is_none()
        && c.group_call.open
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
    start(c, room.call_ref, dc, Fetch::Channels);
}

pub(super) fn stop(c: &mut TelegramClient, generation: u64) {
    if c.group_call
        .broadcast
        .as_ref()
        .is_some_and(|p| p.generation == generation)
    {
        cancel(c);
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(super) fn play(c: &mut TelegramClient, call: GroupCallRef) {
    let Some(room) = c
        .group_call
        .room
        .as_ref()
        .filter(|room| room.call_ref == call)
    else {
        return;
    };
    if !room.joined
        || !room.rtmp_stream
        || !c.group_call.open
        || c.group_call.loading
        || c.broadcast.request.is_some()
        || c.group_call.broadcast.is_some()
    {
        return;
    }
    let (Some(edge), Some(dc)) = (room.live_edge_ms(), room.stream_dc_id) else {
        return;
    };
    // Telegram's stream clock has one-second segments and a two-segment live buffer.
    let target = room
        .replay_timestamp_ms
        .unwrap_or_else(|| edge.saturating_sub(2 * segment::DURATION_MS));
    let at = target.max(0) / segment::DURATION_MS * segment::DURATION_MS;
    c.group_call.broadcast = Some(crate::BroadcastPlayback {
        generation: c.broadcast.sequence.wrapping_add(1),
        retry: None,
        current: None,
        next: None,
    });
    start(c, call, dc, Fetch::Media(at));
}

pub(super) fn advance(c: &mut TelegramClient, id: u64) {
    let Some(state) = &mut c.group_call.broadcast else {
        return;
    };
    if !state.current.as_ref().is_some_and(|part| part.id == id) {
        return;
    }
    state.current = state.next.take();
    c.mark_dirty_slices(DirtySlices::CALL);
    buffer(c);
}

fn buffer(c: &mut TelegramClient) {
    let Some(room) = &mut c.group_call.room else {
        return;
    };
    let Some(state) = &c.group_call.broadcast else {
        return;
    };
    let (Some(part), Some(dc)) = (&state.current, room.stream_dc_id) else {
        return;
    };
    let Some(next) = part.at_ms.checked_add(segment::DURATION_MS) else {
        cancel(c);
        return;
    };
    if let Some(channel) = room.stream_channels.iter_mut().find(|ch| ch.channel == 1) {
        // A decoded part proves a lower bound for the edge, even after discovery.
        channel.last_timestamp_ms = channel.last_timestamp_ms.max(next);
    }
    if room.replay_timestamp_ms.is_some() {
        room.replay_timestamp_ms = Some(part.at_ms);
    }
    if state.next.is_none() && state.retry.is_none() && c.broadcast.request.is_none() {
        let call = room.call_ref;
        start(c, call, dc, Fetch::Media(next));
    }
}

fn start(c: &mut TelegramClient, call: GroupCallRef, dc: i16, kind: Fetch) {
    let id = c.broadcast.sequence.wrapping_add(1);
    c.broadcast.sequence = id;
    c.broadcast.request = Some(Request { call, dc, id, kind });
    c.group_call.stream_channels_loading = matches!(kind, Fetch::Channels);
    c.group_call.error = None;
    c.mark_dirty_slices(DirtySlices::CALL);
    if !c.link.is_ready() {
        fail(c, id, "Reconnect to load the broadcast.".into());
    } else if dc == c.session.home_dc.bare_id() {
        media_ready(c, dc);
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
    match request.kind {
        Fetch::Media(at) => send(c, request, &segment::request(request.call, at)),
        Fetch::Channels => send(
            c,
            request,
            &functions::phone::GetGroupCallStreamChannels {
                call: input_group_call(request.call),
            },
        ),
    }
}

fn send(c: &mut TelegramClient, request: Request, req: &impl crangram_tl::TlFunction) {
    let Request { dc, id, .. } = request;
    if dc == c.session.home_dc.bare_id() {
        if let Err(reason) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            req,
            PendingRpc::Broadcast { id },
        ) {
            fail(c, id, reason);
        }
        return;
    }
    let Some(entry) = c.media_links.get_mut(&dc) else {
        return;
    };
    if entry.auth != MediaDcAuth::Authorized || !entry.link.is_ready() {
        return;
    }
    match entry.link.send_rpc(req) {
        Ok(message) => {
            entry
                .pending_rpcs
                .insert(message, (id, MediaRpcKind::Broadcast));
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

fn finish(c: &mut TelegramClient, id: u64) -> Option<Fetch> {
    let active = c.broadcast.request.filter(|req| req.id == id)?;
    c.broadcast.request = None;
    c.group_call.stream_channels_loading = false;
    c.mark_dirty_slices(DirtySlices::CALL);
    (c.group_call.open
        && c.group_call.room.as_ref().is_some_and(|room| {
            room.call_ref == active.call && room.stream_dc_id == Some(active.dc)
        }))
    .then_some(active.kind)
}

pub(super) fn rpc_error(c: &mut TelegramClient, id: u64, error: &crangram_mtproto::RpcErrorInfo) {
    if (error.message == "TIME_TOO_BIG" || error.flood_wait_secs().is_some())
        && let Some(request) = c.broadcast.request.filter(|r| r.id == id)
        && let Fetch::Media(at_ms) = request.kind
        && finish(c, id).is_some()
        && let Some(state) = &mut c.group_call.broadcast
    {
        state.retry = Some(crate::BroadcastRetry {
            request_id: id,
            at_ms,
        });
        return;
    }
    fail(c, id, super::format_rpc_error(error));
}

pub(super) fn retry(c: &mut TelegramClient, id: u64) {
    let Some(room) = &c.group_call.room else {
        return;
    };
    let Some(dc) = room.stream_dc_id else { return };
    let Some(state) = &mut c.group_call.broadcast else {
        return;
    };
    let Some(retry) = state.retry.filter(|r| r.request_id == id) else {
        return;
    };
    let call = room.call_ref;
    state.retry = None;
    start(c, call, dc, Fetch::Media(retry.at_ms));
}

pub(super) fn fail(c: &mut TelegramClient, id: u64, reason: String) {
    if finish(c, id).is_some() {
        c.group_call.broadcast = None;
        c.group_call.error = Some(reason);
    }
}

pub(super) fn receive(c: &mut TelegramClient, id: u64, body: &[u8]) {
    let Some(kind) = finish(c, id) else { return };
    if let Fetch::Media(at) = kind {
        let Some(part) = segment::decode(body, id, at) else {
            c.group_call.broadcast = None;
            c.group_call.error =
                Some("Could not read this broadcast segment. Refresh the stream.".into());
            return;
        };
        let Some(state) = &mut c.group_call.broadcast else {
            return;
        };
        let size = part.media.len() as u64;
        if state.current.is_none() {
            state.current = Some(part);
        } else {
            state.next = Some(part);
        }
        super::data_usage::record_bytes(
            c,
            crate::MediaUsageKind::Videos,
            crate::TransferDirection::Received,
            size,
        );
        buffer(c);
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
