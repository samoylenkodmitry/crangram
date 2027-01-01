//! Only a send receipt on this installation may start automatic location updates.

use std::sync::Arc;

use crangram_tl::{TlDeserialize, api::enums};
use cranpose_services::{blob_store, unix_time_secs};

use super::TelegramClient;
use crate::{
    AccountKey, ChatId, ChatMessage, DirtySlices, MessageAttachment, is_live_location_active,
    storage::{DEVICE_LOCATIONS, STORE_NAMESPACE, SessionRecord, account_blob_key},
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Receipt {
    chat: i64,
    id: i64,
    date: i32,
    period: i32,
    verified: bool,
}

impl Receipt {
    fn active(&self, now: i64) -> bool {
        self.id > 0
            && self.date > 0
            && is_live_location_active(i64::from(self.date), self.period, now)
    }
}

/// Confirmed live shares originating on this device. History never grants access to GPS.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceLocations {
    owner: Option<AccountKey>,
    rows: Arc<Vec<Receipt>>,
}

impl DeviceLocations {
    /// Checks the account, recipient, message and locally authorized deadline.
    #[must_use]
    pub fn allows(&self, account: AccountKey, chat: ChatId, id: i64, now: i64) -> bool {
        self.owner == Some(account)
            && self.rows.iter().any(|row| {
                row.verified && row.chat == chat.stable_key() && row.id == id && row.active(now)
            })
    }

    /// Yields the confirmed destination, message ID, sent time and expiry of local shares.
    pub fn active(
        &self,
        account: AccountKey,
        now: i64,
    ) -> impl Iterator<Item = (ChatId, i64, i64, Option<i64>)> + '_ {
        self.rows
            .iter()
            .filter(move |row| self.owner == Some(account) && row.verified && row.active(now))
            .filter_map(|row| {
                let sent = i64::from(row.date);
                Some((
                    crate::storage::cloud_chat(row.chat)?,
                    row.id,
                    sent,
                    crate::live_location_deadline(sent, row.period),
                ))
            })
    }

    pub(super) fn restore(session: &SessionRecord) -> Self {
        let Some(owner) = session.account_key() else {
            return Self::default();
        };
        let key = account_blob_key(owner, DEVICE_LOCATIONS);
        let now = unix_time_secs() as i64;
        let rows = blob_store()
            .read(STORE_NAMESPACE, &key)
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<Vec<(i64, i64, i32, i32)>>(&bytes).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|(chat, id, date, period)| Receipt {
                chat,
                id,
                date,
                period,
                verified: false,
            })
            .filter(|r| r.active(now))
            .collect();
        Self {
            owner: Some(owner),
            rows: Arc::new(rows),
        }
    }
}

impl TelegramClient {
    /// Returns this installation's live location receipts for the active account.
    #[must_use]
    pub fn device_locations(&self) -> &DeviceLocations {
        &self.device_locations
    }
}

// A queued provider event can outlive its receipt, permission or account.
pub(super) fn upload(
    c: &mut TelegramClient,
    account: AccountKey,
    chat: ChatId,
    id: i64,
    captured_ms: u64,
) {
    use cranpose_services::{LocationPermission, location, location_permission, unix_time_ms};
    let now = unix_time_ms();
    if !c.link.is_ready()
        || c.session.account_key() != Some(account)
        || captured_ms > now
        || !c
            .device_locations
            .active(account, (now / 1_000) as i64)
            .any(|(target, msg, sent, _)| {
                target == chat && msg == id && captured_ms / 1_000 >= sent.unsigned_abs()
            })
        || location_permission() != LocationPermission::Granted
    {
        return;
    }
    let Some(fix) = location()
        .live_fix()
        .filter(|f| f.timestamp_ms == captured_ms)
    else {
        return;
    };
    let heading = fix.heading_deg.filter(|deg| deg.is_finite()).map(|deg| {
        let angle = (deg.round() as i32).rem_euclid(360);
        if angle == 0 { 360 } else { angle }
    });
    super::location_contact::handle_update_live_location(
        c,
        chat,
        id,
        crate::LiveLocationAction::Update {
            lat: fix.latitude,
            lon: fix.longitude,
            heading,
            proximity_radius: None,
        },
    );
}

fn persist(c: &mut TelegramClient) {
    let Some(owner) = c.device_locations.owner else {
        return;
    };
    if c.session.account_key() != Some(owner) {
        return;
    }
    let key = account_blob_key(owner, DEVICE_LOCATIONS);
    let now = unix_time_secs() as i64;
    let rows = Arc::make_mut(&mut c.device_locations.rows);
    rows.retain(|r| r.active(now));
    let saved = if rows.is_empty() {
        crate::storage::remove_and_flush(&key).is_ok()
    } else {
        let entries: Vec<_> = rows
            .iter()
            .map(|r| (r.chat, r.id, r.date, r.period))
            .collect();
        serde_json::to_vec(&entries)
            .is_ok_and(|bytes| crate::storage::write_and_flush(&key, &bytes).is_ok())
    };
    if !saved {
        log::warn!("Could not persist device location receipts");
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn confirmed(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    period: i32,
    body: &[u8],
) {
    let Some(owner) = c.session.account_key() else {
        return;
    };
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        return;
    };
    let (id, date) = match &updates {
        enums::Updates::UpdateShortSentMessage(v) if v.out => (v.id, v.date),
        _ => {
            let Some(id) = crate::updates::receipts::receipt_ids(&[random_id], &updates)
                .and_then(|ids| ids.first().copied())
            else {
                return;
            };
            let date = match updates {
                enums::Updates::Updates(v) => v.date,
                enums::Updates::Combined(v) => v.date,
                _ => return,
            };
            (id, date)
        }
    };
    let receipt = Receipt {
        chat: chat.stable_key(),
        id: i64::from(id),
        date,
        period,
        verified: false,
    };
    if !receipt.active(unix_time_secs() as i64) {
        return;
    }
    if c.device_locations.owner != Some(owner) {
        c.device_locations = DeviceLocations::restore(&c.session);
    }
    let rows = Arc::make_mut(&mut c.device_locations.rows);
    rows.retain(|r| r.chat != receipt.chat || r.id != receipt.id);
    rows.push(receipt);
    persist(c);
}

pub(super) fn forget(c: &mut TelegramClient, remove: impl Fn(i64, i64, i32) -> bool) {
    let rows = &mut c.device_locations.rows;
    if rows.iter().any(|r| remove(r.chat, r.id, r.date)) {
        Arc::make_mut(rows).retain(|r| !remove(r.chat, r.id, r.date));
        persist(c);
    }
}

pub(super) fn observe(c: &mut TelegramClient, chat: ChatId, msg: &ChatMessage) {
    if c.device_locations.rows.is_empty() {
        return;
    }
    let period = match msg.attachment {
        Some(MessageAttachment::GeoLive { period_secs, .. }) if msg.outgoing => period_secs,
        _ => 0,
    };
    let rows = &mut c.device_locations.rows;
    let Some(index) = rows
        .iter()
        .position(|r| r.chat == chat.stable_key() && r.id == msg.id)
    else {
        return;
    };
    if period <= 0 || !is_live_location_active(i64::from(msg.date), period, unix_time_secs() as i64)
    {
        change(c, chat, msg.id, 0);
        return;
    }
    let row = &rows[index];
    if !row.verified || row.date != msg.date || period > row.period {
        let row = &mut Arc::make_mut(rows)[index];
        row.verified = true;
        let changed = row.date != msg.date || period > row.period;
        row.date = msg.date;
        row.period = row.period.max(period);
        if changed {
            persist(c);
        } else {
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
    }
}

pub(super) fn change(c: &mut TelegramClient, chat: ChatId, id: i64, period: i32) {
    let rows = &mut c.device_locations.rows;
    let Some(index) = rows
        .iter()
        .position(|r| r.chat == chat.stable_key() && r.id == id)
    else {
        return;
    };
    // Stops are final. Ignore stale history that predates a confirmed extension.
    if period <= 0 || period > rows[index].period {
        Arc::make_mut(rows)[index].period = period;
        persist(c);
    }
}

pub(super) fn suspend(c: &mut TelegramClient) {
    let rows = &mut c.device_locations.rows;
    if rows.iter().any(|row| row.verified) {
        for row in Arc::make_mut(rows) {
            row.verified = false;
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

// A saved receipt alone never restarts GPS. Check current server state once per connection.
pub(super) fn resume(c: &mut TelegramClient) {
    let now = unix_time_secs() as i64;
    let rows = Arc::clone(&c.device_locations.rows);
    for row in rows.iter().filter(|row| !row.verified && row.active(now)) {
        let Some(chat) = crate::storage::cloud_chat(row.chat) else {
            continue;
        };
        let id = row.id;
        if c.pending_rpcs.values().any(|pending| matches!(pending,
            super::PendingRpc::ConfirmLocation { chat: target, id: msg } if *target == chat && *msg == id
        )) { continue; }
        let _ = super::message_lookup::send(
            c,
            chat,
            id,
            super::PendingRpc::ConfirmLocation { chat, id },
        );
    }
}

pub(super) fn receive(c: &mut TelegramClient, chat: ChatId, id: i64, body: &[u8]) {
    use enums::messages::Messages;
    if !c
        .device_locations
        .rows
        .iter()
        .any(|row| row.chat == chat.stable_key() && row.id == id && !row.verified)
    {
        return;
    }
    let rows = match Messages::from_bytes(body) {
        Ok(Messages::Messages(page)) => page.messages,
        Ok(Messages::Slice(page)) => page.messages,
        Ok(Messages::ChannelMessages(page)) => page.messages,
        _ => return,
    };
    let now = unix_time_secs() as i32;
    let Some(message) = rows.iter().find(|item| {
        crate::updates::message_date(item)
            .is_some_and(|(peer, msg, _)| peer == chat && i64::from(msg) == id)
    }) else {
        change(c, chat, id, 0);
        return;
    };
    super::sync::ingest_message(c, message, now, super::messaging::MessageOrigin::History);
}
