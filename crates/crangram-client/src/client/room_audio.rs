//! One event-driven audio transport per joined room.
pub(super) mod answer;
pub(super) mod camera;
mod microphone;
mod route;
pub(super) mod screen_share;
pub(super) mod sources;
mod video;
pub(super) mod viewer;
use std::time::Duration;

use coroflow::{Capacity, Receiver, Sender, channel};
use crangram_voip::{
    audio::FRAME_SAMPLES_20MS,
    conference::Conference,
    tgcalls::{GroupAnswer, GroupCallOffer, GroupPrivacy, GroupTransport, GroupVoice, Speaker},
};
use cranpose_services::monotonic_nanos;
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

/// Wake on room audio, network traffic or a transport deadline.
pub type GroupAudioWake = super::ClientWake;

pub(super) struct Session {
    visit: u64,
    call: GroupCallRef,
    source: i32,
    encrypted: bool,
    route: route::Route,
    presentation: screen_share::Publisher,
    wake: Sender<()>,
    events: Receiver<()>,
    transport: GroupTransport,
    voice: GroupVoice,
    camera: camera::Publisher,
    viewer: viewer::Viewer,
    sources: sources::Sources,
    device: CallAudioBridge,
    pending_unmute: bool,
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
                screen: screen_share::available(room).then_some(crate::GroupScreenShare::Off),
                can_watch,
                changing: false,
            });
            super::messaging::interrupt_for_call(c);
        }
        Err(reason) => c.group_call.error = Some(reason),
    }
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(super) fn stop(c: &mut TelegramClient) {
    screen_share::stop(c);
    c.room_audio = None;
    let watching = !c.group_call.conference_videos.is_empty();
    c.group_call.conference_videos.clear();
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
        screen_share::stop(c);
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
        if self
            .room_audio
            .as_ref()
            .is_none_or(|session| session.visit != visit)
        {
            return None;
        }
        screen_share::reconcile(self);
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
                    screen_share::update(self);
                    camera::update(self);
                    viewer::update(self);
                } else {
                    screen_share::stop(self);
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
        let (wake, events) = channel(Capacity::Conflated);
        let (route, transport) = route::Route::open(offer, answer, &wake)?;
        let voice = GroupVoice::new().map_err(|e| e.to_string())?;
        let mut device = CallAudioBridge::new();
        device.set_playback_demand(wake.clone());
        Ok(Self {
            visit,
            call: room.call_ref,
            source: room.self_source,
            encrypted: room.kind == GroupCallKind::Conference,
            route,
            presentation: screen_share::Publisher::default(),
            wake,
            events,
            transport,
            voice,
            camera: camera::Publisher::default(),
            viewer: viewer::Viewer::default(),
            device,
            sources: sources::Sources::default(),
            pending_unmute: false,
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
        while let Some((address, bytes)) = self.route.read()? {
            if let Some(packet) = self
                .transport
                .receive(address, bytes, now)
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
            if let Some(crypto) = keys.as_deref_mut() {
                self.viewer.advance(&mut self.transport, crypto, ms);
                self.camera.publish(&mut self.transport, crypto, ms);
            }
            if let Some(mode) = privacy(self.encrypted, keys) {
                self.presentation.advance(&self.wake, mode, now);
            }
        }
        self.route.flush(&mut self.transport)?;
        let now = monotonic_nanos();
        let gap = self
            .viewer
            .gap_deadline()
            .map(|at| Duration::from_nanos(at.saturating_mul(1_000_000).saturating_sub(now)));
        let wait = GroupAudioWake {
            events: self.events.clone(),
            deadline: self
                .transport
                .remaining(now)
                .into_iter()
                .chain(gap)
                .chain(self.presentation.remaining(now))
                .min(),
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
