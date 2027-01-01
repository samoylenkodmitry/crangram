//! A camera belongs to one verified conference visit. An acknowledgement
//! for a cancelled request can never open a camera on a later visit.
use coroflow::{Capacity, Receiver, Sender, channel};
use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use crangram_voip::{
    conference::Conference,
    tgcalls::{GroupTransport, H264_CLOCK_RATE},
};
use cranpose_services::{
    CameraFrame, CameraObserver, CameraState, camera_state, observe_camera_frames,
    observe_camera_state, start_camera, stop_camera,
};

use crate::{
    ConferenceCamera as State, DirtySlices,
    client::{
        PendingRpc, TelegramClient, conference, format_rpc_error,
        group_calls::input_group_call,
        random_i64, sync, tracked_rpc,
        voip::{CallVideoPipeline, format_camera_error},
    },
};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Request {
    visit: u64,
    id: i64,
    enabled: bool,
}

struct Capture {
    frames: Receiver<CameraFrame>,
    states: Receiver<CameraState>,
    _frames: CameraObserver,
    _states: CameraObserver,
    encoder: CallVideoPipeline,
    origin: Option<u32>,
    running: bool,
}

impl Capture {
    fn start(wake: &Sender<()>) -> Result<Self, String> {
        if camera_state().is_active() {
            return Err("The camera is already in use.".into());
        }
        start_camera().map_err(|e| format_camera_error(&e))?;
        let (tx, frames) = channel(Capacity::Conflated);
        let signal = wake.clone();
        let pictures = observe_camera_frames(move |frame| {
            if tx.try_send(frame).is_ok() {
                let _ = signal.try_send(());
            }
        });
        let (tx, states) = channel(Capacity::Conflated);
        let signal = wake.clone();
        let changes = observe_camera_state(move |state| {
            if tx.try_send(state).is_ok() {
                let _ = signal.try_send(());
            }
        });
        Ok(Self {
            frames,
            states,
            _frames: pictures,
            _states: changes,
            encoder: CallVideoPipeline::new(),
            origin: None,
            running: false,
        })
    }

    fn send(
        &mut self,
        transport: &mut GroupTransport,
        crypto: &mut Conference,
        now_ms: u64,
    ) -> Result<(), String> {
        if let Ok(state) = self.states.try_recv() {
            match state {
                CameraState::Running { .. } => self.running = true,
                CameraState::Starting => self.running = false,
                CameraState::Failed(error) => return Err(format_camera_error(&error)),
                _ => return Err("Camera access ended.".into()),
            }
        }
        if !self.running {
            return Ok(());
        }
        transport
            .recover_camera(now_ms)
            .map_err(|e| e.to_string())?;
        let Ok(frame) = self.frames.try_recv() else {
            return Ok(());
        };
        let (force, bitrate) = transport.camera_feedback();
        let keyframe = if force || self.origin.is_none() {
            cranpose_services::KeyframeRequest::Force
        } else {
            cranpose_services::KeyframeRequest::Auto
        };
        let origin = *self
            .origin
            .get_or_insert_with(|| (now_ms.wrapping_mul(u64::from(H264_CLOCK_RATE) / 1000)) as u32);
        let mut result = Ok(());
        self.encoder
            .encode_tx(&frame, now_ms, keyframe, bitrate, |bytes, stamp| {
                if result.is_ok() {
                    result = transport
                        .send_camera(crypto, bytes, origin.wrapping_add(stamp), now_ms)
                        .map_err(|_| {
                            "Camera publishing stopped. Check the conference connection.".to_owned()
                        });
                }
            });
        result
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        stop_camera();
    }
}

#[derive(Default)]
pub(super) struct Publisher {
    pending: Option<i64>,
    capture: Option<Capture>,
    error: Option<String>,
}

impl Publisher {
    pub(super) fn publish(
        &mut self,
        transport: &mut GroupTransport,
        crypto: &mut Conference,
        now_ms: u64,
    ) {
        if let Some(active) = &mut self.capture
            && let Err(error) = active.send(transport, crypto, now_ms)
        {
            self.error = Some(error);
        }
    }
}

fn permitted(c: &TelegramClient, visit: u64) -> bool {
    c.group_call.open
        && c.app_lock.visible()
        && c.group_call
            .audio
            .is_some_and(|s| s.visit == visit && s.ready)
        && c.group_call
            .conference
            .as_ref()
            .is_some_and(|v| v.visit == visit && v.emojis.is_some())
        && c.room_audio.as_ref().is_some_and(|s| {
            s.encrypted
                && s.visit == visit
                && s.transport.ready()
                && s.transport.camera_supported()
                && c.group_call.room.as_ref().is_some_and(|r| s.matches(r))
        })
}

fn state(c: &mut TelegramClient, value: State) {
    if let Some(audio) = &mut c.group_call.audio
        && audio.camera != Some(value)
    {
        audio.camera = Some(value);
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(in crate::client) fn stop(c: &mut TelegramClient) {
    if let Some(audio) = c.group_call.audio
        && matches!(audio.camera, Some(State::Starting | State::On))
    {
        change(c, audio.visit, crate::ConferenceCameraAction::Stop);
    }
}

pub(super) fn update(c: &mut TelegramClient) {
    let Some(session) = &mut c.room_audio else {
        return;
    };
    if let Some(reason) = session.camera.error.take() {
        stop(c);
        c.group_call.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::CALL);
    } else if session
        .camera
        .capture
        .as_ref()
        .is_some_and(|active| active.running)
    {
        state(c, State::On);
    }
}

pub(in crate::client) fn change(
    c: &mut TelegramClient,
    visit: u64,
    action: crate::ConferenceCameraAction,
) {
    let enabled = action == crate::ConferenceCameraAction::Share;
    let Some(current) = c
        .group_call
        .audio
        .filter(|s| s.visit == visit)
        .and_then(|s| s.camera)
    else {
        return;
    };
    if enabled {
        if current != State::Off || !permitted(c, visit) || c.group_call.busy {
            return;
        }
        if camera_state().is_active() {
            c.group_call.error = Some("The camera is already in use.".into());
            c.mark_dirty_slices(DirtySlices::CALL);
            return;
        }
    } else if !matches!(current, State::Starting | State::On) {
        return;
    }
    let Some(session) = c.room_audio.as_mut().filter(|s| s.visit == visit) else {
        return;
    };
    // Revoke locally before any network work, including a pending start.
    session.camera.capture = None;
    session.transport.stop_camera();
    let request = Request {
        visit,
        id: random_i64(),
        enabled,
    };
    session.camera.pending = Some(request.id);
    let edit = functions::phone::EditGroupCallParticipant {
        call: input_group_call(session.call),
        participant: enums::InputPeer::Self_(types::InputPeerSelf),
        muted: None,
        volume: None,
        raise_hand: None,
        video_stopped: Some(!enabled),
        video_paused: None,
        presentation_paused: None,
    };
    state(
        c,
        if enabled {
            State::Starting
        } else {
            State::Stopping
        },
    );
    if enabled {
        c.group_call.error = None;
    }
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &edit,
        PendingRpc::ConferenceCamera(request),
    ) {
        response(c, request, Err(reason));
    }
}

fn pending(c: &TelegramClient, request: Request) -> bool {
    c.room_audio
        .as_ref()
        .is_some_and(|s| s.visit == request.visit && s.camera.pending == Some(request.id))
}

pub(in crate::client) fn rejected(c: &mut TelegramClient, request: Request, error: &RpcErrorInfo) {
    if pending(c, request) && !conference::media_membership_lost(c, request.visit, error) {
        response(c, request, Err(format_rpc_error(error)));
    }
}

pub(in crate::client) fn response(
    c: &mut TelegramClient,
    request: Request,
    result: Result<(&[u8], u64), String>,
) {
    if !pending(c, request) {
        return;
    }
    let confirmed = result.and_then(|(body, now_ms)| {
        let updates = enums::Updates::from_bytes(body)
            .map_err(|_| "Telegram did not confirm the camera change.".to_owned())?;
        sync::process_updates(c, updates, now_ms);
        Ok(())
    });
    if !pending(c, request) {
        return;
    }
    let may_start = request.enabled && permitted(c, request.visit);
    let Some(session) = &mut c.room_audio else {
        return;
    };
    session.camera.pending = None;
    if let Err(reason) = confirmed {
        c.group_call.error = Some(reason);
        state(c, State::Off);
    } else if may_start {
        match Capture::start(&session.wake) {
            Ok(capture) => session.camera.capture = Some(capture),
            Err(reason) => {
                stop(c);
                c.group_call.error = Some(reason);
            }
        }
    } else if request.enabled {
        stop(c);
    } else {
        state(c, State::Off);
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}
