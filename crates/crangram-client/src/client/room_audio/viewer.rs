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

// Telegram's GroupInstanceCustomImpl stages full-size feeds. Keep screen text
// legible and request the medium layer for cameras in a multi-feed grid.
fn constraints(feeds: &[Feed]) -> String {
    const THUMBNAIL_HEIGHT: u32 = 180;
    const MEDIUM_HEIGHT: u32 = 360;
    const FULL_HEIGHT: u32 = 720;
    let active = feeds.iter().filter(|feed| feed.incoming.is_some());
    let single = active.clone().count() == 1;
    let mut stage = Vec::new();
    let mut targets = serde_json::Map::new();
    for feed in active {
        let id = &feed.target.endpoint;
        let height = if single || matches!(feed.target.source, ConferenceSource::Screen(_)) {
            stage.push(id);
            FULL_HEIGHT
        } else {
            MEDIUM_HEIGHT
        };
        targets.insert(
            id.to_owned(),
            json!({
                "minHeight": THUMBNAIL_HEIGHT,
                "maxHeight": height
            }),
        );
    }
    json!({
        "colibriClass": "ReceiverVideoConstraints",
        "defaultConstraints": { "maxHeight": 0 },
        "onStageEndpoints": stage,
        "constraints": targets
    })
    .to_string()
}

fn send_selection(
    session: &mut Session,
    seed: Option<Zeroizing<[u8; 32]>>,
) -> Result<(), &'static str> {
    session
        .transport
        .video_constraints(constraints(&session.viewer.feeds), seed, monotonic_nanos())
        .map_err(|_| "Could not update the video selection.")?;
    let _ = session.wake.try_send(());
    Ok(())
}

struct Incoming {
    receiver: GroupVideoReceiver,
    decoder: CallVideoPipeline,
    submitted: bool,
}

struct Feed {
    target: Target,
    incoming: Option<Incoming>,
}

#[derive(Default)]
pub(super) struct Viewer {
    feeds: Vec<Feed>,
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
    fn streams(&self) -> impl Iterator<Item = &Incoming> {
        self.feeds.iter().filter_map(|feed| feed.incoming.as_ref())
    }

    pub(super) fn gap_deadline(&self) -> Option<u64> {
        self.streams()
            .filter_map(|video| video.receiver.gap_deadline())
            .min()
    }

    pub(super) fn receive(&mut self, crypto: &mut Conference, packet: RtpPacket<'_>, ms: u64) {
        if let Some(video) = self
            .feeds
            .iter_mut()
            .filter_map(|feed| feed.incoming.as_mut())
            .find(|video| video.receiver.owns_source(packet.ssrc))
        {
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
        for video in self
            .feeds
            .iter_mut()
            .filter_map(|feed| feed.incoming.as_mut())
        {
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
    if c.room_audio.as_ref().is_some_and(|session| {
        session
            .viewer
            .feeds
            .iter()
            .any(|feed| feed.target.source == source || feed.target.endpoint == target.endpoint)
    }) {
        return;
    }
    let lookup = functions::phone::GetGroupParticipants {
        call: input_group_call(room.call_ref),
        ids: Vec::new(),
        sources: vec![target.audio_ssrc],
        offset: String::new(),
        limit: 1,
    };
    let pending = PendingRpc::ConferenceVideo(target.request);
    if tracked_rpc(&mut c.link, &mut c.pending_rpcs, &lookup, pending).is_err() {
        report(c, "Could not request this video.");
        return;
    }
    if let Some(session) = &mut c.room_audio {
        session.viewer.feeds.push(Feed {
            target,
            incoming: None,
        });
        c.group_call.conference_videos.push(ConferenceVideo {
            source,
            stream: None,
        });
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

pub(in crate::client) fn unwatch(c: &mut TelegramClient, visit: u64, source: ConferenceSource) {
    if c.room_audio
        .as_ref()
        .is_some_and(|session| session.visit == visit)
    {
        remove(c, |selected| selected == source);
    }
}

pub(in crate::client) fn reconcile(c: &mut TelegramClient) {
    let Some(session) = &c.room_audio else {
        return;
    };
    if session.viewer.feeds.is_empty() {
        return;
    }
    let Some(room) = current_room(c, session.visit) else {
        stop(c);
        return;
    };
    let stale: Vec<_> = session
        .viewer
        .feeds
        .iter()
        .filter(|feed| !feed.target.current(room))
        .map(|feed| feed.target.source)
        .collect();
    if !stale.is_empty() {
        remove(c, |source| stale.contains(&source));
    }
}

pub(in crate::client) fn stop(c: &mut TelegramClient) {
    remove(c, |_| true);
}

fn remove(c: &mut TelegramClient, selected: impl Fn(ConferenceSource) -> bool) {
    if let Some(session) = &mut c.room_audio {
        let mut subscribed = false;
        session.viewer.feeds.retain(|feed| {
            let drop_feed = selected(feed.target.source);
            subscribed |= drop_feed && feed.incoming.is_some();
            !drop_feed
        });
        if subscribed && send_selection(session, None).is_err() {
            session.viewer.feedback_failed = true;
        }
        if session.viewer.feeds.is_empty() {
            session.viewer.feedback_failed = false;
        }
    }
    let videos = &mut c.group_call.conference_videos;
    let count = videos.len();
    videos.retain(|video| !selected(video.source));
    if count != videos.len() {
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

fn report(c: &mut TelegramClient, reason: &'static str) {
    c.group_call.error = Some(reason.into());
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(in crate::client) fn response(c: &mut TelegramClient, request: Request, body: Option<&[u8]>) {
    reconcile(c);
    let Some(session) = &mut c.room_audio else {
        return;
    };
    let Some(index) = session
        .viewer
        .feeds
        .iter()
        .position(|feed| feed.target.request == request && feed.incoming.is_none())
    else {
        return;
    };
    let page = body
        .and_then(|bytes| types::phone::GroupParticipants::from_bytes(bytes).ok())
        .filter(|page| {
            c.group_call
                .room
                .as_ref()
                .is_some_and(|room| page.version >= room.version)
        });
    let source = session.viewer.feeds[index].target.source;
    if let Err(reason) = subscribe(session, index, page.as_ref()) {
        remove(c, |selected| selected == source);
        report(c, reason);
    }
}

fn subscribe(
    session: &mut Session,
    index: usize,
    page: Option<&types::phone::GroupParticipants>,
) -> Result<(), &'static str> {
    let target = &session.viewer.feeds[index].target;
    let sources = page
        .and_then(|page| target.layers(page))
        .ok_or("The participant's video changed or stopped. Select the feed again.")?;
    // RTP packets identify a layer by SSRC. A packet may belong to only one
    // receiver, even when the same participant publishes both kinds of video.
    for video in session.viewer.streams() {
        if sources.iter().any(|layer| {
            video.receiver.owns_source(layer.primary)
                || layer
                    .repair
                    .is_some_and(|id| video.receiver.owns_source(id))
        }) {
            return Err("This video overlaps an active feed. Select the feed again.");
        }
    }
    let receiver = session
        .transport
        .video_receiver(target.user, sources)
        .ok_or("This participant has no compatible video.")?;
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
    session.viewer.feeds[index].incoming = Some(Incoming {
        receiver,
        decoder,
        submitted: false,
    });
    send_selection(session, Some(seed))
}

pub(super) fn update(c: &mut TelegramClient) {
    let Some(session) = &c.room_audio else {
        return;
    };
    if session.viewer.feeds.is_empty() {
        return;
    }
    if session.viewer.feedback_failed
        || (session.transport.video_control_failed() && session.viewer.streams().next().is_some())
    {
        stop(c);
        report(c, "Video disconnected. Select the feeds to retry.");
        return;
    }
    let mut changed = false;
    let mut failed = Vec::new();
    // Entries are added together on selection. Removing by source preserves
    // selection order even when participant lookups finish in reverse order.
    for (feed, selection) in session
        .viewer
        .feeds
        .iter()
        .zip(&mut c.group_call.conference_videos)
    {
        let Some(video) = &feed.incoming else {
            continue;
        };
        let Some(frames) = video.decoder.remote_frames() else {
            failed.push(feed.target.source);
            continue;
        };
        if selection
            .stream
            .as_ref()
            .is_some_and(|stream| !stream.uses_frames(frames))
        {
            selection.stream = None;
            changed = true;
        }
        if video.submitted && selection.stream.is_none() {
            selection.stream = Some(RemoteVideoStream::new(frames.clone()));
            changed = true;
        }
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::CALL);
    }
    if !failed.is_empty() {
        remove(c, |source| failed.contains(&source));
        report(c, "This device cannot decode one of the selected feeds.");
    }
}
