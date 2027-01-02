//! Merge individual story updates without changing the story visible in the viewer.

use crangram_tl::api::{enums, types};
use cranpose_services::{default_notifier, unix_time_secs};

use super::{
    ChatId, DirtySlices, PeerStoriesTrayItem, StoryEntry, TelegramClient, decode_story_item,
    peer_to_chat_id, resolve_peer_username, sync,
};
use crate::client::notifications;

pub(in crate::client) fn update(c: &mut TelegramClient, update: &types::UpdateStory) {
    let peer = peer_to_chat_id(&update.peer);
    super::super::story_extras::live::observe(c, peer, &update.story);
    super::super::group_calls::listener::observe(c, peer, &update.story);
    if !matches!(peer, ChatId::User(_) | ChatId::Channel(_)) {
        return;
    }
    let story = match &update.story {
        enums::StoryItem::Deleted(row) => return remove(c, peer, row.id),
        enums::StoryItem::Skipped(_) => return,
        enums::StoryItem::StoryItem(story) => story,
    };
    if story.id <= 0 || c.restricted_peers.contains_key(&peer) {
        return;
    }
    if i64::from(story.expire_date) <= unix_time_secs() as i64 {
        c.stories.changed(peer, story.id);
        return expire_entry(c, peer, story.id);
    }
    let Some(entry) = decode_story_item(peer, &update.story, c.session.user_id) else {
        return;
    };
    let newest = c.stories.latest.entry(peer).or_default();
    let fresh = entry.id > *newest;
    *newest = (*newest).max(entry.id);
    let alert = fresh
        && !entry.outgoing
        && !entry.edited
        && c.stories
            .read_through
            .get(&peer)
            .is_none_or(|last| entry.id > *last)
        && !c
            .stories
            .state
            .viewer
            .as_ref()
            .is_some_and(|v| v.peer == peer && v.saved.is_none())
        && c.stories
            .state
            .peers
            .iter()
            .find(|p| p.peer == peer)
            .is_none_or(|p| {
                !p.muted
                    && entry.id > p.max_read_id
                    && p.stories.iter().all(|old| old.id < entry.id)
            });
    merge(c, entry);
    if alert {
        notifications::story(c, peer, story.id, story.expire_date);
    }
}

pub(in crate::client) fn merge(c: &mut TelegramClient, entry: StoryEntry) {
    let peer = entry.peer;
    c.stories.changed(peer, entry.id);
    c.stories.track(&entry);
    let state = &mut c.stories.state;
    if let Some(row) = state.peers.iter_mut().find(|row| row.peer == peer) {
        if let Some(existing) = row.stories.iter_mut().find(|s| s.id == entry.id) {
            *existing = entry;
        } else {
            let index = row.stories.partition_point(|s| s.id < entry.id);
            if let Some(viewer) = state
                .viewer
                .as_mut()
                .filter(|v| v.peer == peer && v.saved.is_none())
                && index <= viewer.story_index
            {
                viewer.story_index += 1;
            }
            row.stories.insert(index, entry);
        }
    } else {
        let row = single(c, entry);
        c.stories.state.peers.push(row);
    }
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(super) fn single(c: &TelegramClient, entry: StoryEntry) -> PeerStoriesTrayItem {
    let peer = entry.peer;
    PeerStoriesTrayItem {
        peer,
        title: sync::display_name_for_peer(c, peer),
        username: resolve_peer_username(c, peer),
        avatar_color: (peer.stable_key().unsigned_abs() % 8) as u8,
        max_read_id: c
            .stories
            .read_through
            .get(&peer)
            .copied()
            .unwrap_or_default(),
        muted: false,
        is_self: matches!(peer, ChatId::User(uid) if Some(uid) == c.session.user_id),
        stories: vec![entry],
    }
}

pub(in crate::client) fn read(c: &mut TelegramClient, peer: ChatId, through: i32) {
    let last = c.stories.read_through.entry(peer).or_default();
    *last = (*last).max(through);
    if let Some(row) = c
        .stories
        .state
        .peers
        .iter_mut()
        .find(|row| row.peer == peer)
    {
        row.max_read_id = row.max_read_id.max(through);
    }
    dismiss(c, peer, |id| id <= through);
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(super) fn dismiss(c: &mut TelegramClient, peer: ChatId, matches: impl Fn(i32) -> bool) {
    c.posted_alerts.waiting.retain(|event| !matches!(*event,
        crate::client::posted_alerts::Waiting::Story {peer: owner, id} if peer==owner && matches(id)));
    if c.stories
        .alerts
        .get(&peer)
        .is_some_and(|alert| matches(alert.id))
        && let Some(alert) = c.stories.alerts.remove(&peer)
    {
        default_notifier().cancel(&alert.key);
    }
}

pub(in crate::client) fn restrict(c: &mut TelegramClient, peer: ChatId) {
    let state = &mut c.stories.state;
    state.peers.retain(|p| p.peer != peer);
    if state
        .viewer
        .as_ref()
        .is_some_and(|viewer| viewer.peer == peer)
    {
        state.viewer = None;
    }
    if c.stories.preview.as_ref().is_some_and(|s| s.peer == peer) {
        crate::client::deep_link_preview::handle_close(c);
    }
    super::reactions::dismiss(c, peer, |_| true);
    dismiss(c, peer, |_| true);
}

pub(super) fn expire_entry(c: &mut TelegramClient, peer: ChatId, id: i32) {
    if !super::tray::withdraw(c, |s| s.peer == peer && s.id == id) {
        dismiss_entry(c, peer, id);
    }
}

pub(super) fn dismiss_entry(c: &mut TelegramClient, peer: ChatId, id: i32) {
    if c.stories
        .preview
        .as_ref()
        .is_some_and(|s| s.peer == peer && s.id == id && !s.pinned)
    {
        crate::client::deep_link_preview::handle_close(c);
    }
    super::reactions::dismiss(c, peer, |current| current == id);
    dismiss(c, peer, |current| current == id);
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(in crate::client) fn remove(c: &mut TelegramClient, peer: ChatId, id: i32) {
    c.stories.changed(peer, id);
    expire_entry(c, peer, id);
    let state = &mut c.stories.state;
    if state
        .viewer
        .as_ref()
        .and_then(|v| v.saved.as_ref())
        .is_some_and(|row| row.peer == peer && row.stories.iter().any(|s| s.id == id))
    {
        state.viewer = None;
    }
    state
        .archive_stories
        .retain(|s| s.peer != peer || s.id != id);
    state
        .highlight_stories
        .retain(|s| s.peer != peer || s.id != id);
    if c.stories
        .preview
        .as_ref()
        .is_some_and(|s| s.peer == peer && s.id == id)
    {
        c.stories.preview = None;
        crate::client::deep_link_preview::handle_close(c);
    }
    super::reactions::supersede(c, peer, id);
}
