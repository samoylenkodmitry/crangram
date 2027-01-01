//! Follow selected publishers without blocking mixed audio on a video response.
use crangram_tl::{TlDeserialize, api::enums};
use crangram_voip::audio::BroadcastChannels;

use super::{TelegramClient, segment, send, separate};
use crate::{
    BroadcastSource, BroadcastVideo, DirtySlices, GroupCallParticipantView, MediaUsageKind,
    TransferDirection,
};

pub(super) struct FetchVideo {
    id: u64,
    part_id: u64,
    source: BroadcastSource,
    endpoint: String,
    slot: Slot,
}

pub(in crate::client) fn select_source(
    c: &mut TelegramClient,
    generation: u64,
    source: BroadcastSource,
) {
    if !c.group_call.room.as_ref().is_some_and(separate) {
        return;
    }
    let Some(state) = &mut c.group_call.broadcast else {
        return;
    };
    if state.generation != generation || state.source == source {
        return;
    }
    state.source = source;
    participants_changed(c);
    c.mark_dirty_slices(DirtySlices::CALL);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Primary,
    Companion,
}

fn publisher<'a>(
    preference: BroadcastSource,
    channels: &BroadcastChannels,
    participants: &'a [GroupCallParticipantView],
    exclude: Option<crate::ChatId>,
) -> Option<(BroadcastSource, &'a str, i32)> {
    if preference == BroadcastSource::AudioOnly {
        return None;
    }
    participants
        .iter()
        .filter(|p| Some(p.peer) != exclude)
        .filter_map(|p| {
            let screen = BroadcastSource::Screen(p.peer);
            let camera = BroadcastSource::Camera(p.peer);
            [
                (screen, p.presentation_endpoint.as_deref()),
                (camera, p.camera_endpoint.as_deref()),
            ]
            .into_iter()
            .find_map(|(source, endpoint)| {
                if !matches!(preference, BroadcastSource::Auto | BroadcastSource::Pair)
                    && preference != source
                {
                    return None;
                }
                let name = endpoint?;
                Some((
                    (source == screen, p.active_date),
                    (source, name, channels.channel(name)?),
                ))
            })
        })
        .max_by_key(|(priority, _)| *priority)
        .map(|(_, track)| track)
}

pub(in crate::client) fn participants_changed(c: &mut TelegramClient) {
    let Some(room) = c.group_call.room.as_ref().filter(|room| separate(room)) else {
        return;
    };
    let Some(dc) = room.stream_dc_id else { return };
    let Some(state) = &mut c.group_call.broadcast else {
        return;
    };
    let call = room.call_ref;
    let pending = &mut c.broadcast.video;
    pending.retain(|job| {
        state
            .current
            .iter()
            .chain(&state.next)
            .any(|p| p.id == job.part_id)
    });
    let mut requests = Vec::new();
    for part in state.current.iter_mut().chain(&mut state.next) {
        let primary = part
            .channels
            .as_ref()
            .and_then(|map| publisher(state.source, map, &room.participants, None));
        let companion = if state.source == BroadcastSource::Pair
            && let Some((BroadcastSource::Screen(peer) | BroadcastSource::Camera(peer), _, _)) =
                primary
        {
            part.channels
                .as_ref()
                .and_then(|map| publisher(state.source, map, &room.participants, Some(peer)))
        } else {
            None
        };
        for (slot, selected, track) in [
            (Slot::Primary, primary, &mut part.video),
            (Slot::Companion, companion, &mut part.companion),
        ] {
            pending.retain(|job| {
                job.part_id != part.id
                    || job.slot != slot
                    || selected.is_some_and(|(source, name, _)| {
                        job.source == source && job.endpoint == name
                    })
            });
            let Some((source, endpoint, channel)) = selected else {
                *track = None;
                continue;
            };
            if track
                .as_ref()
                .is_some_and(|v| v.source == source && v.endpoint == endpoint)
            {
                continue;
            }
            *track = None;
            if pending
                .iter()
                .any(|job| job.part_id == part.id && job.slot == slot)
            {
                continue;
            }
            let id = c.broadcast.sequence.wrapping_add(1);
            c.broadcast.sequence = id;
            pending.push(FetchVideo {
                id,
                part_id: part.id,
                slot,
                source,
                endpoint: endpoint.to_owned(),
            });
            requests.push((id, part.at_ms, channel));
        }
    }
    for (id, at, channel) in requests {
        send(c, dc, id, &segment::request(call, at, Some(channel)));
    }
}

fn take(c: &mut TelegramClient, id: u64) -> Option<FetchVideo> {
    let pending = &mut c.broadcast.video;
    let index = pending.iter().position(|job| job.id == id)?;
    Some(pending.swap_remove(index))
}

pub(super) fn discard(c: &mut TelegramClient, id: u64) -> bool {
    take(c, id).is_some()
}

pub(super) fn receive(c: &mut TelegramClient, id: u64, body: &[u8]) -> bool {
    let Some(job) = take(c, id) else { return false };
    let Some(state) = &mut c.group_call.broadcast else {
        return true;
    };
    let Some(part) = state
        .current
        .iter_mut()
        .chain(&mut state.next)
        .find(|p| p.id == job.part_id)
    else {
        return true;
    };
    let Ok(enums::upload::File::File(file)) = enums::upload::File::from_bytes(body) else {
        return true;
    };
    if let Some(video) = segment::decode(&file.bytes, id, part.at_ms, Some(&job.endpoint)) {
        let slot = match job.slot {
            Slot::Primary => &mut part.video,
            Slot::Companion => &mut part.companion,
        };
        *slot = Some(BroadcastVideo {
            id,
            source: job.source,
            endpoint: job.endpoint,
            mime: video.mime,
            rotation: video.rotation,
            media: video.media,
        });
        c.mark_dirty_slices(DirtySlices::CALL);
    }
    super::super::data_usage::record_bytes(
        c,
        MediaUsageKind::Videos,
        TransferDirection::Received,
        file.bytes.len() as u64,
    );
    true
}
