//! Keep the original wall time across restarts. Telegram stores only an instant.

use std::{collections::HashMap, sync::Arc};

use crangram_tl::api::enums;
use cranpose_services::{blob_store, local_utc_offset_secs};

use super::{TelegramClient, scheduled_edits::Coverage};
use crate::{
    AccountKey, ScheduleDate, schedule_now,
    storage::{self, SCHEDULE_OFFSETS, STORE_NAMESPACE, account_blob_key},
    updates::peer_to_chat_id,
};

type Key = (i64, i32);
type Delivery = (i32, i32);

#[derive(Default)]
pub(super) struct ScheduleOffsets {
    owner: Option<AccountKey>,
    rows: HashMap<Key, Delivery>,
    dirty: bool,
}

impl ScheduleOffsets {
    fn load(&mut self, owner: AccountKey) {
        if self.owner == Some(owner) {
            return;
        }
        let key = account_blob_key(owner, SCHEDULE_OFFSETS);
        let now = schedule_now();
        let rows = blob_store()
            .read(STORE_NAMESPACE, &key)
            .ok()
            .flatten()
            .and_then(|data| serde_json::from_slice::<Vec<(Key, Delivery)>>(&data).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|((_, id), (at, offset))| {
                *id > 0 && i64::from(*at) > now && offset.unsigned_abs() < 86_400
            })
            .collect();
        *self = Self {
            owner: Some(owner),
            rows,
            dirty: false,
        };
    }

    fn observe(&mut self, key: Key, date: ScheduleDate) -> Option<i32> {
        let ScheduleDate::At(at) = date else {
            self.dirty |= self.rows.remove(&key).is_some();
            return None;
        };
        if let Some(&(previous, offset)) = self.rows.get(&key)
            && previous == at
        {
            return Some(offset);
        }
        if key.1 <= 0 || i64::from(at) <= schedule_now() {
            self.dirty |= self.rows.remove(&key).is_some();
            return None;
        }
        let offset = local_utc_offset_secs(i64::from(at));
        self.rows.insert(key, (at, offset));
        self.dirty = true;
        Some(offset)
    }

    fn save(&mut self) {
        let Some(owner) = self.owner.filter(|_| self.dirty) else {
            return;
        };
        let now = schedule_now();
        self.rows.retain(|_, (at, _)| i64::from(*at) > now);
        let key = account_blob_key(owner, SCHEDULE_OFFSETS);
        let saved = if self.rows.is_empty() {
            storage::remove_and_flush(&key).is_ok()
        } else {
            serde_json::to_vec(&self.rows.iter().collect::<Vec<_>>())
                .is_ok_and(|bytes| storage::write_and_flush(&key, &bytes).is_ok())
        };
        self.dirty = !saved;
        if !saved {
            log::warn!("Could not save original scheduled message times");
        }
    }
}

pub(super) fn reconcile(c: &mut TelegramClient, coverage: &Coverage) {
    let Some(owner) = c.session.account_key() else {
        return;
    };
    let Some(queue) = &mut c.outbox else { return };
    let view = Arc::make_mut(&mut queue.view);
    let chat = view.chat.stable_key();
    let offsets = &mut c.schedule_offsets;
    offsets.load(owner);
    if matches!(coverage, Coverage::Complete) && view.topic_id.is_none() {
        let count = offsets.rows.len();
        let present: std::collections::HashSet<_> =
            view.messages.iter().map(|row| row.id.0).collect();
        offsets
            .rows
            .retain(|&(target, id), _| target != chat || present.contains(&id));
        offsets.dirty |= offsets.rows.len() != count;
    }
    for row in &mut view.messages {
        row.original_offset = offsets.observe((chat, row.id.0), row.date);
    }
    offsets.save();
}

// A send receipt can arrive when no outbox is open.
pub(super) fn on_update(c: &mut TelegramClient, update: &enums::Update) {
    let Some(owner) = c.session.account_key() else {
        return;
    };
    let offsets = &mut c.schedule_offsets;
    match update {
        enums::Update::NewScheduledMessage(row) => {
            let enums::Message::Message(msg) = &row.message else {
                return;
            };
            offsets.load(owner);
            let chat = peer_to_chat_id(&msg.peer_id).stable_key();
            offsets.observe((chat, msg.id), ScheduleDate::from_wire(msg.date));
        }
        enums::Update::DeleteScheduledMessages(deleted) => {
            offsets.load(owner);
            let chat = peer_to_chat_id(&deleted.peer).stable_key();
            for &id in &deleted.messages {
                offsets.dirty |= offsets.rows.remove(&(chat, id)).is_some();
            }
        }
        _ => return,
    }
    offsets.save();
}

pub(super) fn clear(c: &mut TelegramClient) {
    if let Some(owner) = c.session.account_key()
        && storage::remove_and_flush(&account_blob_key(owner, SCHEDULE_OFFSETS)).is_err()
    {
        log::warn!("Could not remove scheduled time offsets");
    }
    c.schedule_offsets = Default::default();
}
