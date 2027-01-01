//! One event-driven audio transport per joined room.
pub(super) mod answer;
pub(super) mod camera;
mod microphone;
pub(super) mod sources;
pub(super) mod viewer;
use std::time::Duration;

use coroflow::{Capacity, Receiver, Sender, channel, delay, select};
use crangram_voip::{
    audio::FRAME_SAMPLES_20MS,
    conference::Conference,
    tgcalls::{GroupAnswer, GroupCallOffer, GroupPrivacy, GroupTransport, GroupVoice, Speaker},
};
use cranpose_services::{SocketError, UdpSocketHandle, monotonic_nanos, sockets};
pub(super) use microphone::{change as microphone, confirmed, mute, rejected};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Request {
    pub(super) visit: u64,
    pub(super) enabled: bool,
}

use super::TelegramClient;
use crate::{
    ActiveGroupCall, ChatId, DirtySlices, GroupAudioState, GroupCallKind, GroupCallRef,
    audio_bridge::CallAudioBridge,
};

/// A cancellable wait that owns neither the client nor its socket.
pub struct GroupAudioWake {
    events: Receiver<()>,
    deadline: Option<Duration>,
}

impl GroupAudioWake {
    /// Suspends until socket readiness, audio demand, a state change or a transport deadline.
    pub async fn wait(self) {
        if let Some(duration) = self.deadline {
            let _ = select(self.events.recv(), delay(duration)).await;
        } else {
            let _ = self.events.recv().await;
        }
    }
}

pub(super) struct Session {
    visit: u64,
    call: GroupCallRef,
    source: i32,
    encrypted: bool,
    socket: UdpSocketHandle,
    wake: Sender<()>,
    events: Receiver<()>,
    transport: GroupTransport,
    voice: GroupVoice,
    camera: camera::Publisher,
    viewer: viewer::Viewer,
    sources: sources::Sources,
    device: CallAudioBridge,
    pending_unmute: bool,
    buffer: Vec<u8>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.wake.close();
        self.device.stop_capture();
        self.device.stop_playback();
    }
}

pub(super) fn start(
    c: &mut TelegramClient,
    visit: u64,
    offer: GroupCallOffer,
    answer: Option<GroupAnswer>,
) {
    stop(c);
    let Some(room) = c
        .group_call
        .room
        .as_ref()
        .filter(|r| r.joined && r.self_source == offer.source())
    else {
        return;
    };
    let session = answer
        .ok_or("Telegram did not supply a UDP audio connection".to_owned())
        .and_then(|answer| Session::new(room, visit, offer, answer));
    match session {
        Ok(session) => {
            let camera = (session.encrypted
                && session.transport.camera_supported()
                && cranpose_services::camera_supported())
            .then_some(crate::ConferenceCamera::Off);
            let can_watch = session.encrypted && session.transport.can_receive_video();
            c.room_audio = Some(session);
            c.group_call.audio = Some(GroupAudioState {
                visit,
                ready: false,
                microphone: false,
                camera,
                can_watch,
                changing: false,
            });
        }
        Err(reason) => c.group_call.error = Some(reason),
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(super) fn stop(c: &mut TelegramClient) {
    c.room_audio = None;
    let watching = c.group_call.conference_video.take().is_some();
    if c.group_call.audio.take().is_some() || watching {
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(super) fn membership_changed(c: &mut TelegramClient) {
    if c.group_call
        .conference
        .as_ref()
        .is_some_and(|chat| chat.emojis.is_none())
    {
        mute(c);
        camera::stop(c);
        viewer::stop(c);
        if let Some(audio) = &mut c.group_call.audio {
            audio.ready = false;
        }
        if let Some(session) = &mut c.room_audio {
            session.device.stop_playback();
            session.voice.clear_playback();
        }
    }
    if let Some(session) = &c.room_audio {
        let _ = session.wake.try_send(());
    }
}

impl TelegramClient {
    /// Advances one room after a signal. A stale visit cannot drive a new connection.
    /// The returned wait is independent of all client borrows.
    pub fn drive_group_audio(&mut self, visit: u64) -> Option<GroupAudioWake> {
        let next = self.advance_group_audio(visit);
        self.refresh_snapshot();
        next
    }

    fn advance_group_audio(&mut self, visit: u64) -> Option<GroupAudioWake> {
        if !self.app_lock.visible() || !self.group_call.open {
            camera::stop(self);
        }
        viewer::reconcile(self);
        let session = self
            .room_audio
            .as_mut()
            .filter(|session| session.visit == visit)?;
        let Some(room) = self
            .group_call
            .room
            .as_ref()
            .filter(|room| session.matches(room))
        else {
            stop(self);
            return None;
        };
        let confirmed = self
            .group_call
            .conference
            .as_ref()
            .is_some_and(|chat| chat.visit == visit && chat.emojis.is_some());
        let crypto = self
            .conference
            .as_mut()
            .filter(|_| confirmed)
            .and_then(|conference| conference.audio_keys(visit));
        match session.drive(room, crypto) {
            Ok((ready, wait)) => {
                if ready {
                    camera::update(self);
                    viewer::update(self);
                } else {
                    camera::stop(self);
                    viewer::stop(self);
                }
                if let Some(state) = &mut self.group_call.audio
                    && state.ready != ready
                {
                    state.ready = ready;
                    self.mark_dirty_slices(DirtySlices::CALL);
                }
                sources::request(self);
                Some(wait)
            }
            Err(error) => {
                stop(self);
                self.group_call.error = Some(format!("Room audio stopped. {error}"));
                self.mark_dirty_slices(DirtySlices::CALL);
                None
            }
        }
    }
}

impl Session {
    fn new(
        room: &ActiveGroupCall,
        visit: u64,
        offer: GroupCallOffer,
        answer: GroupAnswer,
    ) -> Result<Self, String> {
        let provider = sockets();
        let mut socket = answer
            .candidates
            .iter()
            .find_map(|candidate| provider.bind_routed_udp(candidate.address).ok())
            .ok_or("This network or device has no route to the room audio server")?;
        let local = socket.local_addr().ok_or("No local audio address")?;
        let (wake, events) = channel(Capacity::Conflated);
        let incoming = wake.clone();
        socket
            .on_readable(move |result| {
                if result.is_err() {
                    incoming.close();
                } else {
                    let _ = incoming.try_send(());
                }
            })
            .map_err(|e| e.to_string())?;
        let transport = GroupTransport::new(offer, answer, local, monotonic_nanos())
            .map_err(|e| e.to_string())?;
        let voice = GroupVoice::new().map_err(|e| e.to_string())?;
        let mut device = CallAudioBridge::new();
        device.set_playback_demand(wake.clone());
        Ok(Self {
            visit,
            call: room.call_ref,
            source: room.self_source,
            encrypted: room.kind == GroupCallKind::Conference,
            socket,
            wake,
            events,
            transport,
            voice,
            camera: camera::Publisher::default(),
            viewer: viewer::Viewer::default(),
            device,
            sources: sources::Sources::default(),
            pending_unmute: false,
            buffer: vec![0; u16::MAX as usize],
        })
    }

    fn matches(&self, room: &ActiveGroupCall) -> bool {
        room.joined
            && room.call_ref == self.call
            && room.self_source == self.source
            && self.encrypted == (room.kind == GroupCallKind::Conference)
    }

    fn drive(
        &mut self,
        room: &ActiveGroupCall,
        mut keys: Option<&mut Conference>,
    ) -> Result<(bool, GroupAudioWake), String> {
        if self.wake.is_closed() {
            return Err("The audio socket closed".into());
        }
        let now = monotonic_nanos();
        let ms = now / 1_000_000;
        self.transport.advance(now).map_err(|e| e.to_string())?;
        loop {
            let (size, address) = match self.socket.try_recv_from(&mut self.buffer) {
                Ok(packet) => packet,
                Err(SocketError::WouldBlock) => break,
                Err(error) => return Err(error.to_string()),
            };
            if let Some(packet) = self
                .transport
                .receive(address, &self.buffer[..size], now)
                .map_err(|e| e.to_string())?
                && let Some(privacy) = privacy(self.encrypted, keys.as_deref_mut())
            {
                if packet.payload_type != crangram_voip::tgcalls::OPUS_PAYLOAD_TYPE {
                    if let GroupPrivacy::Conference(crypto) = privacy {
                        self.viewer.receive(crypto, packet, ms);
                    }
                    continue;
                }
                let source = packet.ssrc.cast_signed();
                let Some(speaker) = speaker(room, source) else {
                    self.sources.missing(room, source);
                    continue;
                };
                self.voice
                    .receive(privacy, speaker, packet, ms)
                    .map_err(|e| e.to_string())?;
            }
        }
        let ready = self.transport.ready() && (!self.encrypted || keys.is_some());
        if ready {
            self.render(room, keys.as_deref_mut(), ms)?;
            if let Some(crypto) = keys {
                self.viewer.advance(&mut self.transport, crypto, ms);
                self.camera.publish(&mut self.transport, crypto, ms);
            }
        }
        for (remote, packet) in self.transport.outgoing() {
            match self.socket.try_send_to(&packet, remote) {
                Ok(_) | Err(SocketError::WouldBlock) => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        let now = monotonic_nanos();
        let gap = self
            .viewer
            .gap_deadline()
            .map(|at| Duration::from_nanos(at.saturating_mul(1_000_000).saturating_sub(now)));
        let wait = GroupAudioWake {
            events: self.events.clone(),
            deadline: self.transport.remaining(now).into_iter().chain(gap).min(),
        };
        Ok((ready, wait))
    }

    fn render(
        &mut self,
        room: &ActiveGroupCall,
        mut keys: Option<&mut Conference>,
        ms: u64,
    ) -> Result<(), String> {
        if !self.device.is_playing() {
            self.device.start_playback().map_err(|e| e.to_string())?;
        }
        let mut frame = [0.0; FRAME_SAMPLES_20MS];
        // Retain one full frame while the renderer consumes the previous frame.
        let deficit = (2 * FRAME_SAMPLES_20MS).saturating_sub(self.device.playback_queued());
        for _ in 0..deficit.div_ceil(FRAME_SAMPLES_20MS) {
            self.voice
                .playback(&mut frame, |source| speaker(room, source));
            self.device.push_playback(&frame);
        }
        while !room.self_muted
            && self.device.is_capturing()
            && self.device.pop_capture_frame_20ms(&mut frame)
        {
            let Some(privacy) = privacy(self.encrypted, keys.as_deref_mut()) else {
                break;
            };
            self.voice
                .capture(&mut self.transport, privacy, &mut frame, ms)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn privacy(encrypted: bool, keys: Option<&mut Conference>) -> Option<GroupPrivacy<'_>> {
    if encrypted {
        keys.map(GroupPrivacy::Conference)
    } else {
        Some(GroupPrivacy::Room)
    }
}

fn speaker(room: &ActiveGroupCall, source: i32) -> Option<Speaker> {
    let participant = room
        .participants
        .iter()
        .find(|p| p.source == source && !p.is_self && !p.muted_by_you)?;
    let user = match participant.peer {
        ChatId::User(user) => Some(user),
        _ => None,
    };
    Some(Speaker {
        user,
        volume: participant.volume_percent,
    })
}
