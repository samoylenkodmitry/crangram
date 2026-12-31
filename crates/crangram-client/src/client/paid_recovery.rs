//! Missed extended-media updates have no pts, so a normal difference cannot restore them.
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use crangram_tl::api::functions::messages::GetExtendedMedia;

use super::{MediaObjectId, PendingRpc, TelegramClient, tracked_rpc};
use crate::{ChatId, ChatMessage, MessageAttachment};

// Telegram requires more than 15 seconds between calls per message.
// https://core.telegram.org/api/paid-media
const MIN_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(super) struct PaidRecovery {
    stale: HashSet<(i64, i64)>,
    requested: HashMap<(i64, i64), Duration>,
}

impl PaidRecovery {
    pub(super) fn received(&mut self, key: (i64, i64)) {
        self.stale.remove(&key);
    }

    pub(super) fn visible(&self, chat: Option<ChatId>, messages: &[ChatMessage]) -> Vec<i64> {
        let Some(chat) = chat.filter(|_| !self.stale.is_empty()) else {
            return Vec::new();
        };
        messages
            .iter()
            .filter(|m| locked(m) && self.stale.contains(&(chat.stable_key(), m.id)))
            .map(|m| m.id)
            .collect()
    }
}

fn locked(message: &ChatMessage) -> bool {
    message.protected
        && matches!(
            message.attachment,
            Some(MessageAttachment::PaidPreview { .. })
        )
}

pub(super) fn disconnect(c: &mut TelegramClient) {
    c.paid_recovery.stale.clear();
    c.paid_recovery.stale.extend(
        c.message_media_ids
            .iter()
            .filter_map(|(&key, id)| (*id == MediaObjectId::PaidPreview).then_some(key)),
    );
}

pub(super) fn refresh(c: &mut TelegramClient, chat: ChatId, visible: Vec<i64>) {
    if c.active_chat != Some(chat) || !c.link.is_ready() || c.paid_recovery.stale.is_empty() {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return;
    };
    let now = Duration::from_nanos(cranpose_services::monotonic_nanos());
    let key = chat.stable_key();
    // A second disconnect can follow a successful preview refresh immediately.
    c.paid_recovery
        .requested
        .retain(|_, t| now.saturating_sub(*t) <= MIN_INTERVAL);
    let mut ids = Vec::new();
    for id in visible {
        let item = (key, id);
        if !c.paid_recovery.stale.contains(&item)
            || c.paid_recovery.requested.contains_key(&item)
            || c.message_media_ids.get(&item) != Some(&MediaObjectId::PaidPreview)
            || !c
                .messages
                .get(&key)
                .is_some_and(|rows| rows.iter().any(|m| m.id == id && locked(m)))
        {
            continue;
        }
        if let Ok(value) = i32::try_from(id)
            && value > 0
            && !ids.contains(&value)
        {
            ids.push(value);
        }
    }
    if ids.is_empty() {
        return;
    }
    let request = GetExtendedMedia { peer, id: ids };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &request,
        PendingRpc::RefreshPaidPreviews,
    )
    .is_ok()
    {
        for id in request.id {
            c.paid_recovery.requested.insert((key, i64::from(id)), now);
        }
    }
}
