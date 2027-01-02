//! Public call and live story limits come from Telegram app configuration.
//! The normal client wake drives expiry. An idle room needs no periodic task.

use crangram_tl::{
    TlDeserialize,
    api::{
        enums::{JsonValue, help::AppConfig},
        functions,
        types::JsonObjectValue,
    },
};

use crate::{
    DirtySlices, GroupCallCommentItem, GroupCallKind, LiveCommentPolicy, LiveStoryPhase,
    account_limits::quota,
    client::{PendingRpc, TelegramClient, tracked_rpc},
};

fn in_use(c: &TelegramClient) -> bool {
    c.group_call
        .room
        .as_ref()
        .is_some_and(|room| room.kind != GroupCallKind::Conference)
        || c.stories
            .state
            .live_story
            .as_ref()
            .is_some_and(|live| live.phase == LiveStoryPhase::Live)
}

pub(in crate::client) fn load(c: &mut TelegramClient) {
    let policy = c.group_call.comment_policy;
    if policy.characters.is_none() || policy.lifetime_secs.is_none() {
        request(c);
    }
}

pub(in crate::client) fn refresh(c: &mut TelegramClient) {
    if in_use(c) {
        request(c);
    } else if c.group_call.comment_policy != LiveCommentPolicy::default() {
        c.group_call.comment_policy = LiveCommentPolicy::default();
        c.mark_dirty_slices(DirtySlices::CALL);
    }
}

fn request(c: &mut TelegramClient) {
    if !in_use(c)
        || !c.link.is_ready()
        || c.pending_rpcs.values().any(|pending| {
            matches!(
                pending,
                PendingRpc::LiveCommentPolicy | PendingRpc::AccountLimits(_)
            )
        })
    {
        return;
    }
    // Missing optional limits leave the server responsible for length validation.
    let _ = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::help::GetAppConfig { hash: 0 },
        PendingRpc::LiveCommentPolicy,
    );
}

pub(in crate::client) fn received(c: &mut TelegramClient, body: &[u8]) {
    if let Ok(AppConfig::AppConfig(config)) = AppConfig::from_bytes(body)
        && let JsonValue::JsonObject(object) = config.config
    {
        apply(c, &object.value);
    }
}

pub(in crate::client) fn apply(c: &mut TelegramClient, fields: &[JsonObjectValue]) {
    let previous = c.group_call.comment_policy;
    let policy = LiveCommentPolicy {
        characters: quota(fields, "group_call_message_length_limit")
            .filter(|n| *n > 0)
            .or(previous.characters),
        lifetime_secs: quota(fields, "group_call_message_ttl")
            .filter(|n| *n > 0)
            .or(previous.lifetime_secs),
    };
    if previous == policy {
        return;
    }
    c.group_call.comment_policy = policy;
    c.mark_dirty_slices(DirtySlices::CALL);
    if let Some(live) = c.stories.state.live_story.as_mut() {
        live.comment_policy = policy;
        c.mark_dirty_slices(DirtySlices::STORIES);
    }
    expire(c, cranpose_services::unix_time_ms());
}

fn deadline(lifetime: u32, date: i32) -> u64 {
    (u64::from(date.max(0) as u32) + u64::from(lifetime)) * 1000
}

pub(super) fn expired(policy: LiveCommentPolicy, date: i32, now_ms: u64) -> bool {
    policy
        .lifetime_secs
        .is_some_and(|lifetime| date <= 0 || deadline(lifetime, date) <= now_ms)
}

pub(in crate::client) fn next_expiry(c: &TelegramClient) -> Option<u64> {
    let lifetime = c.group_call.comment_policy.lifetime_secs?;
    let room = c
        .group_call
        .room
        .as_ref()
        .into_iter()
        .flat_map(|room| room.comments.iter());
    let story = c
        .stories
        .state
        .live_story
        .as_ref()
        .into_iter()
        .flat_map(|live| live.comments.iter());
    room.chain(story)
        .map(|msg| deadline(lifetime, msg.date))
        .min()
}

fn prune(list: &mut Vec<GroupCallCommentItem>, policy: LiveCommentPolicy, now_ms: u64) -> bool {
    let before = list.len();
    list.retain(|msg| !expired(policy, msg.date, now_ms));
    list.len() != before
}

pub(in crate::client) fn expire(c: &mut TelegramClient, now_ms: u64) {
    let policy = c.group_call.comment_policy;
    if policy.lifetime_secs.is_none() {
        return;
    }
    if let Some(room) = c.group_call.room.as_mut()
        && prune(&mut room.comments, policy, now_ms)
    {
        c.mark_dirty_slices(DirtySlices::CALL);
    }
    if let Some(live) = c.stories.state.live_story.as_mut()
        && prune(&mut live.comments, policy, now_ms)
    {
        c.mark_dirty_slices(DirtySlices::STORIES);
    }
}
