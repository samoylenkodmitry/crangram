//! Only a send receipt on this installation may start automatic location updates.

use std::sync::Arc;

use crangram_tl::{TlDeserialize, api::enums};
use cranpose_services::{blob_store, unix_time_secs};

use super::TelegramClient;
use crate::{
    AccountKey, ChatId, ChatMessage, DirtySlices, MessageAttachment, is_live_location_active,
    storage::{DEVICE_LOCATIONS, STORE_NAMESPACE, SessionRecord, account_blob_key},
};

/// State of a location share on this installation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceLocationState {
    /// Wait for a matching live server message before accessing GPS.
    Checking,
    /// This device may provide position updates while the share remains valid.
    Active,
    /// Updates are off. Send Stop on connection or after outstanding edits.
    Queued,
    /// Telegram has yet to confirm the Stop request.
    Stopping,
    /// Telegram failed to confirm Stop. The user can retry.
    Retry,
}

impl DeviceLocationState {
    /// A stop request always prevents further updates.
    #[must_use]
    pub fn stopping(self) -> bool {
        matches!(self, Self::Queued | Self::Stopping | Self::Retry)
    }
}

/// Account-scoped share metadata for the status bar. Contains no coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceShare {
    /// Recipient of the share.
    pub chat: ChatId,
    /// Server ID of the live message.
    pub message_id: i64,
    /// Expiration in Unix seconds. Pending stops remain visible until resolved.
    pub deadline: Option<i64>,
    /// Whether the client can still transmit positions.
    pub state: DeviceLocationState,
}

type Entries = Vec<(i64, i64, i32, i32)>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Receipt {
    chat: i64,
    id: i64,
    date: i32,
    period: i32,
    state: DeviceLocationState,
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
                row.state == DeviceLocationState::Active
                    && row.chat == chat.stable_key()
                    && row.id == id
                    && row.active(now)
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
            .filter(move |row| {
                self.owner == Some(account)
                    && row.state == DeviceLocationState::Active
                    && row.active(now)
            })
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

    /// Looks up a share without transferring authorization across accounts.
    #[must_use]
    pub fn state(&self, account: AccountKey, chat: ChatId, id: i64) -> Option<DeviceLocationState> {
        (self.owner == Some(account)).then_some(())?;
        self.rows
            .iter()
            .find(|r| r.chat == chat.stable_key() && r.id == id)
            .map(|r| r.state)
    }

    /// Lists active and unconfirmed shares for the account, including pending stops.
    pub fn shares(&self, account: AccountKey, now: i64) -> impl Iterator<Item = DeviceShare> + '_ {
        self.rows.iter().filter_map(move |row| {
            if self.owner != Some(account) || (!row.state.stopping() && !row.active(now)) {
                return None;
            }
            Some(DeviceShare {
                chat: crate::storage::cloud_chat(row.chat)?,
                message_id: row.id,
                deadline: if row.state.stopping() {
                    None
                } else {
                    crate::live_location_deadline(i64::from(row.date), row.period)
                },
                state: row.state,
            })
        })
    }

    pub(super) fn restore(session: &SessionRecord) -> Self {
        let Some(owner) = session.account_key() else {
            return Self::default();
        };
        let key = account_blob_key(owner, DEVICE_LOCATIONS);
        let now = unix_time_secs() as i64;
        let (shares, stops) = blob_store()
            .read(STORE_NAMESPACE, &key)
            .ok()
            .flatten()
            .and_then(|bytes| {
                serde_json::from_slice::<(Entries, Entries)>(&bytes)
                    .ok()
                    .or_else(|| {
                        // Existing installations saved a bare list of active receipts.
                        serde_json::from_slice::<Entries>(&bytes)
                            .ok()
                            .map(|shares| (shares, Vec::new()))
                    })
            })
            .unwrap_or_default();
        let mut rows = Vec::new();
        for (entries, state) in [
            (stops, DeviceLocationState::Queued),
            (shares, DeviceLocationState::Checking),
        ] {
            for (chat, id, date, period) in entries {
                let row = Receipt {
                    chat,
                    id,
                    date,
                    period,
                    state,
                };
                if (state.stopping() || row.active(now))
                    && i32::try_from(id).is_ok_and(|v| v > 0)
                    && crate::storage::cloud_chat(chat).is_some()
                    && !rows
                        .iter()
                        .any(|other: &Receipt| other.chat == chat && other.id == id)
                {
                    rows.push(row);
                }
            }
        }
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
    rows.retain(|r| r.state.stopping() || r.active(now));
    let saved = if rows.is_empty() {
        crate::storage::remove_and_flush(&key).is_ok()
    } else {
        let (mut shares, mut stops) = (Entries::new(), Entries::new());
        for row in rows {
            let entries = if row.state.stopping() {
                &mut stops
            } else {
                &mut shares
            };
            entries.push((row.chat, row.id, row.date, row.period));
        }
        let payload = if stops.is_empty() {
            serde_json::to_vec(&shares)
        } else {
            serde_json::to_vec(&(shares, stops))
        };
        payload.is_ok_and(|bytes| crate::storage::write_and_flush(&key, &bytes).is_ok())
    };
    if !saved {
        log::warn!("Could not persist device location receipts");
        c.status_banner = Some("Could not save location changes on this device. Check your shares before closing CranGram.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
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
        state: DeviceLocationState::Checking,
    };
    if !receipt.active(unix_time_secs() as i64) {
        return;
    }
    if c.device_locations.owner != Some(owner) {
        c.device_locations = DeviceLocations::restore(&c.session);
    }
    let rows = Arc::make_mut(&mut c.device_locations.rows);
    if rows
        .iter()
        .any(|r| r.chat == receipt.chat && r.id == receipt.id && r.state.stopping())
    {
        return;
    }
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
    if rows[index].state.stopping() && period > 0 {
        return;
    }
    if period <= 0 || !is_live_location_active(i64::from(msg.date), period, unix_time_secs() as i64)
    {
        change(c, chat, msg.id, 0);
        return;
    }
    let row = &rows[index];
    if row.state != DeviceLocationState::Active || row.date != msg.date || period > row.period {
        let row = &mut Arc::make_mut(rows)[index];
        row.state = DeviceLocationState::Active;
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
    if period <= 0 {
        Arc::make_mut(rows).remove(index);
        persist(c);
    } else if !rows[index].state.stopping() && period > rows[index].period {
        Arc::make_mut(rows)[index].period = period;
        persist(c);
    }
}

pub(super) fn stop_state(c: &TelegramClient, chat: ChatId, id: i64) -> Option<DeviceLocationState> {
    c.device_locations
        .state(c.session.account_key()?, chat, id)
        .filter(|state| state.stopping())
}

// Only an existing local receipt or a verified outgoing message can authorize Stop.
pub(super) fn queue_stop(
    c: &mut TelegramClient,
    chat: ChatId,
    id: i64,
    visible: Option<(i32, i32)>,
) -> bool {
    let Some(owner) = c.session.account_key() else {
        return false;
    };
    if c.device_locations.owner != Some(owner) {
        c.device_locations = DeviceLocations::restore(&c.session);
    }
    let rows = Arc::make_mut(&mut c.device_locations.rows);
    let chat = chat.stable_key();
    let state = DeviceLocationState::Queued;
    if let Some(row) = rows.iter_mut().find(|r| r.chat == chat && r.id == id) {
        if row.state != DeviceLocationState::Retry
            && (row.state.stopping() || (!row.active(unix_time_secs() as i64) && visible.is_none()))
        {
            return false;
        }
        row.state = state;
    } else if let Some((date, period)) = visible {
        rows.push(Receipt {
            chat,
            id,
            date,
            period,
            state,
        });
    } else {
        return false;
    }
    persist(c);
    true
}

pub(super) fn set_stop_state(
    c: &mut TelegramClient,
    chat: ChatId,
    id: i64,
    state: DeviceLocationState,
) {
    if !state.stopping() || stop_state(c, chat, id).is_none() {
        return;
    }
    if let Some(row) = Arc::make_mut(&mut c.device_locations.rows)
        .iter_mut()
        .find(|row| row.chat == chat.stable_key() && row.id == id)
    {
        row.state = state;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn resume_stops(c: &mut TelegramClient) {
    let rows = Arc::clone(&c.device_locations.rows);
    for row in rows
        .iter()
        .filter(|row| row.state == DeviceLocationState::Queued)
    {
        if let Some(chat) = crate::storage::cloud_chat(row.chat) {
            super::location_contact::continue_stop(c, chat, row.id);
        }
    }
}

pub(super) fn suspend(c: &mut TelegramClient) {
    let rows = &mut c.device_locations.rows;
    use DeviceLocationState::{Active, Checking, Queued, Stopping};
    if rows
        .iter()
        .any(|row| matches!(row.state, Active | Stopping))
    {
        for row in Arc::make_mut(rows) {
            row.state = match row.state {
                Active => Checking,
                Stopping => Queued,
                state => state,
            };
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

// A saved receipt alone never restarts GPS. Check current server state once per connection.
pub(super) fn resume(c: &mut TelegramClient) {
    resume_stops(c);
    let now = unix_time_secs() as i64;
    let rows = Arc::clone(&c.device_locations.rows);
    for row in rows
        .iter()
        .filter(|row| row.state == DeviceLocationState::Checking && row.active(now))
    {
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
    if !c.device_locations.rows.iter().any(|row| {
        row.chat == chat.stable_key() && row.id == id && row.state == DeviceLocationState::Checking
    }) {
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
