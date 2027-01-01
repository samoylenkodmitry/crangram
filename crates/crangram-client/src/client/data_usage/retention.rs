//! A supergroup and a broadcast share the same peer type on the wire.
//! Only confirmed kinds can select different cache lifetimes.
use std::collections::{BTreeMap, BTreeSet};

use cranpose_services::unix_time_ms;

use super::{CacheRetention, CacheScope, ChatId, DirtySlices, TelegramClient, downloads};
use crate::{error::ClientError, storage};

pub(super) type Deferred = BTreeMap<i64, BTreeSet<CacheScope>>;

// Only a full sweep may touch unclassified files. During sign-in the channel
// directory can be empty. Never assume a supergroup is a broadcast channel.
fn retention_for(
    c: &TelegramClient,
    owner: Option<ChatId>,
    only: Option<CacheScope>,
    mut defer: impl FnMut(i64, CacheScope),
) -> Option<CacheRetention> {
    let policy = &c.data_usage.state;
    let Some(chat) = owner else {
        return only.is_none().then_some(policy.cache_retention);
    };
    let scope = CacheScope::Chat(chat);
    if matches!(only, Some(CacheScope::Chat(selected)) if selected != chat) {
        return None;
    }
    if let Some(window) = policy.cache_exceptions.get(&scope) {
        return (only.is_none() || only == Some(scope)).then_some(*window);
    }
    let category = match chat {
        ChatId::User(_) => Some(CacheScope::Private),
        ChatId::Group(_) => Some(CacheScope::Groups),
        ChatId::Secret(_) => None,
        ChatId::Channel(id) => {
            let Some(info) = c.chats.get(&id).filter(|entry| entry.is_channel) else {
                let groups = policy.category_retention(CacheScope::Groups);
                let channels = policy.category_retention(CacheScope::Channels);
                if groups == channels && (only.is_none() || only == Some(scope)) {
                    return Some(groups);
                }
                for category in [CacheScope::Groups, CacheScope::Channels] {
                    if only.is_none() || only == Some(scope) || only == Some(category) {
                        defer(id, category);
                    }
                }
                return None;
            };
            Some(if info.is_broadcast {
                CacheScope::Channels
            } else {
                CacheScope::Groups
            })
        }
    };
    if only.is_some() && only != Some(scope) && only != category {
        return None;
    }
    Some(category.map_or(policy.cache_retention, |kind| {
        policy.category_retention(kind)
    }))
}

fn sweep(
    c: &mut TelegramClient,
    mut expired: impl FnMut(&TelegramClient, Option<ChatId>, u64) -> bool,
) -> Result<usize, ClientError> {
    let keep = downloads::retained_files(c);
    let removed = storage::prune_media_cache_for_session(
        &c.session,
        unix_time_ms() / 1000,
        |media, age| expired(c, storage::media_owner(media), age),
        &keep,
    )?;
    if removed > 0 {
        c.cached_media_keys = storage::list_media_keys();
    }
    Ok(removed)
}

pub(super) fn prune_expired(
    c: &mut TelegramClient,
    only: Option<CacheScope>,
) -> Result<usize, ClientError> {
    let policy = &c.data_usage.state;
    let default = policy.cache_retention;
    if default == CacheRetention::Forever && policy.cache_exceptions.values().all(|r| *r == default)
    {
        c.data_usage.deferred.clear();
        c.data_usage.state.pending_retention_chats = 0;
        return Ok(0);
    }
    // Keep only IDs whose entries are old enough to expire under an applicable
    // rule. A saved exception or an unrelated category must not broaden a sweep.
    let mut deferred = Deferred::new();
    let removed = sweep(c, |client, owner, age| {
        let expired =
            |window: CacheRetention| window.max_age_secs().is_some_and(|limit| age > limit);
        retention_for(client, owner, only, |id, kind| {
            if expired(client.data_usage.state.category_retention(kind)) {
                deferred.entry(id).or_default().insert(kind);
            }
        })
        .is_some_and(expired)
    })?;
    let waiting = &mut c.data_usage.deferred;
    match only {
        None => waiting.clear(),
        Some(CacheScope::Chat(ChatId::Channel(id))) => {
            waiting.remove(&id);
        }
        Some(category @ (CacheScope::Groups | CacheScope::Channels)) => {
            waiting.retain(|_, kinds| {
                kinds.remove(&category);
                !kinds.is_empty()
            });
        }
        _ => {}
    }
    for (id, kinds) in deferred {
        waiting.entry(id).or_default().extend(kinds);
    }
    c.data_usage.state.pending_retention_chats = waiting.len();
    Ok(removed)
}

// A Telegram peer batch supplies missing kinds. Refresh ages and all ownership
// checks once for the batch, with no timer or additional network request.
pub(in crate::client) fn resolve_retention(c: &mut TelegramClient) {
    if c.data_usage.deferred.is_empty() {
        return;
    }
    let mut eligible = BTreeMap::new();
    let before = c.data_usage.deferred.len();
    let chats = &c.chats;
    c.data_usage.deferred.retain(|id, kinds| {
        let Some(peer) = chats.get(id).filter(|peer| peer.is_channel) else {
            return true;
        };
        let kind = if peer.is_broadcast {
            CacheScope::Channels
        } else {
            CacheScope::Groups
        };
        if kinds.contains(&kind) {
            eligible.insert(ChatId::Channel(*id), kind);
        }
        false
    });
    if before == c.data_usage.deferred.len() {
        return;
    }
    c.data_usage.state.pending_retention_chats = c.data_usage.deferred.len();
    if !eligible.is_empty() {
        let result = sweep(c, |client, owner, age| {
            let Some(kind) = owner.and_then(|chat| eligible.get(&chat)) else {
                return false;
            };
            retention_for(client, owner, Some(*kind), |_, _| {})
                .and_then(CacheRetention::max_age_secs)
                .is_some_and(|limit| age > limit)
        });
        match result {
            Ok(removed) if removed > 0 => {
                let state = &mut c.data_usage.state;
                state.last_pruned_count = state.last_pruned_count.saturating_add(removed);
                state.status_message =
                    Some(format!("Removed {removed} expired items after chat sync."));
            }
            Err(error) => {
                c.data_usage.state.error = Some(format!("Could not finish media cleanup. {error}"));
            }
            _ => {}
        }
    }
    c.mark_dirty_slices(DirtySlices::DATA_USAGE);
}
