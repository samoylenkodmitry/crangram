//! A live story uses its own call, even when the publisher also has an ordinary room.
//! https://core.telegram.org/api/group-calls#live-stories

use crangram_tl::api::enums;

use crate::{
    ActiveGroupCall, ChatId, DirtySlices, GroupCallJoinMode, GroupCallKind, StoryBroadcast,
    client::{TelegramClient, broadcast, stories},
};

fn unexpired(story: StoryBroadcast) -> bool {
    i64::from(story.expires) > cranpose_services::unix_time_secs() as i64
}

fn status(c: &mut TelegramClient, text: &str) {
    c.stories.state.status_message = Some(text.to_owned());
    c.mark_dirty_slices(DirtySlices::STORIES);
}

pub(in crate::client) fn open(c: &mut TelegramClient, story: StoryBroadcast) {
    if !c.app_lock.admits_content() {
        return;
    }
    let state = &c.stories.state;
    let Some(viewer) = state.viewer.as_ref().filter(|v| v.peer == story.peer) else {
        return;
    };
    let selected = state
        .peers
        .iter()
        .find(|p| p.peer == viewer.peer && !p.is_self)
        .and_then(|p| p.stories.get(viewer.story_index))
        .and_then(|s| s.broadcast());
    if selected != Some(story) || c.restricted_peers.contains_key(&story.peer) {
        return;
    }
    if !unexpired(story) {
        status(c, "This live story has ended.");
        return;
    }
    if !c.link.is_ready() {
        status(c, "Reconnect to open this live story.");
        return;
    }
    if c.active_call.is_some()
        || c.conference.is_some()
        || c.group_call.open
        || c.group_call.loading
        || c.group_call.busy
        || c.group_call.room.as_ref().is_some_and(|r| r.joined)
    {
        status(c, "Leave the current call before opening this live story.");
        return;
    }
    stories::handle_close_viewer(c);
    super::clear_room(c);
    c.group_call.status_message = None;
    // Never register the story as the publisher's chat call.
    super::handle_load_room(c, None, story.target.call);
    c.group_call.watching_story = Some(story);
}

pub(super) fn restrict(room: &mut ActiveGroupCall) {
    room.kind = GroupCallKind::LiveStory;
    room.join_mode = GroupCallJoinMode::ListenerViewer;
    room.can_manage = false;
    room.invite_link = None;
}

pub(super) fn can_join(c: &TelegramClient, mode: GroupCallJoinMode, invite: Option<&str>) -> bool {
    let Some(story) = c.group_call.watching_story else {
        return false;
    };
    c.app_lock.admits_content()
        && mode == GroupCallJoinMode::ListenerViewer
        && invite.is_none()
        && c.active_call.is_none()
        && !c.restricted_peers.contains_key(&story.peer)
        && c.group_call
            .room
            .as_ref()
            .is_some_and(|r| r.call_ref == story.target.call)
        && unexpired(story)
}

pub(in crate::client) fn end(c: &mut TelegramClient) {
    c.group_call_seq = c.group_call_seq.wrapping_add(1);
    broadcast::cancel(c);
    super::clear_room(c);
    c.group_call.loading = false;
    c.group_call.busy = false;
    c.group_call.participants_loading = false;
    c.group_call.status_message = Some("This live story has ended.".into());
    c.mark_dirty_slices(DirtySlices::CALL);
}

pub(in crate::client) fn observe(c: &mut TelegramClient, peer: ChatId, item: &enums::StoryItem) {
    let Some(story) = c.group_call.watching_story.filter(|s| s.peer == peer) else {
        return;
    };
    match item {
        enums::StoryItem::Deleted(d) if d.id == story.target.id => end(c),
        enums::StoryItem::StoryItem(row) if row.id == story.target.id => {
            if matches!(row.media.as_ref(),enums::MessageMedia::VideoStream(stream)
                if super::extract_input_group_call(&stream.call)==Some(story.target.call))
            {
                let updated = StoryBroadcast {
                    expires: row.expire_date,
                    ..story
                };
                if unexpired(updated) {
                    c.group_call.watching_story = Some(updated);
                    c.mark_dirty_slices(DirtySlices::CALL);
                    return;
                }
            }
            end(c);
        }
        _ => {}
    }
}
