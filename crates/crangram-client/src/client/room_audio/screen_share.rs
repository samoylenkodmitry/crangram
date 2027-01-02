//! A screen is a second WebRTC publisher. Membership and consent may end
//! while Telegram is still answering the presentation request.
mod stream;

use std::time::Duration;

use coroflow::Sender;
use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};
use crangram_voip::tgcalls::{GroupCallOffer, GroupPrivacy};
use cranpose_services::{
    ScreenCaptureState, screen_capture_state, screen_capture_stream_supported,
};
use zeroize::Zeroize;

use crate::{
    ActiveGroupCall, DirtySlices, GroupCallMediaMode, GroupCallScreenShareAction as Action,
    GroupScreenShare as State,
    client::{
        PendingRpc, TelegramClient, conference, format_rpc_error,
        group_calls::{
            connection::{MediaOffer, prepare_offer},
            input_group_call,
        },
        random_i64, sync, tracked_rpc,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    visit: u64,
    id: i64,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Joining(Request, GroupCallOffer),
    Cancelled(Request),
    Live(Box<stream::Stream>),
    Leaving(Request),
}

#[derive(Default)]
pub(super) struct Publisher {
    phase: Phase,
    error: Option<String>,
}

impl Publisher {
    pub(super) fn remaining(&mut self, now: u64) -> Option<Duration> {
        match &mut self.phase {
            Phase::Live(stream) => stream.remaining(now),
            _ => None,
        }
    }

    pub(super) fn advance(&mut self, wake: &Sender<()>, mode: GroupPrivacy<'_>, now: u64) {
        if let Phase::Live(stream) = &mut self.phase
            && let Err(reason) = stream.advance(wake, mode, now)
        {
            self.error = Some(reason);
        }
    }

    fn matches(&self, request: Request) -> bool {
        matches!(self.phase,
            Phase::Joining(r, _) | Phase::Cancelled(r) | Phase::Leaving(r) if request == r)
    }
}

pub(super) fn available(room: &ActiveGroupCall) -> bool {
    can_present(room) && screen_capture_stream_supported()
}

fn can_present(room: &ActiveGroupCall) -> bool {
    room.joined
        && room.kind != crate::GroupCallKind::LiveStory
        && !room.rtmp_stream
        && room.media_mode == Some(GroupCallMediaMode::WebRtc)
}

fn permitted(c: &TelegramClient, visit: u64) -> bool {
    c.app_lock.visible()
        && c.group_call.open
        && c.active_call.is_none()
        && !cranpose_services::is_screen_capture_protected()
        && c.group_call
            .audio
            .is_some_and(|audio| audio.visit == visit && audio.ready && audio.screen.is_some())
        && c.room_audio.as_ref().is_some_and(|session| {
            session.visit == visit
                && session.transport.ready()
                && c.group_call
                    .room
                    .as_ref()
                    .is_some_and(|room| session.matches(room) && can_present(room))
                && (!session.encrypted
                    || c.group_call
                        .joined_conference()
                        .is_some_and(|chat| chat.visit == visit && chat.emojis.is_some()))
        })
}

fn refresh(c: &mut TelegramClient) {
    let (Some(session), Some(audio)) = (&c.room_audio, &mut c.group_call.audio) else {
        return;
    };
    let next = match &session.presentation.phase {
        Phase::Idle => c
            .group_call
            .room
            .as_ref()
            .is_some_and(available)
            .then_some(State::Off),
        Phase::Joining(_, _) => Some(State::Starting),
        Phase::Live(stream) => Some(if stream.sent {
            State::Sharing
        } else {
            State::Starting
        }),
        Phase::Cancelled(_) | Phase::Leaving(_) => Some(State::Stopping),
    };
    if audio.screen != next {
        audio.screen = next;
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

fn report(c: &mut TelegramClient, reason: String) {
    c.group_call.error = Some(reason);
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(in crate::client) fn change(c: &mut TelegramClient, visit: u64, action: Action) {
    let Some(session) = c
        .room_audio
        .as_ref()
        .filter(|session| session.visit == visit)
    else {
        return;
    };
    if action == Action::Stop {
        stop(c);
        return;
    }
    if !matches!(session.presentation.phase, Phase::Idle) || c.group_call.busy {
        return;
    }
    if !permitted(c, visit) || screen_capture_state() != ScreenCaptureState::Idle {
        report(
            c,
            "Screen sharing is unavailable. Check the room connection and capture permissions."
                .into(),
        );
        return;
    }
    let call = session.call;
    let sent = prepare_offer(MediaOffer::WithCamera).and_then(|(offer, params)| {
        let request = Request {
            visit,
            id: random_i64(),
        };
        let mut rpc = functions::phone::JoinGroupCallPresentation {
            call: input_group_call(call),
            params,
        };
        let result = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &rpc,
            PendingRpc::RoomPresentation(request),
        );
        rpc.params.data.zeroize();
        result.map(|_| Phase::Joining(request, offer))
    });
    match sent {
        Ok(phase) => {
            if let Some(session) = &mut c.room_audio {
                session.presentation.phase = phase;
            }
            c.group_call.error = None;
            refresh(c);
        }
        Err(error) => report(c, error),
    }
}

fn leave(c: &mut TelegramClient) {
    let Some(session) = &mut c.room_audio else {
        return;
    };
    // Destroy the observer, platform capture and queued video before the RPC.
    session.presentation.phase = Phase::Idle;
    let request = Request {
        visit: session.visit,
        id: random_i64(),
    };
    let rpc = functions::phone::LeaveGroupCallPresentation {
        call: input_group_call(session.call),
    };
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &rpc,
        PendingRpc::RoomPresentation(request),
    ) {
        Ok(_) => session.presentation.phase = Phase::Leaving(request),
        Err(reason) => report(c, reason),
    }
    refresh(c);
}

pub(in crate::client) fn stop(c: &mut TelegramClient) {
    let Some(session) = &mut c.room_audio else {
        return;
    };
    match session.presentation.phase {
        Phase::Joining(request, _) => {
            // Wait for the join reply so the server cannot apply Leave before Join.
            session.presentation.phase = Phase::Cancelled(request);
            refresh(c);
        }
        Phase::Live(_) => leave(c),
        _ => {}
    }
}

pub(in crate::client) fn room_changed(c: &mut TelegramClient) {
    reconcile(c);
    refresh(c);
}

pub(super) fn reconcile(c: &mut TelegramClient) {
    if let Some(session) = &c.room_audio
        && matches!(
            session.presentation.phase,
            Phase::Joining(..) | Phase::Live(_)
        )
        && !permitted(c, session.visit)
    {
        stop(c);
    }
}

pub(super) fn update(c: &mut TelegramClient) {
    let Some(session) = &mut c.room_audio else {
        return;
    };
    if let Some(reason) = session.presentation.error.take() {
        stop(c);
        report(c, reason);
    } else if matches!(&session.presentation.phase, Phase::Live(_)) {
        refresh(c);
    }
}

pub(in crate::client) fn ended(c: &mut TelegramClient, reason: Option<String>) {
    if screen_capture_state() == ScreenCaptureState::Idle
        && c.room_audio.as_ref().is_some_and(|session|
            matches!(&session.presentation.phase, Phase::Live(stream) if stream.capturing()))
    {
        stop(c);
        if let Some(reason) = reason {
            report(c, reason);
        }
    }
}

fn pending(c: &TelegramClient, request: Request) -> bool {
    c.room_audio
        .as_ref()
        .is_some_and(|s| s.visit == request.visit && s.presentation.matches(request))
}

pub(in crate::client) fn rejected(c: &mut TelegramClient, request: Request, error: &RpcErrorInfo) {
    if !pending(c, request) || conference::media_membership_lost(c, request.visit, error) {
        return;
    }
    if let Some(session) = &mut c.room_audio {
        let cancelled = matches!(session.presentation.phase, Phase::Cancelled(_));
        session.presentation.phase = Phase::Idle;
        if !cancelled {
            report(c, format_rpc_error(error));
        }
        refresh(c);
    }
}

pub(in crate::client) fn response(
    c: &mut TelegramClient,
    request: Request,
    body: &[u8],
    now_ms: u64,
) {
    if !pending(c, request) {
        return;
    }
    let updates = enums::Updates::from_bytes(body).ok();
    let answer = updates.as_ref().and_then(super::answer::presentation);
    if let Some(updates) = updates {
        sync::process_updates(c, updates, now_ms);
    }
    if !pending(c, request) {
        return;
    }
    let allowed = permitted(c, request.visit);
    let Some(session) = &mut c.room_audio else {
        return;
    };
    match std::mem::take(&mut session.presentation.phase) {
        Phase::Leaving(_) => refresh(c),
        Phase::Joining(_, offer) if allowed => {
            let opened = answer
                .ok_or_else(|| "Telegram did not provide a screen connection.".to_owned())
                .and_then(|answer| stream::Stream::open(offer, answer, &session.wake));
            match opened {
                Ok(stream) => {
                    session.presentation.phase = Phase::Live(Box::new(stream));
                    let _ = session.wake.try_send(());
                }
                Err(reason) => {
                    leave(c);
                    report(c, reason);
                }
            }
        }
        Phase::Cancelled(_) | Phase::Joining(..) => leave(c),
        _ => {}
    }
}
