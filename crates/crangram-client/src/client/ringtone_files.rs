//! The Telegram document is immutable. Each account owns its local copy.
use std::collections::{HashMap, HashSet, VecDeque};

use crangram_tl::api::{enums, types};
use cranpose_services::{NotificationClip, blob_store};

use super::{
    TelegramClient,
    notify_settings::{AlertKind, configured_sound},
    transfers,
};
use crate::{
    AccountKey, DirtySlices, NotifySound,
    media::{CacheLookup, DownloadTarget},
    notify_settings::{
        RingtoneDevice as State, RingtoneJob, RingtoneOperation as Op, RingtoneResult as Outcome,
    },
    storage::STORE_NAMESPACE,
};

#[derive(Default)]
pub(super) struct Files {
    documents: HashMap<i64, DownloadTarget>,
    requested: HashSet<i64>,
    pending: VecDeque<RingtoneJob>,
    serial: u64,
}

fn submit(c: &mut TelegramClient, id: i64, clip: NotificationClip, operation: Op) {
    let files = &mut c.ringtone_files;
    files.serial = files.serial.wrapping_add(1);
    let job = RingtoneJob {
        id,
        clip,
        operation,
        serial: files.serial,
    };
    if c.notify_settings.ringtone_job.is_some() {
        files.pending.push_back(job);
    } else {
        c.notify_settings.ringtone_job = Some(job);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn observe(c: &mut TelegramClient, document: &enums::Document) {
    let enums::Document::Document(doc) = document else {
        return;
    };
    let (Some(owner), Ok(dc_id), Ok(size)) = (
        c.session.user_id,
        i16::try_from(doc.dc_id),
        usize::try_from(doc.size),
    ) else {
        return;
    };
    if dc_id <= 0 || size == 0 || size > crate::media::MAX_FILE_BYTES {
        return;
    }
    let clip = handle(AccountKey::new(c.session.env, owner), doc.id);
    let target = DownloadTarget::Ringtone {
        doc_id: doc.id,
        access_hash: doc.access_hash,
        file_reference: doc.file_reference.clone(),
        dc_id,
        size,
        clip: clip.clone(),
    };
    c.ringtone_files.documents.insert(doc.id, target);
    if !matches!(
        c.notify_settings.device_ringtones.get(&doc.id),
        Some(State::Checking | State::Downloading | State::Installing | State::Ready(_))
    ) {
        c.notify_settings
            .device_ringtones
            .insert(doc.id, State::Checking);
        submit(c, doc.id, clip, Op::Check);
    }
}

fn handle(account: AccountKey, id: i64) -> NotificationClip {
    NotificationClip::new(&format!("crangram/tones/{}/{id}", account.storage_suffix()))
}

fn index_key(account: AccountKey) -> String {
    format!("notification_clips_{}", account.storage_suffix())
}

// Keep only document IDs so logout and a later catalog can remove sounds
// that disappeared on another device. Each recording stays in the OS directory.
fn prior(account: AccountKey) -> Vec<i64> {
    let Ok(Some(bytes)) = blob_store().read(STORE_NAMESPACE, &index_key(account)) else {
        return Vec::new();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn write_index(c: &TelegramClient, account: AccountKey) {
    let ids: Vec<_> = c.ringtone_files.documents.keys().copied().collect();
    if let Ok(data) = serde_json::to_vec(&ids) {
        let _ = blob_store().write(STORE_NAMESPACE, &index_key(account), &data);
    }
}

pub(super) fn sign_out(c: &mut TelegramClient, account: AccountKey) {
    let active = c.session.account_key() == Some(account);
    let mut ids: HashSet<_> = prior(account).into_iter().collect();
    if active {
        ids.extend(c.ringtone_files.documents.keys().copied());
    }
    for id in ids {
        if active && c.ringtone_files.documents.contains_key(&id) {
            remove(c, id);
        } else {
            submit(c, id, handle(account, id), Op::Remove);
        }
    }
    let _ = blob_store().remove(STORE_NAMESPACE, &index_key(account));
}

// Complete outstanding removals in order even if a different account signs in.
pub(super) fn reset(c: &mut TelegramClient) {
    let files = &mut c.ringtone_files;
    files.requested.clear();
    files.documents.clear();
    files
        .pending
        .retain(|job| matches!(job.operation, Op::Remove));
    c.notify_settings.ringtone_job = c
        .notify_settings
        .ringtone_job
        .take()
        .filter(|job| matches!(job.operation, Op::Remove))
        .or_else(|| files.pending.pop_front());
}

pub(super) fn reconcile(c: &mut TelegramClient) {
    if let Some(account) = c.session.account_key() {
        for id in prior(account) {
            if !c.ringtone_files.documents.contains_key(&id) {
                submit(c, id, handle(account, id), Op::Remove);
            }
        }
    }
    let removed: Vec<_> = c
        .ringtone_files
        .documents
        .keys()
        .copied()
        .filter(|id| {
            !c.notify_settings
                .ringtones
                .iter()
                .any(|tone| tone.id == *id)
        })
        .collect();
    for id in removed {
        remove(c, id);
    }
    if let Some(account) = c.session.account_key() {
        write_index(c, account);
    }
}

pub(super) fn remove(c: &mut TelegramClient, id: i64) {
    c.ringtone_files.requested.remove(&id);
    c.notify_settings.device_ringtones.remove(&id);
    if let Some(DownloadTarget::Ringtone { clip, .. }) = c.ringtone_files.documents.remove(&id) {
        c.media.cancel_download(clip.file_name());
        c.ringtone_files.pending.retain(|job| job.clip != clip);
        submit(c, id, clip, Op::Remove);
    }
}

pub(super) fn selected(c: &mut TelegramClient, sound: &NotifySound) {
    if let NotifySound::Ringtone(id) = sound {
        request(c, *id);
    }
}

pub(super) fn observe_settings(c: &mut TelegramClient, settings: &types::PeerNotifySettings) {
    for kind in [AlertKind::Message, AlertKind::Story] {
        if let Some(enums::NotificationSound::Ringtone(value)) = configured_sound(settings, kind) {
            request(c, value.id);
        }
    }
}

fn request(c: &mut TelegramClient, id: i64) {
    match c.notify_settings.device_ringtones.get(&id) {
        None | Some(State::Checking) => {
            c.ringtone_files.requested.insert(id);
        }
        Some(State::Available) => install(c, id),
        _ => {}
    }
}

pub(super) fn install(c: &mut TelegramClient, id: i64) {
    if !matches!(
        c.notify_settings.device_ringtones.get(&id),
        Some(State::Available | State::Failed)
    ) {
        return;
    }
    let Some(target @ DownloadTarget::Ringtone { clip, .. }) = c.ringtone_files.documents.get(&id)
    else {
        return;
    };
    if !c.link.is_ready() {
        c.notify_settings.error = Some("Reconnect to install the notification sound".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    if matches!(
        c.notify_settings.device_ringtones.get(&id),
        Some(State::Failed)
    ) {
        c.ringtone_files.requested.insert(id);
        super::ringtones::invalidate(c);
        super::ringtones::handle_load_ringtones(c);
        return;
    }
    c.media.enqueue_download_with_cache(
        clip.file_name().to_owned(),
        target.clone(),
        CacheLookup::MemoryOnly,
    );
    c.notify_settings
        .device_ringtones
        .insert(id, State::Downloading);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    transfers::pump_media_transfers(c);
}

pub(super) fn received(
    c: &mut TelegramClient,
    id: i64,
    clip: NotificationClip,
    bytes: Option<Vec<u8>>,
) {
    if !matches!(c.ringtone_files.documents.get(&id),Some(DownloadTarget::Ringtone{clip:expected,..}) if *expected==clip)
        || c.notify_settings.device_ringtones.get(&id) != Some(&State::Downloading)
    {
        return;
    }
    if let Some(bytes) = bytes {
        c.notify_settings
            .device_ringtones
            .insert(id, State::Installing);
        submit(c, id, clip, Op::Install(bytes.into()));
    } else {
        c.notify_settings.device_ringtones.insert(id, State::Failed);
    }
}

pub(super) fn finished(c: &mut TelegramClient, job: RingtoneJob, result: Outcome) {
    if c.notify_settings.ringtone_job.as_ref() != Some(&job) {
        return;
    }
    c.notify_settings.ringtone_job = c.ringtone_files.pending.pop_front();
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    if matches!(job.operation, Op::Remove) {
        if result == Outcome::Failed {
            c.notify_settings.error = Some("Could not remove the local notification sound".into());
        }
        return;
    }
    if !matches!(c.ringtone_files.documents.get(&job.id),Some(DownloadTarget::Ringtone{clip,..}) if *clip==job.clip)
    {
        return;
    }
    let state = match result {
        Outcome::Ready => State::Ready(job.clip),
        Outcome::Absent => State::Available,
        Outcome::Unsupported => State::Unsupported,
        Outcome::Failed => State::Failed,
    };
    c.notify_settings.device_ringtones.insert(job.id, state);
    if c.ringtone_files.requested.remove(&job.id) && result == Outcome::Absent {
        install(c, job.id);
    }
}
