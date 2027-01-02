//! A join belongs to one visit. The host's RTMP setting does not select
//! the transport for any particular participant.

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use crangram_voip::tgcalls::GroupCallOffer;
use cranpose_services::{fill_random, unix_time_secs};
use serde_json::{Value, json};
use zeroize::{Zeroize, Zeroizing};

use super::{
    PendingRpc, TelegramClient, format_rpc_error, input_group_call, set_error, sync, tracked_rpc,
};
use crate::{
    DirtySlices, GroupCallJoinMode, GroupCallKind, GroupCallMediaMode, GroupCallRef,
    client::{broadcast, room_audio},
};

pub(in crate::client) struct Connection {
    pending: Option<u64>,
    call: GroupCallRef,
    mode: GroupCallJoinMode,
    invite: Option<String>,
    offer: Option<GroupCallOffer>,
}

pub(in crate::client) fn joining(c: &TelegramClient) -> bool {
    c.group_connection
        .as_ref()
        .is_some_and(|join| join.pending.is_some())
}

pub(in crate::client) fn cancel_pending(c: &mut TelegramClient) {
    if joining(c) {
        if let Some(room) = &mut c.group_call.room {
            room.joined = false;
            room.media_mode = None;
            room.self_muted = true;
        }
        c.group_connection = None;
        c.group_call.busy = false;
        c.group_call.status_message = None;
    }
}

pub(in crate::client) fn join(
    c: &mut TelegramClient,
    mode: GroupCallJoinMode,
    invite: Option<String>,
) {
    if c.group_call.busy || c.group_call.loading || !c.group_call.open {
        return;
    }
    let Some(room) = &c.group_call.room else {
        set_error(c, "Open a room before joining");
        return;
    };
    if room.kind == GroupCallKind::Conference {
        set_error(
            c,
            "Use Join encrypted chat to participate without your microphone or camera",
        );
        return;
    }
    if room.joined {
        return;
    }
    let call = room.call_ref;
    broadcast::cancel(c);
    if let Err(reason) = begin(c, call, mode, invite) {
        set_error(c, &reason);
    }
}

pub(in crate::client) fn rejoin(c: &mut TelegramClient) {
    let Some(room) = c.group_call.room.as_ref().filter(|r| r.joined) else {
        broadcast::cancel(c);
        return;
    };
    let call = room.call_ref;
    let mode = room.join_mode;
    if c.group_call.busy || c.group_call.loading {
        failed(
            c,
            "The broadcast connection expired. Join the room again.".into(),
        );
        return;
    }
    let invite = c
        .group_connection
        .take()
        .filter(|j| j.call == call)
        .and_then(|j| j.invite);
    // A lost viewer session must never unmute the microphone.
    if let Err(reason) = begin(c, call, mode, invite) {
        failed(c, reason);
    } else {
        c.group_call.status_message = Some("Reconnecting to broadcast…".into());
    }
}

pub(in crate::client) enum MediaOffer {
    AudioOnly,
    WithCamera,
}

pub(in crate::client) fn offer_request(
    call: GroupCallRef,
    invite: Option<String>,
    media: MediaOffer,
) -> Result<(GroupCallOffer, functions::phone::JoinGroupCall), String> {
    let (offer, params) = prepare_offer(media)?;
    let request = functions::phone::JoinGroupCall {
        muted: true,
        video_stopped: true,
        call: input_group_call(call),
        join_as: enums::InputPeer::Self_(types::InputPeerSelf),
        invite_hash: invite.filter(|h| !h.trim().is_empty()),
        public_key: None,
        block: None,
        params,
    };
    Ok((offer, request))
}

pub(in crate::client) fn prepare_offer(
    media: MediaOffer,
) -> Result<(GroupCallOffer, types::DataJson), String> {
    let mut entropy = Zeroizing::new([0; 32]);
    fill_random(&mut entropy[..]).map_err(|_| "Could not prepare a new call identity")?;
    let offer = GroupCallOffer::new(&entropy, unix_time_secs() as u64)
        .map_err(|_| "Could not prepare the call certificate")?;
    let mut params = json!({
        "ssrc": offer.source(),
        "ufrag": offer.ufrag(),
        "pwd": offer.password(),
        "fingerprints": [{
            "hash": "sha-256",
            "setup": "actpass",
            "fingerprint": offer.fingerprint(),
        }]
    });
    if matches!(media, MediaOffer::WithCamera)
        && let Some(sources) = offer.camera_sources()
    {
        params["ssrc-groups"] = json!([{"semantics":"FID","sources":sources}]);
    }
    let request = types::DataJson {
        data: params.to_string(),
    };
    if let Some(Value::String(password)) = params.get_mut("pwd") {
        password.zeroize();
    }
    Ok((offer, request))
}

fn begin(
    c: &mut TelegramClient,
    call: GroupCallRef,
    mode: GroupCallJoinMode,
    invite: Option<String>,
) -> Result<(), String> {
    if !c.link.is_ready() {
        return Err("Reconnect to join this room".into());
    }
    if c.group_call.watching_story.is_some()
        && !super::listener::can_join(c, mode, invite.as_deref())
    {
        return Err("Open an active live story and join as a viewer.".into());
    }
    let (offer, mut request) = offer_request(call, invite, MediaOffer::AudioOnly)?;
    let seq = c.group_call_seq.wrapping_add(1);
    let sent = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &request,
        PendingRpc::JoinGroupCall { seq },
    );
    request.params.data.zeroize();
    sent?;
    c.group_call_seq = seq;
    c.group_connection = Some(Connection {
        pending: Some(seq),
        call,
        mode,
        invite: request.invite_hash,
        offer: Some(offer),
    });
    c.group_call.busy = true;
    c.group_call.error = None;
    c.group_call.status_message = None;
    c.mark_dirty_slices(DirtySlices::CALL);
    Ok(())
}

fn take_pending(c: &mut TelegramClient, seq: u64) -> Option<Connection> {
    let mut join = c.group_connection.take_if(|j| j.pending == Some(seq))?;
    join.pending = None;
    c.group_call.busy = false;
    c.mark_dirty_slices(DirtySlices::CALL);
    (seq == c.group_call_seq
        && c.group_call.open
        && c.group_call
            .room
            .as_ref()
            .is_some_and(|r| r.call_ref == join.call))
    .then_some(join)
}

pub(in crate::client) fn rejected(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if take_pending(c, seq).is_some() {
        failed(c, format_rpc_error(error));
    }
}

pub(in crate::client) fn failed(c: &mut TelegramClient, reason: String) {
    broadcast::cancel(c);
    room_audio::stop(c);
    c.group_connection = None;
    if let Some(room) = &mut c.group_call.room {
        room.joined = false;
        room.media_mode = None;
        room.self_muted = true;
    }
    c.group_call.status_message = None;
    c.group_call.error = Some(reason);
    c.mark_dirty_slices(DirtySlices::CALL);
}

fn media_mode(updates: &enums::Updates) -> Result<Option<GroupCallMediaMode>, ()> {
    let Some(params) = room_audio::answer::parameters(updates) else {
        return Ok(None);
    };
    let Value::Object(obj) = serde_json::from_str(params).map_err(|_| ())? else {
        return Err(());
    };
    let flag = |name: &str| obj.get(name).map_or(Ok(false), |v| v.as_bool().ok_or(()));
    Ok(Some(match (flag("stream")?, flag("rtmp")?) {
        (true, true) => GroupCallMediaMode::Rtmp,
        (true, false) => GroupCallMediaMode::ParticipantStreams,
        (false, false) => GroupCallMediaMode::WebRtc,
        (false, true) => return Err(()),
    }))
}

pub(in crate::client) fn joined(c: &mut TelegramClient, seq: u64, body: &[u8], now_ms: u64) {
    if !c
        .group_connection
        .as_ref()
        .is_some_and(|j| j.pending == Some(seq))
    {
        return;
    }
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        failed(c, "Telegram returned an invalid call response.".into());
        return;
    };
    let mode = media_mode(&updates);
    let answer = room_audio::answer::parse(&updates);
    sync::process_updates(c, updates, now_ms);
    let Some(mut join) = take_pending(c, seq) else {
        return;
    };
    let Some(room) = c
        .group_call
        .room
        .as_mut()
        .filter(|r| r.call_ref == join.call)
    else {
        return;
    };
    let Ok(mode) = mode else {
        failed(
            c,
            "Telegram returned invalid call connection settings.".into(),
        );
        return;
    };
    if mode.is_none() && join.mode == GroupCallJoinMode::ListenerViewer {
        failed(
            c,
            "Telegram did not provide a viewer connection. Join again to retry.".into(),
        );
        return;
    }
    let Some(offer) = join.offer.take() else {
        return;
    };
    room.joined = true;
    room.join_mode = join.mode;
    room.self_source = offer.source();
    room.self_muted = true;
    let previous = room.media_mode;
    room.media_mode = mode;
    if mode != Some(GroupCallMediaMode::Rtmp) {
        room.stream_channels.clear();
        room.replay_timestamp_ms = None;
    }
    c.group_call.status_message = Some(match join.mode {
        GroupCallJoinMode::Speaker => "Joined room".into(),
        GroupCallJoinMode::ListenerViewer => "Joined as a viewer".into(),
    });
    c.group_connection = Some(join);
    if mode == Some(GroupCallMediaMode::WebRtc) {
        room_audio::start(c, seq, offer, answer);
    }
    if matches!(
        mode,
        Some(GroupCallMediaMode::Rtmp | GroupCallMediaMode::ParticipantStreams)
    ) {
        broadcast::discover_joined(c, previous);
    } else if mode.is_some() || c.group_call.broadcast.is_some() {
        broadcast::cancel(c);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}
