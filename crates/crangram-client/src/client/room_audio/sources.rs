//! Resolve authenticated audio sources independently of the participant list cursor.
//! https://core.telegram.org/method/phone.getGroupParticipants
use std::collections::BTreeSet;

use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};

use super::super::{
    PendingRpc, TelegramClient,
    group_calls::{self, PARTICIPANTS_PAGE_LIMIT, input_group_call},
    sync, tracked_rpc,
};
use crate::{ActiveGroupCall, DirtySlices};

#[derive(Default)]
pub(super) struct Sources {
    version: Option<i32>,
    queued: BTreeSet<i32>,
    outstanding: Option<Vec<i32>>,
    requested: BTreeSet<i32>,
}

impl Sources {
    // The participant version, never a timer, permits another lookup after a miss.
    pub(super) fn missing(&mut self, room: &ActiveGroupCall, source: i32) {
        if source == room.self_source || room.participants.iter().any(|p| p.source == source) {
            return;
        }
        if (self.version != Some(room.version) || !self.requested.contains(&source))
            && !self
                .outstanding
                .as_ref()
                .is_some_and(|batch| batch.contains(&source))
        {
            self.queued.insert(source);
        }
    }

    fn next(&mut self, room: &ActiveGroupCall) -> Option<Vec<i32>> {
        if self.outstanding.is_some() || self.queued.is_empty() {
            return None;
        }
        self.queued
            .retain(|source| !room.participants.iter().any(|p| p.source == *source));
        let batch = (0..PARTICIPANTS_PAGE_LIMIT)
            .map_while(|_| self.queued.pop_first())
            .collect::<Vec<_>>();
        if self.version != Some(room.version) {
            self.version = Some(room.version);
            self.requested.clear();
        }
        self.requested.extend(batch.iter().copied());
        (!batch.is_empty()).then_some(batch)
    }
}

pub(super) fn request(c: &mut TelegramClient) {
    let Some(session) = &mut c.room_audio else {
        return;
    };
    let Some(room) = c
        .group_call
        .room
        .as_ref()
        .filter(|room| session.matches(room))
    else {
        return;
    };
    let Some(batch) = session.sources.next(room) else {
        return;
    };
    let request = functions::phone::GetGroupParticipants {
        call: input_group_call(room.call_ref),
        ids: Vec::new(),
        sources: batch,
        offset: String::new(),
        limit: PARTICIPANTS_PAGE_LIMIT,
    };
    let result = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &request,
        PendingRpc::RoomSpeakers(session.visit),
    );
    if result.is_ok() {
        session.sources.outstanding = Some(request.sources);
    } else {
        session.sources.queued.clear();
        unavailable(c);
    }
}

fn unavailable(c: &mut TelegramClient) {
    c.group_call.error = Some("Some speakers could not be identified. Rejoin to retry.".into());
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(in crate::client) fn response(c: &mut TelegramClient, visit: u64, body: Option<&[u8]>) {
    let Some(session) = c.room_audio.as_mut().filter(|s| s.visit == visit) else {
        return;
    };
    let Some(batch) = session.sources.outstanding.take() else {
        return;
    };
    let Some(room) = c
        .group_call
        .room
        .as_ref()
        .filter(|room| session.matches(room))
    else {
        return;
    };
    let Some(page) = body.and_then(|bytes| types::phone::GroupParticipants::from_bytes(bytes).ok())
    else {
        session.sources.queued.clear();
        unavailable(c);
        return;
    };
    if page.version >= room.version {
        sync::ingest_users_chats(c, &page.users, &page.chats);
        let speakers = page
            .participants
            .iter()
            .filter(|p| !p.left && batch.contains(&p.source))
            .map(|p| group_calls::decode_participant(c, p))
            .collect::<Vec<_>>();
        if let Some(room) = &mut c.group_call.room {
            for speaker in speakers {
                // Live updates take precedence over a concurrent targeted lookup.
                if !speaker.is_self
                    && !room
                        .participants
                        .iter()
                        .any(|p| p.peer == speaker.peer || p.source == speaker.source)
                {
                    room.participants.push(speaker);
                }
            }
        }
        c.mark_dirty_slices(DirtySlices::CALL);
    }
    request(c);
}
