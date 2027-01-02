//! Stream discovery uses the data center of the broadcast. A reply belongs
//! to one room visit, even when the person leaves and reopens the same call.

mod participant;
mod segment;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
pub(super) use participant::{
    participants_changed, select_quality, select_source, toggle_publisher,
};

use super::{
    PendingRpc, TelegramClient,
    group_calls::{connection, input_group_call},
    tracked_rpc,
    transfers::{self, MediaDcAuth, MediaRpcKind},
};
use crate::{BroadcastIntent, DirtySlices, GroupCallRef, GroupCallStreamChannelView};

#[derive(Default)]
pub(super) struct Discovery {
    sequence: u64,
    request: Option<Request>,
    video: Vec<participant::FetchVideo>,
    // A successful media part earns the next recovery attempt.
    recovery: Option<Recovery>,
}

#[derive(Clone, Copy)]
enum Recovery {
    Rejoin(i64),
    Resync,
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
    connection::cancel_pending(c);
    c.group_call.broadcast = None;
    c.broadcast.recovery = None;
    c.broadcast.video.clear();
    c.broadcast.request = None;
    c.group_call.stream_channels_loading = false;
}

fn separate(room: &crate::ActiveGroupCall) -> bool {
    room.media_mode == Some(crate::GroupCallMediaMode::ParticipantStreams)
}

pub(super) fn route_changed(c: &mut TelegramClient) {
    c.broadcast.video.clear();
    c.broadcast.request = None;
    c.group_call.stream_channels_loading = false;
    if connection::joining(c) {
        // The join handler discovers channels once the whole update batch is applied.
        return;
    }
    let available =
        c.group_call.room.as_ref().is_some_and(|r| {
            r.stream_dc_id.is_some() && (r.has_broadcast_timeline() || separate(r))
        });
    if !available || !c.group_call.open {
        cancel(c);
    } else if c.group_call.broadcast.is_some() {
        resync(
            c,
            "The broadcast changed servers. Refresh the stream.".into(),
        );
    } else {
        load(c);
    }
}

pub(super) fn discover_joined(c: &mut TelegramClient, previous: Option<crate::GroupCallMediaMode>) {
    c.broadcast.video.clear();
    if previous.is_some()
        && c.group_call
            .room
            .as_ref()
            .is_some_and(|r| r.media_mode != previous)
        && c.group_call.broadcast.is_some()
    {
        reset_clock(c);
    }
    // Pre-join channel replies may carry a different clock or a denied route.
    c.broadcast.request = None;
    c.group_call.stream_channels_loading = false;
    c.group_call.error = None;
    let Some(room) = &mut c.group_call.room else {
        return;
    };
    if room.stream_dc_id.is_some() {
        load(c);
    } else {
        let (chat, call) = (room.chat, room.call_ref);
        super::group_calls::handle_load_room(c, chat, call);
    }
}

pub(super) fn refresh(c: &mut TelegramClient) {
    if c.group_call.broadcast.is_none()
        && c.group_call.open
        && !c.group_call.loading
        && !c.group_call.busy
        && let Some(room) = &c.group_call.room
        && room.has_broadcast_timeline()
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
    if !c.group_call.open
        || c.group_call.loading
        || c.group_call.stream_channels_loading
        || connection::joining(c)
    {
        return;
    }
    let Some(dc) = room.stream_dc_id else {
        c.group_call.error =
            Some("This room has no stream yet. Refresh the room to try again.".into());
        c.mark_dirty_slices(DirtySlices::CALL);
        return;
    };
    if separate(room) {
        if let Some(recovery) = c.broadcast.recovery
            && c.group_call.broadcast.is_some()
        {
            let Some(edge) = c.link.server_time_ms() else {
                cancel(c);
                c.group_call.error = Some("Reconnect to load the broadcast.".into());
                return;
            };
            resume(c, recovery, dc, edge);
        }
        return;
    }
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

fn playback_start(room: &crate::ActiveGroupCall, edge: i64) -> i64 {
    // Telegram's stream clock has one-second segments and a two-segment live buffer.
    let target = room
        .replay_timestamp_ms
        .unwrap_or_else(|| edge.saturating_sub(2 * segment::DURATION_MS));
    target.max(0) / segment::DURATION_MS * segment::DURATION_MS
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
    if !room.can_watch_broadcast()
        || c.group_call.busy
        || !c.group_call.open
        || c.group_call.loading
        || c.broadcast.request.is_some()
        || c.group_call.broadcast.is_some()
    {
        return;
    }
    let edge = if separate(room) {
        c.link.server_time_ms()
    } else {
        room.live_edge_ms()
    };
    let (Some(edge), Some(dc)) = (edge, room.stream_dc_id) else {
        c.group_call.error = Some("Reconnect to load the broadcast.".into());
        c.mark_dirty_slices(DirtySlices::CALL);
        return;
    };
    let at = playback_start(room, edge);
    super::messaging::interrupt_for_call(c);
    c.group_call.broadcast = Some(crate::BroadcastPlayback {
        generation: c.broadcast.sequence.wrapping_add(1),
        intent: BroadcastIntent::Play,
        quality: crate::BroadcastQuality::default(),
        source: crate::BroadcastSource::Auto,
        retry: None,
        current: None,
        next: None,
    });
    start(c, call, dc, Fetch::Media(at));
}

pub(super) fn set_intent(c: &mut TelegramClient, generation: u64, intent: BroadcastIntent) {
    let Some(state) = c
        .group_call
        .broadcast
        .as_mut()
        .filter(|p| p.generation == generation)
    else {
        return;
    };
    if state.intent == intent {
        return;
    }
    state.intent = intent;
    // Pin the paused segment to the replay clock, including across a media DC change.
    if intent == BroadcastIntent::Pause
        && let Some(part) = &state.current
        && let Some(room) = &mut c.group_call.room
        && room.has_broadcast_timeline()
    {
        room.replay_timestamp_ms = Some(part.at_ms);
    }
    if intent == BroadcastIntent::Play {
        super::messaging::interrupt_for_call(c);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(super) fn seek(c: &mut TelegramClient) {
    let Some(room) = c.group_call.room.as_ref() else {
        return;
    };
    let (Some(edge), Some(dc)) = (room.live_edge_ms(), room.stream_dc_id) else {
        return;
    };
    if c.group_call.broadcast.is_none() || !room.can_watch_broadcast() {
        return;
    }
    let call = room.call_ref;
    let replay = room.replay_timestamp_ms.map(|_| playback_start(room, edge));
    // Delayed media and retry events belong to the previous player.
    c.broadcast.request = None;
    c.group_call.stream_channels_loading = false;
    reset_clock(c);
    if let Some(at) = replay {
        c.broadcast.recovery = None;
        start(c, call, dc, Fetch::Media(at));
    } else {
        // A paused or rewound viewer knows only a lower bound on the live edge.
        // Refresh once on Go live, then follow the publisher's new clock.
        load(c);
    }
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
    participants_changed(c);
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
    if room.replay_timestamp_ms.is_some()
        || (state.intent == BroadcastIntent::Pause && room.has_broadcast_timeline())
    {
        room.replay_timestamp_ms = Some(part.at_ms);
    }
    if state.next.is_none()
        && state.retry.is_none()
        && c.broadcast.request.is_none()
        && c.broadcast.recovery.is_none()
    {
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
        Fetch::Media(at) => {
            let mixed = c.group_call.room.as_ref().is_some_and(separate);
            send(
                c,
                request.dc,
                request.id,
                &segment::request(
                    request.call,
                    at,
                    (!mixed).then_some((1, crate::BroadcastQuality::High)),
                ),
            );
        }
        Fetch::Channels => send(
            c,
            request.dc,
            request.id,
            &functions::phone::GetGroupCallStreamChannels {
                call: input_group_call(request.call),
            },
        ),
    }
}

fn send(c: &mut TelegramClient, dc: i16, id: u64, req: &impl crangram_tl::TlFunction) {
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
        Err(_) => fail(
            c,
            id,
            "Could not connect to the broadcast. Try again.".into(),
        ),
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
    if participant::discard(c, id) {
        return;
    }
    let Some(request) = c.broadcast.request.filter(|r| r.id == id) else {
        return;
    };
    let Fetch::Media(at_ms) = request.kind else {
        fail(c, id, super::format_rpc_error(error));
        return;
    };
    if finish(c, id).is_none() || c.group_call.broadcast.is_none() {
        return;
    }
    if error.message == "TIME_TOO_BIG" || error.flood_wait_secs().is_some() {
        if let Some(state) = &mut c.group_call.broadcast {
            state.retry = Some(crate::BroadcastRetry {
                request_id: id,
                at_ms,
            });
        }
    } else if matches!(
        error.message.as_str(),
        "GROUPCALL_JOIN_MISSING" | "GROUPCALL_FORBIDDEN"
    ) {
        if c.broadcast.recovery.is_some() {
            connection::failed(
                c,
                "This broadcast is unavailable. Join again to retry.".into(),
            );
        } else {
            c.broadcast.recovery = Some(Recovery::Rejoin(at_ms));
            connection::rejoin(c);
        }
    } else {
        resync(c, super::format_rpc_error(error));
    }
}

fn resync(c: &mut TelegramClient, reason: String) {
    if c.broadcast.recovery.is_some() {
        cancel(c);
        c.group_call.error = Some(reason);
        return;
    }
    if c.group_call.broadcast.is_some() {
        reset_clock(c);
        load(c);
    }
}

fn reset_clock(c: &mut TelegramClient) {
    c.broadcast.video.clear();
    if let Some(state) = &mut c.group_call.broadcast {
        state.current = None;
        state.next = None;
        state.retry = None;
        state.generation = c.broadcast.sequence.wrapping_add(1);
        c.broadcast.recovery = Some(Recovery::Resync);
    }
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
    if !participant::discard(c, id) && finish(c, id).is_some() {
        cancel(c);
        c.group_call.error = Some(reason);
    }
}

pub(super) fn receive(c: &mut TelegramClient, id: u64, body: &[u8]) {
    if participant::receive(c, id, body) {
        return;
    }
    let Some(kind) = finish(c, id) else { return };
    if let Fetch::Media(at) = kind {
        let part = match enums::upload::File::from_bytes(body) {
            Ok(enums::upload::File::File(file))
                if c.group_call.room.as_ref().is_some_and(separate) =>
            {
                segment::mixed(file.bytes, id, at)
            }
            Ok(enums::upload::File::File(file)) => segment::decode(&file.bytes, id, at, None),
            Ok(enums::upload::File::CdnRedirect(_)) => {
                resync(c, "The broadcast moved. Refresh the stream.".into());
                return;
            }
            Err(_) => None,
        };
        let Some(part) = part else {
            cancel(c);
            c.group_call.error =
                Some("Could not read this broadcast segment. Refresh the stream.".into());
            return;
        };
        let Some(state) = &mut c.group_call.broadcast else {
            return;
        };
        c.broadcast.recovery = None;
        let size = part.media.len() as u64;
        let usage = if part.channels.is_some() {
            crate::MediaUsageKind::AudioVoice
        } else {
            crate::MediaUsageKind::Videos
        };
        if state.current.is_none() {
            state.current = Some(part);
        } else {
            state.next = Some(part);
        }
        super::data_usage::record_bytes(c, usage, crate::TransferDirection::Received, size);
        buffer(c);
        participants_changed(c);
        return;
    }
    let Ok(resp) = types::phone::GroupCallStreamChannels::from_bytes(body) else {
        cancel(c);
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
    if let Some(recovery) = c.broadcast.recovery {
        let (Some(edge), Some(dc)) = (room.live_edge_ms(), room.stream_dc_id) else {
            cancel(c);
            c.group_call.error = Some("This broadcast no longer has a live stream.".into());
            return;
        };
        resume(c, recovery, dc, edge);
    }
}

fn resume(c: &mut TelegramClient, recovery: Recovery, dc: i16, edge: i64) {
    let Some(room) = &c.group_call.room else {
        return;
    };
    let at = match recovery {
        Recovery::Rejoin(at) => at,
        Recovery::Resync => playback_start(room, edge),
    };
    start(c, room.call_ref, dc, Fetch::Media(at));
}
