//! A standalone conference uses a separate signed membership chain.
//! Telegram's update offsets belong to a visit, never to a chat or a user.
mod messages;
mod updates;

use std::collections::BTreeSet;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};
use crangram_voip::{conference::Conference, tgcalls::GroupCallOffer};
use cranpose_services::{fill_random, monotonic_nanos};
pub(super) use messages::{incoming, react, refresh_reactions, send};
pub(super) use updates::{blocks, refresh};
use zeroize::Zeroize;

use super::{
    PendingRpc, TelegramClient, format_rpc_error,
    group_calls::{
        connection::{MediaOffer, offer_request},
        extract_input_group_call, input_group_call, set_error,
    },
    sync, tracked_rpc,
};
use crate::{
    ConferenceChat, ConferenceMessage, DirtySlices, GroupCallJoinMode, GroupCallKind, GroupCallRef,
};

pub(super) struct Visit {
    id: u64,
    call: GroupCallRef,
    mode: Mode,
    joining: Option<Joining>,
    active: Option<Active>,
    previous_tip: Option<[u8; 32]>,
    recovering: bool,
    interrupted_broadcast: Option<(i32, Vec<u8>)>,
}

impl Visit {
    pub(super) fn audio_keys(&mut self, id: u64) -> Option<&mut Conference> {
        if self.mode != Mode::Audio || self.id != id {
            return None;
        }
        Some(&mut self.active.as_mut()?.crypto)
    }
}

struct Joining {
    crypto: Conference,
    offer: GroupCallOffer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefreshStatus {
    Current,
    Delayed,
}

struct Active {
    crypto: Conference,
    offsets: [i32; 2],
    reading: Option<usize>,
    required_offsets: [i32; 2],
    refresh: [RefreshStatus; 2],
    delivered: BTreeSet<(i64, i64)>,
    retry: Option<(i32, Vec<u8>)>,
}

pub(crate) struct Request {
    id: u64,
    operation: Operation,
}

enum Operation {
    Latest,
    Join,
    Page { chain: usize, offset: i32 },
    Publish { height: i32, block: Vec<u8> },
    Send(ConferenceMessage, messages::Origin),
    Leave,
}

fn now() -> u64 {
    monotonic_nanos() / 1_000_000
}

fn entropy(bytes: &mut [u8]) -> bool {
    fill_random(bytes).is_ok()
}

fn request(
    c: &mut TelegramClient,
    id: u64,
    method: &impl crangram_tl::TlFunction,
    operation: Operation,
) -> Result<(), String> {
    tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        method,
        PendingRpc::Conference(Request { id, operation }),
    )
    .map(|_| ())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Text,
    Audio,
}

pub(super) fn join(c: &mut TelegramClient, mode: Mode) {
    if !c.group_call.open || c.group_call.busy || c.group_call.loading || c.conference.is_some() {
        return;
    }
    let Some(call) = c
        .group_call
        .room
        .as_ref()
        .filter(|room| room.kind == GroupCallKind::Conference && !room.joined)
        .map(|room| room.call_ref)
    else {
        return;
    };
    if !c.link.is_ready() || c.session.user_id.is_none() {
        set_error(c, "Reconnect before joining the encrypted chat");
        return;
    }
    c.group_call_seq = c.group_call_seq.wrapping_add(1);
    let id = c.group_call_seq;
    c.group_call.conference_draft_visit = Some(id);
    c.conference = Some(Visit {
        id,
        call,
        mode,
        joining: None,
        active: None,
        previous_tip: None,
        recovering: false,
        interrupted_broadcast: None,
    });
    latest(c, id, call);
}

fn latest(c: &mut TelegramClient, id: u64, call: GroupCallRef) {
    c.group_call.busy = true;
    c.group_call.error = None;
    c.group_call.status_message = Some("Checking conference membership…".into());
    let req = functions::phone::GetGroupCallChainBlocks {
        call: input_group_call(call),
        sub_chain_id: 0,
        offset: -1,
        limit: 1,
    };
    if let Err(reason) = request(c, id, &req, Operation::Latest) {
        abort(c, &reason);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

fn prepare(c: &mut TelegramClient, updates: &enums::Updates) -> Result<(), String> {
    let visit = c.conference.as_ref().ok_or("Conference closed")?;
    let (call, id) = (visit.call, visit.id);
    let last = updates::items(updates)
        .iter()
        .find_map(|update| match update {
            enums::Update::GroupCallChainBlocks(page)
                if page.sub_chain_id == 0 && extract_input_group_call(&page.call) == Some(call) =>
            {
                Some(page)
            }
            _ => None,
        })
        .ok_or("Telegram did not return conference membership")?;
    if last.next_offset < 0
        || last.blocks.len() > 1
        || (last.next_offset == 0) != last.blocks.is_empty()
    {
        return Err("Invalid conference checkpoint".into());
    }
    let tip = last.blocks.last().map(Vec::as_slice);
    let digest = crangram_crypto::sha256(tip.unwrap_or_default());
    if visit.previous_tip == Some(digest) {
        return Err("Membership changed. Reopen the conference and try again.".into());
    }
    let me = c.session.user_id.ok_or("Sign in to join")?;
    let (crypto, block) = Conference::propose(me, tip, entropy).map_err(|e| e.to_string())?;
    let media = if visit.mode == Mode::Audio && cranpose_services::camera_supported() {
        MediaOffer::WithCamera
    } else {
        MediaOffer::AudioOnly
    };
    let (offer, mut req) = offer_request(call, None, media)?;
    req.public_key = Some(crypto.public_key());
    req.block = Some(block);
    let sent = request(c, id, &req, Operation::Join);
    req.params.data.zeroize();
    sent?;
    if let Some(visit) = &mut c.conference {
        visit.previous_tip = Some(digest);
        visit.joining = Some(Joining { crypto, offer });
    }
    c.group_call.status_message = Some("Joining encrypted chat…".into());
    c.mark_dirty_slices(DirtySlices::CALL);
    Ok(())
}

fn joined(c: &mut TelegramClient, updates: &enums::Updates) -> Result<(), String> {
    let visit = c.conference.as_mut().ok_or("Conference closed")?;
    let joining = visit
        .joining
        .as_mut()
        .ok_or("Unexpected conference response")?;
    let (offsets, commit) = updates::confirm(&mut joining.crypto, visit.call, updates)?;
    let Joining { crypto, offer } = visit.joining.take().ok_or("Conference closed")?;
    let room = c
        .group_call
        .room
        .as_mut()
        .filter(|room| room.call_ref == visit.call)
        .ok_or("Conference closed")?;
    room.joined = true;
    room.self_muted = true;
    room.join_mode = GroupCallJoinMode::ListenerViewer;
    room.self_source = offer.source();
    let audio = visit.mode == Mode::Audio;
    room.media_mode = audio.then_some(crate::GroupCallMediaMode::WebRtc);
    let height = crypto.height().ok_or("Missing conference membership")?;
    let emojis = crypto.fingerprint();
    c.group_call.conference = Some(ConferenceChat {
        call_ref: visit.call,
        verification: crypto.verification_progress(),
        refresh_delayed: false,
        visit: visit.id,
        participants: crypto.participants(),
        emojis,
        messages: Default::default(),
        reactions: Default::default(),
        sending: false,
        sent: None,
    });
    visit.active = Some(Active {
        crypto,
        offsets,
        reading: None,
        required_offsets: offsets,
        refresh: [RefreshStatus::Current; 2],
        delivered: BTreeSet::new(),
        retry: None,
    });
    c.group_call.busy = false;
    c.group_call.status_message =
        (visit.recovering && audio).then(|| "Rejoined with microphone and camera off".to_owned());
    c.group_call.error = None;
    let interrupted = visit.interrupted_broadcast.take();
    let audio_visit = audio.then_some(visit.id);
    c.mark_dirty_slices(DirtySlices::CALL);
    updates::publish(c, height, commit)?;
    if let Some(id) = audio_visit {
        super::room_audio::start(c, id, offer, super::room_audio::answer::parse(updates));
    }
    // The interrupted broadcast remains bound to its original signed height.
    if let Some((old_height, block)) = interrupted {
        updates::publish(c, old_height, block)?;
    }
    messages::refresh_reactions(c);
    if !c.reaction_catalog_loading {
        super::reactions::load_account_catalog(c);
    }
    Ok(())
}

pub(super) fn response(c: &mut TelegramClient, req: Request, body: &[u8], now_ms: u64) {
    if c.conference.as_ref().is_none_or(|v| v.id != req.id) {
        return;
    }
    if let Operation::Send(message, origin) = req.operation {
        messages::confirmed(
            c,
            matches!(bool::from_bytes(body), Ok(true)).then_some(message),
            origin,
        );
        return;
    }
    let Ok(reply) = enums::Updates::from_bytes(body) else {
        abort(c, "Invalid conference reply");
        return;
    };
    let result = match req.operation {
        Operation::Latest => prepare(c, &reply),
        Operation::Join => joined(c, &reply),
        _ => Ok(()),
    };
    if let Err(reason) = result {
        abort(c, &reason);
        return;
    }
    // Joining messages are already authenticated above. Once joined the common
    // update path ignores their earlier offsets and delivers the rest in order.
    let page = if let Operation::Page { chain, offset } = req.operation {
        let status = updates::page_status(c, chain, offset, &reply);
        c.conference
            .as_mut()
            .and_then(|v| v.active.as_mut())
            .map(|active| {
                active.reading = Some(chain);
                (chain, offset, status)
            })
    } else {
        None
    };
    sync::process_updates(c, reply, now_ms);
    if let Some((chain, requested, status)) = page
        && let Some(active) = c
            .conference
            .as_mut()
            .filter(|v| v.id == req.id)
            .and_then(|v| v.active.as_mut())
    {
        active.reading = None;
        match status {
            updates::PageStatus::Complete
                if active.offsets[chain] == active.required_offsets[chain] =>
            {
                updates::record_refresh(c, chain, RefreshStatus::Current);
            }
            // A live update can advance the cursor while the page is in flight.
            updates::PageStatus::More if active.offsets[chain] > requested => {
                updates::fetch(c, chain);
            }
            _ => {}
        }
    }
}

// Telegram also reports lost membership on phone.editGroupCallParticipant.
// https://core.telegram.org/api/end-to-end/group-calls#handling-updates
pub(super) fn media_membership_lost(c: &mut TelegramClient, id: u64, error: &RpcErrorInfo) -> bool {
    if error.message != "GROUPCALL_FORBIDDEN"
        || !c.group_call.audio.is_some_and(|audio| audio.visit == id)
        || !c
            .conference
            .as_ref()
            .is_some_and(|v| v.id == id && v.mode == Mode::Audio && v.active.is_some())
    {
        return false;
    }
    recover(c, None);
    true
}

fn recover(c: &mut TelegramClient, interrupted: Option<(i32, Vec<u8>)>) {
    let Some(visit) = c.conference.as_ref() else {
        return;
    };
    if c.group_call
        .joined_conference()
        .is_none_or(|chat| chat.visit != visit.id || chat.call_ref != visit.call)
    {
        clear(c);
        return;
    }
    if visit.recovering {
        abort(
            c,
            "Telegram could not restore membership. Reopen the conference to try again.",
        );
        return;
    }
    // Drop the old media session first. Never replay a request to start capture.
    let mode = visit.mode;
    let draft = c.group_call.conference_draft_visit;
    clear(c);
    join(c, mode);
    if let Some(next) = &mut c.conference {
        // The draft stays in the UI. The replacement visit owns all receipts.
        c.group_call.conference_draft_visit = draft;
        next.recovering = true;
        next.interrupted_broadcast = interrupted;
        c.group_call.status_message = Some("Restoring conference membership…".into());
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(super) fn rejected(c: &mut TelegramClient, req: Request, error: &RpcErrorInfo) {
    let Some(visit) = c.conference.as_mut().filter(|v| v.id == req.id) else {
        return;
    };
    let (id, call) = (visit.id, visit.call);
    if matches!(req.operation, Operation::Join)
        && error.message.starts_with("CONF_WRITE_CHAIN_INVALID")
    {
        visit.joining = None;
        latest(c, id, call);
        return;
    }
    if error.message == "GROUPCALL_FORBIDDEN"
        && visit.active.is_some()
        && matches!(
            req.operation,
            Operation::Page { .. } | Operation::Publish { .. }
        )
    {
        let interrupted = match req.operation {
            Operation::Publish { height, block } => Some((height, block)),
            _ => None,
        };
        recover(c, interrupted);
        return;
    }
    match req.operation {
        Operation::Send(_, origin) => messages::confirmed(c, None, origin),
        Operation::Publish { height, block }
            if visit.active.as_ref().and_then(|a| a.crypto.height()) == Some(height)
                && error.code >= 500 =>
        {
            // Retry only transient server failures at the next scheduled refresh.
            updates::retry(c, height, block);
        }
        Operation::Publish { height, .. }
            if visit.active.as_ref().and_then(|a| a.crypto.height()) != Some(height) => {}
        Operation::Page { chain, .. } if error.code >= 500 => {
            updates::record_refresh(c, chain, RefreshStatus::Delayed)
        }
        _ => abort(c, &format_rpc_error(error)),
    }
}

pub(super) fn clear(c: &mut TelegramClient) {
    let Some(visit) = c.conference.take() else {
        return;
    };
    super::room_audio::stop(c);
    if let Some(room) = c
        .group_call
        .room
        .as_mut()
        .filter(|r| r.call_ref == visit.call)
    {
        room.joined = false;
        room.self_muted = true;
        room.media_mode = None;
    }
    c.pending_rpcs
        .retain(|_, rpc| !matches!(rpc,PendingRpc::Conference(r) if r.id==visit.id));
    c.group_call.conference = None;
    c.group_call.conference_draft_visit = None;
    c.group_call.status_message = None;
    c.group_call.busy = false;
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(super) fn leave(c: &mut TelegramClient) {
    let Some(visit) = c.conference.as_ref() else {
        return;
    };
    let call = visit.call;
    let source = visit
        .joining
        .as_ref()
        .map(|j| j.offer.source())
        .or_else(|| {
            c.group_call
                .room
                .as_ref()
                .filter(|room| room.joined && room.call_ref == call)
                .map(|room| room.self_source)
        });
    let id = visit.id;
    clear(c);
    if let Some(source) = source
        && c.link.is_ready()
    {
        let req = functions::phone::LeaveGroupCall {
            call: input_group_call(call),
            source,
        };
        if request(c, id, &req, Operation::Leave).is_err() {
            set_error(
                c,
                "Local keys cleared. Telegram did not confirm the leave request.",
            );
        }
    }
}

fn abort(c: &mut TelegramClient, reason: &str) {
    leave(c);
    set_error(c, reason);
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    if c.conference.is_some() {
        clear(c);
        set_error(
            c,
            "Connection lost. Rejoin to start a new encrypted session.",
        );
    }
}
