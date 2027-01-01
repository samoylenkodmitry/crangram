//! A remote subscription belongs to one visit, participant, endpoint and lookup.
use std::collections::BTreeMap;

use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};
use crangram_voip::{
    conference::Conference,
    tgcalls::{GroupTransport, GroupVideoReceiver, GroupVideoSource, RtpPacket, VideoAccessUnit},
};
use cranpose_services::{fill_random, monotonic_nanos};
use serde_json::json;
use zeroize::Zeroizing;

use super::Session;
use crate::{
    ActiveGroupCall, ChatId, ConferenceSource, ConferenceVideo, DirtySlices,
    client::{
        PendingRpc, TelegramClient,
        group_calls::input_group_call,
        random_i64, tracked_rpc,
        voip::{CallVideoPipeline, decoder_codec},
    },
    model::RemoteVideoStream,
    updates::peer_to_chat_id,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    visit: u64,
    id: i64,
}

struct Target {
    request: Request,
    source: ConferenceSource,
    user: i64,
    audio_ssrc: i32,
    endpoint: String,
}

impl Target {
    fn select(room: &ActiveGroupCall, visit: u64, source: ConferenceSource) -> Option<Self> {
        let (user, audio_ssrc, endpoint) = lookup(room, source)?;
        Some(Self {
            request: Request {
                visit,
                id: random_i64(),
            },
            source,
            user,
            audio_ssrc,
            endpoint: endpoint.to_owned(),
        })
    }

    fn current(&self, room: &ActiveGroupCall) -> bool {
        lookup(room, self.source) == Some((self.user, self.audio_ssrc, self.endpoint.as_str()))
    }

    fn layers(&self, page: &types::phone::GroupParticipants) -> Option<Vec<GroupVideoSource>> {
        let participant = page.participants.iter().find(|p| {
            !p.left
                && !p.self_
                && p.source == self.audio_ssrc
                && peer_to_chat_id(&p.peer) == ChatId::User(self.user)
        })?;
        let video = match self.source {
            ConferenceSource::Camera(_) => participant.video.as_ref()?,
            ConferenceSource::Screen(_) => participant.presentation.as_ref()?,
        };
        if video.paused || video.endpoint != self.endpoint {
            return None;
        }
        let mut layers = BTreeMap::new();
        for group in &video.source_groups {
            match (group.semantics.as_str(), group.sources.as_slice()) {
                ("FID", [primary, repair]) => {
                    let old = layers.insert(primary.cast_unsigned(), Some(repair.cast_unsigned()));
                    if old.flatten().is_some() {
                        return None;
                    }
                }
                ("SIM", sources) => {
                    for id in sources {
                        layers.entry(id.cast_unsigned()).or_insert(None);
                    }
                }
                ("FID", _) => return None,
                _ => {}
            }
        }
        Some(
            layers
                .into_iter()
                .map(|(primary, repair)| GroupVideoSource { primary, repair })
                .collect(),
        )
    }
}

fn lookup(room: &ActiveGroupCall, source: ConferenceSource) -> Option<(i64, i32, &str)> {
    let (ConferenceSource::Camera(peer) | ConferenceSource::Screen(peer)) = source;
    let ChatId::User(user) = peer else {
        return None;
    };
    let p = room
        .participants
        .iter()
        .find(|p| !p.is_self && p.peer == peer)?;
    let endpoint = match source {
        ConferenceSource::Camera(_) => p.camera_endpoint.as_deref()?,
        ConferenceSource::Screen(_) => p.presentation_endpoint.as_deref()?,
    };
    (user > 0 && !endpoint.is_empty()).then_some((user, p.source, endpoint))
}

// tgcalls GroupInstanceCustomImpl uses the thumbnail and full video heights
// for a selected endpoint. Zero default height keeps other feeds unsubscribed.
fn constraints(endpoint: Option<&str>) -> String {
    const THUMBNAIL_HEIGHT: u32 = 180;
    const FULL_HEIGHT: u32 = 720;
    let mut message = json!({
        "colibriClass": "ReceiverVideoConstraints",
        "defaultConstraints": { "maxHeight": 0 },
        "onStageEndpoints": endpoint.into_iter().collect::<Vec<_>>(),
        "constraints": {}
    });
    if let Some(id) = endpoint {
        message["constraints"][id] =
            json!({ "minHeight": THUMBNAIL_HEIGHT, "maxHeight": FULL_HEIGHT });
    }
    message.to_string()
}

struct Incoming {
    receiver: GroupVideoReceiver,
    decoder: CallVideoPipeline,
    submitted: bool,
}

#[derive(Default)]
pub(super) struct Viewer {
    target: Option<Target>,
    incoming: Option<Incoming>,
    feedback_failed: bool,
}

fn deliver<'a>(
    decoder: &'a mut CallVideoPipeline,
    submitted: &'a mut bool,
) -> impl FnMut(&VideoAccessUnit) -> bool + 'a {
    move |unit| {
        let (reopened, accepted) = decoder.decode_rx(unit);
        *submitted = accepted || (!reopened && *submitted);
        accepted
    }
}

impl Viewer {
    pub(super) fn gap_deadline(&self) -> Option<u64> {
        self.incoming.as_ref()?.receiver.gap_deadline()
    }

    pub(super) fn receive(&mut self, crypto: &mut Conference, packet: RtpPacket<'_>, ms: u64) {
        if let Some(video) = &mut self.incoming {
            video.receiver.receive(
                crypto,
                packet,
                ms,
                deliver(&mut video.decoder, &mut video.submitted),
            );
        }
    }

    pub(super) fn advance(
        &mut self,
        transport: &mut GroupTransport,
        crypto: &mut Conference,
        ms: u64,
    ) {
        if let Some(video) = &mut self.incoming {
            video.receiver.advance(
                crypto,
                ms,
                deliver(&mut video.decoder, &mut video.submitted),
            );
            self.feedback_failed |= transport.video_feedback(&mut video.receiver, ms).is_err();
        }
    }
}

fn current_room(c: &TelegramClient, visit: u64) -> Option<&ActiveGroupCall> {
    let audio = c.group_call.audio?;
    let conference = c.group_call.conference.as_ref()?;
    let session = c.room_audio.as_ref()?;
    if !c.group_call.open
        || !c.app_lock.visible()
        || !audio.ready
        || !audio.can_watch
        || session.visit != visit
        || audio.visit != visit
        || conference.visit != visit
        || conference.emojis.is_none()
    {
        return None;
    }
    c.group_call
        .room
        .as_ref()
        .filter(|room| session.matches(room))
}

pub(in crate::client) fn change(
    c: &mut TelegramClient,
    visit: u64,
    source: Option<ConferenceSource>,
) {
    if !c
        .room_audio
        .as_ref()
        .is_some_and(|session| session.visit == visit)
    {
        return;
    }
    let Some(source) = source else {
        stop(c);
        return;
    };
    let Some(room) = current_room(c, visit) else {
        return;
    };
    let Some(target) = Target::select(room, visit, source) else {
        return;
    };
    let lookup = functions::phone::GetGroupParticipants {
        call: input_group_call(room.call_ref),
        ids: Vec::new(),
        sources: vec![target.audio_ssrc],
        offset: String::new(),
        limit: 1,
    };
    stop(c);
    let pending = PendingRpc::ConferenceVideo(target.request);
    if tracked_rpc(&mut c.link, &mut c.pending_rpcs, &lookup, pending).is_err() {
        unavailable(c, "Could not request this video.");
        return;
    }
    if let Some(session) = &mut c.room_audio {
        session.viewer.target = Some(target);
        c.group_call.conference_video = Some(ConferenceVideo {
            source,
            stream: None,
        });
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(in crate::client) fn reconcile(c: &mut TelegramClient) {
    let Some(target) = c.room_audio.as_ref().and_then(|s| s.viewer.target.as_ref()) else {
        return;
    };
    if !current_room(c, target.request.visit).is_some_and(|room| target.current(room)) {
        stop(c);
    }
}

pub(in crate::client) fn stop(c: &mut TelegramClient) {
    if let Some(session) = &mut c.room_audio {
        let viewer = std::mem::take(&mut session.viewer);
        if viewer.incoming.is_some() {
            let _ = session
                .transport
                .video_constraints(constraints(None), None, monotonic_nanos());
            let _ = session.wake.try_send(());
        }
    }
    if c.group_call.conference_video.take().is_some() {
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

fn unavailable(c: &mut TelegramClient, reason: &'static str) {
    stop(c);
    c.group_call.error = Some(reason.into());
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(in crate::client) fn response(c: &mut TelegramClient, request: Request, body: Option<&[u8]>) {
    reconcile(c);
    let Some(session) = &mut c.room_audio else {
        return;
    };
    if session.viewer.incoming.is_some()
        || !session
            .viewer
            .target
            .as_ref()
            .is_some_and(|target| target.request == request)
    {
        return;
    }
    let page = body
        .and_then(|bytes| types::phone::GroupParticipants::from_bytes(bytes).ok())
        .filter(|page| {
            c.group_call
                .room
                .as_ref()
                .is_some_and(|room| page.version >= room.version)
        });
    if let Err(reason) = subscribe(session, page.as_ref()) {
        unavailable(c, reason);
    }
}

fn subscribe(
    session: &mut Session,
    page: Option<&types::phone::GroupParticipants>,
) -> Result<(), &'static str> {
    let Some(target) = &session.viewer.target else {
        return Ok(());
    };
    let receiver = page
        .and_then(|page| target.layers(page))
        .and_then(|sources| session.transport.video_receiver(target.user, sources))
        .ok_or("The participant's video changed or stopped. Select the feed again.")?;
    let mut decoder = CallVideoPipeline::new();
    for format in receiver.codecs() {
        decoder.ensure_decoder(decoder_codec(format));
        if decoder.remote_frames().is_some() {
            break;
        }
    }
    if decoder.remote_frames().is_none() {
        return Err("This device cannot decode the available video formats.");
    }
    let mut seed = Zeroizing::new([0_u8; 32]);
    fill_random(&mut seed[..]).map_err(|_| "Could not start a secure video channel.")?;
    session
        .transport
        .video_constraints(
            constraints(Some(&target.endpoint)),
            Some(seed),
            monotonic_nanos(),
        )
        .map_err(|_| "Could not subscribe to the video feed.")?;
    session.viewer.incoming = Some(Incoming {
        receiver,
        decoder,
        submitted: false,
    });
    let _ = session.wake.try_send(());
    Ok(())
}

pub(super) fn update(c: &mut TelegramClient) {
    let Some(session) = &c.room_audio else {
        return;
    };
    let Some(video) = &session.viewer.incoming else {
        return;
    };
    if session.transport.video_control_failed() || session.viewer.feedback_failed {
        unavailable(c, "Video disconnected. Select the feed to retry.");
        return;
    }
    let Some(frames) = video.decoder.remote_frames() else {
        unavailable(c, "This device cannot decode the selected video.");
        return;
    };
    if video.submitted
        && let Some(selection) = &mut c.group_call.conference_video
        && selection
            .stream
            .as_ref()
            .is_none_or(|stream| stream.frames() != *frames)
    {
        selection.stream = Some(RemoteVideoStream::new(frames.clone()));
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}
