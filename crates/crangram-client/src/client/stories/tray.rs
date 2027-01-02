//! Keep story selection stable across delayed pages, replacements and broadcast expiry.

use super::{ChatId, PeerStoriesTrayItem, StoriesStore, TelegramClient, TrayFetchMode, live};
use crate::{DirtySlices, StoryBroadcast, StoryEntry, client::group_calls::listener};

fn deadline(story: StoryBroadcast) -> u64 {
    u64::try_from(story.expires).unwrap_or_default() * 1000
}

impl StoriesStore {
    pub(super) fn changed(&mut self, peer: ChatId, id: i32) {
        if self.state.tray_loading {
            self.tray_changes.entry(peer).or_default().insert(id);
        }
    }

    pub(super) fn track(&mut self, entry: &StoryEntry) {
        if let Some(at) = entry.broadcast().map(deadline) {
            self.next_broadcast = Some(self.next_broadcast.map_or(at, |old| old.min(at)));
        }
    }

    fn reschedule(&mut self) {
        self.next_broadcast = self
            .state
            .peers
            .iter()
            .flat_map(|row| &row.stories)
            .filter_map(StoryEntry::broadcast)
            .map(deadline)
            .min();
    }

    pub(super) fn apply_tray(
        &mut self,
        mode: TrayFetchMode,
        mut incoming: Vec<PeerStoriesTrayItem>,
    ) {
        let peers = &mut self.state.peers;
        let selected = self.state.viewer.as_ref().and_then(|viewer| {
            peers
                .iter()
                .find(|row| row.peer == viewer.peer)?
                .stories
                .get(viewer.story_index)
                .map(|s| (s.peer, s.id))
        });
        // Rows edited while this request was in flight have already been filtered
        // from the reply. Move the newer entries over, including newly added peers.
        for (peer, changed) in self.tray_changes.drain() {
            let Some(index) = peers.iter().position(|p| p.peer == peer) else {
                continue;
            };
            let old = &mut peers[index];
            if let Some(row) = incoming.iter_mut().find(|p| p.peer == peer) {
                old.stories.retain(|s| changed.contains(&s.id));
                row.stories.append(&mut old.stories);
                row.stories.sort_by_key(|s| s.id);
            } else if mode != TrayFetchMode::NextPage {
                old.stories.retain(|s| changed.contains(&s.id));
                if !old.stories.is_empty() {
                    incoming.push(peers.swap_remove(index));
                }
            }
        }
        if mode == TrayFetchMode::NextPage {
            for item in incoming {
                if let Some(existing) = peers.iter_mut().find(|p| p.peer == item.peer) {
                    *existing = item;
                } else {
                    peers.push(item);
                }
            }
        } else {
            *peers = incoming;
        }
        if let Some(viewer) = self.state.viewer.as_mut() {
            let index = selected.and_then(|(peer, id)| {
                peers
                    .iter()
                    .find(|row| row.peer == peer)?
                    .stories
                    .iter()
                    .position(|s| s.id == id)
            });
            if let Some(index) = index {
                viewer.story_index = index;
            } else {
                self.state.viewer = None;
            }
        }
        self.reschedule();
    }
}

pub(in crate::client) fn next_expiry(c: &TelegramClient) -> Option<u64> {
    c.stories
        .next_broadcast
        .into_iter()
        .chain(c.group_call.watching_story.map(deadline))
        .min()
}

pub(in crate::client) fn expire(c: &mut TelegramClient, now: u64) {
    if c.group_call
        .watching_story
        .is_some_and(|s| deadline(s) <= now)
    {
        listener::end(c);
    }
    if c.stories.next_broadcast.is_some_and(|at| at <= now) {
        withdraw(c, |s| deadline(s) <= now);
    }
}

pub(in crate::client) fn discarded(c: &mut TelegramClient, peer: Option<ChatId>, call_id: i64) {
    if c.stories.state.tray_loading {
        c.stories.ended_calls.insert((peer, call_id));
    }
    withdraw(c, |s| {
        peer.is_none_or(|p| p == s.peer) && s.target.call.id == call_id
    });
}

fn withdraw(c: &mut TelegramClient, matches: impl Fn(StoryBroadcast) -> bool) {
    let removed: Vec<_> = c
        .stories
        .state
        .peers
        .iter()
        .flat_map(|row| &row.stories)
        .filter_map(StoryEntry::broadcast)
        .filter(|s| matches(*s))
        .collect();
    for story in removed {
        live::remove_from_tray(c, story.peer, story.target.id);
        live::dismiss(c, story.peer, |id| id == story.target.id);
        c.mark_dirty_slices(DirtySlices::STORIES);
    }
    c.stories.reschedule();
}
