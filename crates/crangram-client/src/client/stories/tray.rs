//! Keep story selection stable across delayed pages, replacements and story expiry.

use super::{ChatId, PeerStoriesTrayItem, StoriesStore, TelegramClient, TrayFetchMode, live};
use crate::{StoryEntry, StoryMediaKind, client::group_calls::listener};

pub(super) fn deadline(seconds: i32) -> u64 {
    u64::try_from(seconds).unwrap_or_default() * 1000
}

impl StoriesStore {
    pub(super) fn changed(&mut self, peer: ChatId, id: i32) {
        if self.state.tray_loading {
            self.tray_changes.entry(peer).or_default().insert(id);
        }
    }

    pub(super) fn track(&mut self, entry: &StoryEntry) {
        let at = deadline(entry.expire_date);
        self.next_story_expiry = Some(self.next_story_expiry.map_or(at, |old| old.min(at)));
        if let Some(alert) = self
            .alerts
            .get_mut(&entry.peer)
            .filter(|a| a.id == entry.id)
        {
            alert.expires = entry.expire_date;
        }
    }

    fn reschedule(&mut self) {
        self.next_story_expiry = self
            .state
            .peers
            .iter()
            .flat_map(|row| &row.stories)
            .map(|entry| deadline(entry.expire_date))
            .chain(self.alerts.values().map(|a| deadline(a.expires)))
            .min();
    }

    pub(super) fn apply_tray(
        &mut self,
        mode: TrayFetchMode,
        mut incoming: Vec<PeerStoriesTrayItem>,
    ) {
        let peers = &mut self.state.peers;
        let selected = self
            .state
            .viewer
            .as_ref()
            .filter(|v| v.saved.is_none())
            .and_then(|viewer| {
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
        if let Some(viewer) = self.state.viewer.as_mut().filter(|v| v.saved.is_none()) {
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

fn preview_expiry(c: &TelegramClient) -> Option<u64> {
    c.stories
        .preview
        .as_ref()
        .filter(|entry| !entry.pinned || matches!(entry.media_kind, StoryMediaKind::Live(_)))
        .map(|entry| deadline(entry.expire_date))
}

pub(in crate::client) fn next_expiry(c: &TelegramClient) -> Option<u64> {
    c.stories
        .next_story_expiry
        .into_iter()
        .chain(c.group_call.watching_story.map(|s| deadline(s.expires)))
        .chain(preview_expiry(c))
        .min()
}

pub(in crate::client) fn expire(c: &mut TelegramClient, now: u64) {
    if c.group_call
        .watching_story
        .is_some_and(|s| deadline(s.expires) <= now)
    {
        listener::end(c);
    }
    if preview_expiry(c).is_some_and(|at| at <= now) {
        crate::client::deep_link_preview::handle_close(c);
    }
    if c.stories.next_story_expiry.is_some_and(|at| at <= now) {
        // A replacement page may have evicted the row before its alert expires.
        c.stories.alerts.retain(|_, alert| {
            if deadline(alert.expires) <= now {
                cranpose_services::default_notifier().cancel(&alert.key);
                return false;
            }
            true
        });
        withdraw(c, |s| deadline(s.expire_date) <= now);
    }
}

pub(in crate::client) fn discarded(c: &mut TelegramClient, peer: Option<ChatId>, call_id: i64) {
    if c.stories.state.tray_loading {
        c.stories.ended_calls.insert((peer, call_id));
    }
    let ended = |entry: &StoryEntry| {
        entry
            .broadcast()
            .is_some_and(|s| peer.is_none_or(|p| p == s.peer) && s.target.call.id == call_id)
    };
    if c.stories.preview.as_ref().is_some_and(ended) {
        crate::client::deep_link_preview::handle_close(c);
    }
    withdraw(c, ended);
}

pub(super) fn withdraw(c: &mut TelegramClient, matches: impl Fn(&StoryEntry) -> bool) -> bool {
    let state = &mut c.stories.state;
    let mut removed = Vec::new();
    // A resume can expire many peers at once. Retain rows in a single pass.
    for row in &mut state.peers {
        let selected = state
            .viewer
            .as_ref()
            .filter(|v| v.saved.is_none() && v.peer == row.peer)
            .and_then(|v| row.stories.get(v.story_index))
            .map(|s| s.id);
        row.stories.retain(|s| {
            if matches(s) {
                removed.push((s.peer, s.id));
                return false;
            }
            true
        });
        if let Some(id) = selected
            && let Some(viewer) = state.viewer.as_mut()
        {
            if let Some(index) = row.stories.iter().position(|s| s.id == id) {
                viewer.story_index = index;
            } else {
                state.viewer = None;
            }
        }
    }
    state.peers.retain(|p| !p.stories.is_empty());
    let changed = !removed.is_empty();
    for (peer, id) in removed {
        live::dismiss_entry(c, peer, id);
    }
    c.stories.reschedule();
    changed
}
