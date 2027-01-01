//! Product photos travel through the web file DC in help.getConfig.
//! Request, config, media authorization and part replies drive the queue.

use std::collections::HashMap;

use crangram_tl::{TlDeserialize, api::types::upload::WebFile};

use super::{
    PendingRpc, TelegramClient, tracked_rpc,
    transfers::{self, MediaDcAuth, MediaRpcKind},
};
use crate::{
    ChatId, DirtySlices, InvoicePhoto, InvoicePhotoState, MessageAttachment,
    media::MAX_DOWNLOADS_PER_DC,
};

#[derive(Default)]
pub(super) struct Downloads {
    dc: Option<i16>,
    next: u64,
    jobs: HashMap<u64, Job>,
}

struct Job {
    chat: ChatId,
    source: i64,
    photo: InvoicePhoto,
    bytes: Vec<u8>,
    pending: bool,
}

fn current(c: &mut TelegramClient, chat: ChatId, source: i64) -> Option<&mut InvoicePhoto> {
    let messages = c.messages.get_mut(&chat.stable_key())?;
    let item = messages.iter_mut().find(|msg| msg.id == source)?;
    match item.attachment.as_mut()? {
        MessageAttachment::IllustratedInvoice { photo, .. } => photo.as_mut(),
        _ => None,
    }
}

pub(super) fn request(c: &mut TelegramClient, chat: ChatId, source: i64) {
    if c.active_chat != Some(chat) || source <= 0 {
        return;
    }
    let Some(photo) = current(c, chat, source) else {
        return;
    };
    if photo.direct_url().is_some()
        || !matches!(
            photo.state(),
            InvoicePhotoState::Available | InvoicePhotoState::Retry
        )
    {
        return;
    }
    photo.state = InvoicePhotoState::Loading;
    let job = Job {
        chat,
        source,
        photo: photo.clone(),
        bytes: Vec::new(),
        pending: false,
    };
    c.mark_dirty_slices(DirtySlices::MESSAGES);
    if !c.link.is_ready() || c.invoice_photos.jobs.len() >= MAX_DOWNLOADS_PER_DC {
        finish(c, job, InvoicePhotoState::Retry);
        return;
    }
    let downloads = &mut c.invoice_photos;
    downloads.next = downloads.next.wrapping_add(1);
    let id = downloads.next;
    downloads.jobs.insert(id, job);
    if c.config_loaded {
        send(c, id);
    } else {
        c.config_failed = false;
        transfers::request_config_if_needed(c);
        if !c.config_rpc_in_flight {
            fail(c, id);
        }
    }
}

pub(super) fn configured(c: &mut TelegramClient, dc: i32) {
    c.invoice_photos.dc = i16::try_from(dc).ok().filter(|dc| *dc > 0);
    resume(c);
}

pub(super) fn media_ready(c: &mut TelegramClient, dc: i16) {
    if c.invoice_photos.dc == Some(dc) {
        resume(c);
    }
}

fn resume(c: &mut TelegramClient) {
    let idle: Vec<_> = c
        .invoice_photos
        .jobs
        .iter()
        .filter_map(|(&id, j)| (!j.pending).then_some(id))
        .collect();
    for id in idle {
        send(c, id);
    }
}

fn send(c: &mut TelegramClient, id: u64) {
    let Some(dc) = c.invoice_photos.dc else {
        fail(c, id);
        return;
    };
    let home = dc == c.session.home_dc.bare_id();
    if !home {
        transfers::ensure_media_link(c, dc);
    }
    let Some(job) = c.invoice_photos.jobs.get_mut(&id) else {
        return;
    };
    let Some(req) = i32::try_from(job.bytes.len())
        .ok()
        .and_then(|offset| job.photo.part(offset))
    else {
        fail(c, id);
        return;
    };
    if home {
        job.pending = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::InvoicePhoto(id),
        )
        .is_ok();
    } else if let Some(entry) = c.media_links.get_mut(&dc) {
        if entry.auth != MediaDcAuth::Authorized || !entry.link.is_ready() {
            return;
        }
        if let Ok(req_id) = entry.link.send_rpc(&req) {
            entry
                .pending_rpcs
                .insert(req_id, (id, MediaRpcKind::WebPart));
            job.pending = true;
        }
    }
    if !job.pending {
        fail(c, id);
    }
}

pub(super) fn receive(c: &mut TelegramClient, id: u64, body: &[u8]) {
    let Some(mut job) = c.invoice_photos.jobs.remove(&id) else {
        return;
    };
    if !current(c, job.chat, job.source).is_some_and(|photo| photo.is_pending(&job.photo)) {
        return;
    }
    match WebFile::from_bytes(body)
        .ok()
        .and_then(|part| job.photo.append(&mut job.bytes, part))
    {
        Some(true) => {
            super::data_usage::record_bytes(
                c,
                crate::MediaUsageKind::Photos,
                crate::TransferDirection::Received,
                job.bytes.len() as u64,
            );
            let image = std::mem::take(&mut job.bytes).into();
            finish(c, job, InvoicePhotoState::Loaded(image));
        }
        Some(false) => {
            job.pending = false;
            c.invoice_photos.jobs.insert(id, job);
            send(c, id);
        }
        None => finish(c, job, InvoicePhotoState::Retry),
    }
}

pub(super) fn fail(c: &mut TelegramClient, id: u64) {
    if let Some(job) = c.invoice_photos.jobs.remove(&id) {
        finish(c, job, InvoicePhotoState::Retry);
    }
}

pub(super) fn media_failed(c: &mut TelegramClient, dc: i16) {
    if c.invoice_photos.dc == Some(dc) {
        cancel_all(c);
    }
}

pub(super) fn cancel_all(c: &mut TelegramClient) {
    for job in std::mem::take(&mut c.invoice_photos.jobs).into_values() {
        finish(c, job, InvoicePhotoState::Retry);
    }
}

fn finish(c: &mut TelegramClient, job: Job, state: InvoicePhotoState) {
    if let Some(photo) = current(c, job.chat, job.source)
        && photo.is_pending(&job.photo)
    {
        photo.state = state;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn deliver(
    c: &mut TelegramClient,
    chat: ChatId,
    source: i64,
    items: &[crangram_tl::api::enums::MessageExtendedMedia],
) {
    use crate::InvoiceDelivery;
    let [item] = items else { return };
    let Some(message) = c
        .messages
        .get_mut(&chat.stable_key())
        .and_then(|list| list.iter_mut().find(|m| m.id == source && m.protected))
    else {
        return;
    };
    let Some(MessageAttachment::IllustratedInvoice {
        delivery: Some(current),
        ..
    }) = &mut message.attachment
    else {
        return;
    };
    if !matches!(current, InvoiceDelivery::Locked(_)) {
        return;
    }
    let Some(delivery) = InvoiceDelivery::from_extended(chat, source, item) else {
        return;
    };
    let received = matches!(delivery, InvoiceDelivery::Received(_));
    *current = delivery;
    let attachment = message.attachment.clone();
    let mut dirty = DirtySlices::MESSAGES;
    if super::discussion::for_message_mut(c, chat, source, |m| {
        m.attachment.clone_from(&attachment);
        m.protected = true;
    }) {
        dirty.insert(DirtySlices::DISCUSSION);
    }
    if received {
        super::bot_interactions::delivered(c, chat, source);
    }
    c.mark_dirty_slices(dirty);
}
