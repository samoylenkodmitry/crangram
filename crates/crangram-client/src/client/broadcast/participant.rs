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

pub(in crate::client) fn toggle_publisher(
    c: &mut TelegramClient,
    generation: u64,
    peer: crate::ChatId,
) {
    let Some(view) = c
        .group_call
        .broadcast
        .as_ref()
        .filter(|b| b.generation == generation)
    else {
        return;
    };
    let BroadcastSource::Grid(pinned) = &view.source else {
        return;
    };
    let mut next = pinned.to_vec();
    if let Some(index) = next.iter().position(|p| *p == peer) {
        next.remove(index);
    } else if c.group_call.room.as_ref().is_some_and(|room| {
        room.participants.iter().any(|p| {
            p.peer == peer && (p.presentation_endpoint.is_some() || p.camera_endpoint.is_some())
        })
    }) {
        next.push(peer);
    } else {
        return;
    }
    select_source(c, generation, BroadcastSource::Grid(next.into()));
}

pub(in crate::client) fn select_quality(
    c: &mut TelegramClient,
    generation: u64,
    quality: crate::BroadcastQuality,
) {
    if !c.group_call.room.as_ref().is_some_and(separate) {
        return;
    }
    let Some(state) = c
        .group_call
        .broadcast
        .as_mut()
        .filter(|p| p.generation == generation)
    else {
        return;
    };
    if state.quality == quality || state.source == BroadcastSource::AudioOnly {
        return;
    }
    state.quality = quality;
    // Late replies for the previous rendition cannot replace a newer selection.
    // Keep decoded video visible while its replacement loads on the same audio clock.
    c.broadcast.video.clear();
    participants_changed(c);
    c.mark_dirty_slices(DirtySlices::CALL);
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
    Pinned(crate::ChatId),
}

fn publisher<'a>(
    preference: &BroadcastSource,
    channels: &BroadcastChannels,
    participants: &'a [GroupCallParticipantView],
    exclude: Option<crate::ChatId>,
) -> Option<(BroadcastSource, &'a str, i32)> {
    if matches!(
        preference,
        BroadcastSource::AudioOnly | BroadcastSource::Grid(_)
    ) {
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
                    && preference != &source
                {
                    return None;
                }
                let name = endpoint?;
                Some((
                    (matches!(source, BroadcastSource::Screen(_)), p.active_date),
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
    let quality = state.quality;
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
            .and_then(|map| publisher(&state.source, map, &room.participants, None));
        let companion = if state.source == BroadcastSource::Pair
            && let Some((BroadcastSource::Screen(peer) | BroadcastSource::Camera(peer), _, _)) =
                primary.as_ref()
        {
            part.channels
                .as_ref()
                .and_then(|map| publisher(&state.source, map, &room.participants, Some(*peer)))
        } else {
            None
        };
        let peers: &[crate::ChatId] = match &state.source {
            BroadcastSource::Grid(peers) => peers,
            _ => &[],
        };
        let mut index = 0;
        for &peer in peers {
            let Some(person) = room.participants.iter().find(|p| p.peer == peer) else {
                continue;
            };
            if part.grid[..index].iter().any(|tile| tile.peer == peer) {
                continue;
            }
            if let Some(offset) = part.grid[index..].iter().position(|tile| tile.peer == peer) {
                part.grid.swap(index, index + offset);
                if part.grid[index].name != person.display_name {
                    part.grid[index].name.clone_from(&person.display_name);
                }
            } else {
                part.grid.insert(
                    index,
                    crate::BroadcastTile {
                        peer,
                        name: person.display_name.clone(),
                        video: None,
                    },
                );
            }
            index += 1;
        }
        part.grid.truncate(index);
        pending.retain(|job| {
            job.part_id != part.id
                || !matches!(job.slot, Slot::Pinned(peer) if !part.grid.iter().any(|t|t.peer==peer))
        });
        let pinned = part.grid.iter_mut().map(|tile| {
            let selected = room
                .participants
                .iter()
                .find(|p| p.peer == tile.peer)
                .and_then(|person| {
                    publisher(
                        &BroadcastSource::Auto,
                        part.channels.as_ref()?,
                        std::slice::from_ref(person),
                        None,
                    )
                });
            (Slot::Pinned(tile.peer), selected, &mut tile.video)
        });
        for (slot, selected, track) in [
            (Slot::Primary, primary, &mut part.video),
            (Slot::Companion, companion, &mut part.companion),
        ]
        .into_iter()
        .chain(pinned)
        {
            pending.retain(|job| {
                job.part_id != part.id
                    || job.slot != slot
                    || selected.as_ref().is_some_and(|(source, name, _)| {
                        &job.source == source && job.endpoint == *name
                    })
            });
            let Some((source, endpoint, channel)) = selected else {
                *track = None;
                continue;
            };
            if let Some(visible) = track.as_ref()
                && visible.source == source
                && visible.endpoint == endpoint
            {
                if visible.quality == quality {
                    continue;
                }
            } else {
                *track = None;
            }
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
        send(
            c,
            dc,
            id,
            &segment::request(call, at, Some((channel, quality))),
        );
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
            Slot::Pinned(peer) => {
                let Some(tile) = part.grid.iter_mut().find(|tile| tile.peer == peer) else {
                    return true;
                };
                &mut tile.video
            }
        };
        *slot = Some(BroadcastVideo {
            id,
            quality: state.quality,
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
