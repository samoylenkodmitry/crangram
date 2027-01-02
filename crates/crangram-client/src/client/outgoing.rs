//! Keep the final cloud request until Telegram assigns the server message ID.
//! Incomplete upload parts belong to MediaQueue and resume separately.

mod document;
pub(super) use document::pending_document;
mod parts;
mod paused;
pub(super) mod scheduled_upload;
pub(super) use paused::checkpoint;
pub(super) use scheduled_upload::{interrupted_uploads, recover_upload};
mod quote;
pub(super) use quote::refresh_quotes;
mod restore;
use crangram_tl::api::functions::messages::SendMedia;
use parts::{Retention, Source};
pub(super) use parts::{part_saved, repair_missing_part};
use restore::restored_request;
pub(super) use restore::{discard, forget, load as restore};

use super::{DraftTarget, PendingRpc, TelegramClient, text_request::TextRequest};
use crate::{
    ChatId, DeliveryState, DirtySlices, MessageRecovery, PreviewLayout, SendDeliveryMode, storage,
    updates::message_preview,
};

enum Submission {
    Text(
        TextRequest,
        Option<PreviewLayout>,
        Option<storage::outbox::QuoteAnchor>,
        Option<crate::NotificationLink>,
    ),
    Restored(storage::outbox::Options),
    RestoredDocument(storage::outbox::document::Document),
    Upload(SendMedia, Option<Source>),
}

enum OutgoingState {
    Uploading {
        delivery: SendDeliveryMode,
        digest: Option<[u8; 32]>,
        cached_quote: bool,
        checkpoint: Option<storage::outbox::document::Document>,
        original: Option<Box<storage::outbox::document::Original>>,
    },
    Submitted(Box<Submission>),
}

pub(super) struct PendingOutgoing {
    pub(super) chat: ChatId,
    pub(super) topic_id: Option<i32>,
    state: OutgoingState,
    // A scheduled attachment never appears in the conversation timeline.
    schedule_row: Option<Box<crate::ChatMessage>>,
}

impl PendingOutgoing {
    fn target(&self) -> DraftTarget {
        DraftTarget {
            chat: self.chat,
            topic_id: self.topic_id,
        }
    }

    pub(super) fn alert(&self) -> Option<crate::NotificationLink> {
        match self.retry()? {
            Submission::Text(_, _, _, link) => *link,
            Submission::Restored(options) => options.notification,
            _ => None,
        }
    }

    fn upload_digest(&self) -> Option<&[u8; 32]> {
        match &self.state {
            OutgoingState::Uploading { digest, .. } => digest.as_ref(),
            OutgoingState::Submitted(request) => match request.as_ref() {
                Submission::RestoredDocument(file) => Some(&file.digest),
                Submission::Upload(_, Some(source)) => Some(&source.digest),
                _ => None,
            },
        }
    }

    fn is_upload(&self) -> bool {
        matches!(
            self.retry(),
            Some(Submission::Upload(..) | Submission::RestoredDocument(_))
        )
    }

    pub(super) fn uploading(
        target: DraftTarget,
        delivery: SendDeliveryMode,
        cached: Option<&[u8]>,
        original: Option<&crate::ChatMessage>,
    ) -> Self {
        Self {
            chat: target.chat,
            topic_id: target.topic_id,
            schedule_row: None,
            state: OutgoingState::Uploading {
                delivery,
                digest: cached.map(crangram_crypto::sha256),
                cached_quote: original.is_some(),
                checkpoint: None,
                original: None,
            },
        }
    }

    pub(super) fn with_schedule_row(mut self, row: crate::ChatMessage) -> Self {
        self.schedule_row = Some(Box::new(row));
        self
    }

    pub(super) fn remember_source(&mut self, name: &str, mime: &str, size: i64) {
        if let OutgoingState::Uploading {
            original,
            digest: Some(_),
            ..
        } = &mut self.state
        {
            *original = Some(Box::new(storage::outbox::document::Original {
                name: name.to_owned(),
                mime: mime.to_owned(),
                size,
            }));
        }
    }

    pub(super) fn is_scheduled_upload(&self) -> bool {
        matches!(self.state, OutgoingState::Uploading { delivery, .. } if delivery.schedule_date().is_some())
    }

    fn retry(&self) -> Option<&Submission> {
        match &self.state {
            OutgoingState::Uploading { .. } => None,
            OutgoingState::Submitted(request) => Some(request),
        }
    }

    // A manual retry begins a fresh attempt even if the part receipt was lost.
    fn end_attempt(&mut self) -> bool {
        let OutgoingState::Submitted(submission) = &mut self.state else {
            return false;
        };
        if let Submission::Upload(_, Some(source)) = submission.as_mut() {
            source.end_attempt();
        }
        true
    }

    pub(super) fn text(
        target: DraftTarget,
        request: TextRequest,
        preview: Option<PreviewLayout>,
        options: Option<&storage::outbox::Options>,
    ) -> Self {
        Self {
            chat: target.chat,
            topic_id: target.topic_id,
            schedule_row: None,
            state: OutgoingState::Submitted(Box::new(Submission::Text(
                request,
                preview,
                options.and_then(|o| o.quote),
                options.and_then(|o| o.notification),
            ))),
        }
    }
}

fn blocked_upload(c: &mut TelegramClient, chat: ChatId, id: i64) -> bool {
    let Some(pending) = c.pending_random_ids.get(&id).filter(|p| p.chat == chat) else {
        return false;
    };
    let Some(reason) = pending.target().topic_restriction(c) else {
        return false;
    };
    if pending.is_scheduled_upload() {
        scheduled_upload::pause(c, id, reason.into());
        return true;
    }
    match pending.state {
        OutgoingState::Uploading {
            checkpoint: Some(file),
            ..
        } => {
            // The last saved file position can resume after a reopen. No send RPC ran.
            if let Some(pending) = c.pending_random_ids.get_mut(&id) {
                pending.state =
                    OutgoingState::Submitted(Box::new(Submission::RestoredDocument(file)));
            }
            if let Some(row) = c
                .messages
                .get_mut(&chat.stable_key())
                .and_then(|rows| rows.iter_mut().find(|m| m.id == id && m.outgoing))
            {
                row.delivery = DeliveryState::UploadPaused;
            }
        }
        OutgoingState::Uploading { .. } => super::transfers::mark_upload_failed(c, chat, id),
        OutgoingState::Submitted(_) => missing_receipt(c, id),
    }
    c.status_banner = Some(reason.into());
    c.mark_dirty_slices(DirtySlices::BANNER.union(DirtySlices::MESSAGES));
    true
}

pub(super) fn submit_upload(c: &mut TelegramClient, chat: ChatId, mut request: SendMedia) {
    let random_id = request.random_id;
    if blocked_upload(c, chat, random_id) {
        return;
    }
    // The catalog or entitlement may have changed during a multipart upload.
    if let Err(reason) = quote::validate_media(c, chat, &request) {
        super::transfers::mark_upload_failed(c, chat, random_id);
        c.status_banner = Some(reason.to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let Some(pending) = c
        .pending_random_ids
        .get_mut(&random_id)
        .filter(|p| p.chat == chat)
    else {
        // The chat was cleared or left while the parts were in transit.
        return;
    };
    let topic_id = pending.topic_id;
    let OutgoingState::Uploading {
        delivery,
        digest,
        checkpoint,
        ref original,
        ..
    } = pending.state
    else {
        return;
    };
    if checkpoint.is_some()
        && (request.send_as.is_some()
            || c.dialogs
                .get(&chat.stable_key())
                .is_some_and(|d| !d.can_post))
    {
        super::transfers::mark_upload_failed(c, chat, random_id);
        c.status_banner = Some("The sender or posting permissions changed during upload.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    request.clear_draft = false;
    request.silent = delivery == SendDeliveryMode::Silent;
    if delivery.schedule_date().is_some() {
        scheduled_upload::submit(
            c,
            DraftTarget { chat, topic_id },
            request,
            delivery,
            checkpoint,
        );
        return;
    }
    let source = digest.map(|digest| {
        let saved = document::save(
            &c.session,
            DraftTarget { chat, topic_id },
            c.messages
                .get(&chat.stable_key())
                .map_or(&[], Vec::as_slice),
            &request,
            checkpoint.and_then(|saved| saved.quote),
            digest,
            original.as_deref(),
        );
        let persisted = saved.unwrap_or_else(|err| {
            log::warn!("failed to save pending document: {err}");
            c.status_banner = Some("This file cannot be recovered after restart.".into());
            false
        });
        if checkpoint.is_some() && !persisted {
            // Do not let a stale incomplete record obscure a lost send receipt.
            if let Err(err) = storage::outbox::document::remove(&c.session, chat, random_id) {
                log::warn!("failed to remove upload progress: {err}");
            }
        }
        Source::new(
            digest,
            if persisted {
                Retention::Persistent
            } else {
                Retention::Session
            },
        )
    });
    let result = super::request_id(&mut c.link, &request);
    pending.state = OutgoingState::Submitted(Box::new(Submission::Upload(request, source)));
    match result {
        Ok(id) => {
            c.pending_rpcs
                .insert(id, PendingRpc::SendMedia { chat, random_id });
        }
        Err(reason) => {
            mark_unconfirmed(&mut c.messages, chat, random_id);
            c.status_banner = Some(reason);
            c.mark_dirty();
        }
    }
}

pub(super) fn confirm(c: &mut TelegramClient, random_id: i64, real_id: i64) -> Option<ChatId> {
    let pending = discard(c, random_id)?;
    if pending.schedule_row.is_none() {
        super::slow_mode::refresh(c, pending.chat);
    }
    if let Some(link) = pending.alert()
        && c.session.account_key() == Some(link.account_key())
    {
        c.posted_alerts.dismiss(link);
    }
    if pending.is_upload() {
        let chat = pending.chat;
        let digest = pending.upload_digest();
        let bytes =
            storage::confirm_upload(&mut c.cached_media_keys, chat, random_id, real_id, digest);
        if digest.is_some()
            && let Some(row) = c.messages.get_mut(&chat.stable_key()).and_then(|rows| {
                rows.iter_mut()
                    .find(|row| row.id == random_id && row.outgoing)
            })
            && let Some(attachment) = row.attachment.as_mut()
        {
            let downloaded = c.cached_media_keys.contains(&storage::media_blob_key(
                &storage::message_media_cache_key(chat, real_id),
            ));
            if let Some(flag) = attachment.local_upload_downloaded_mut() {
                *flag = downloaded;
            }
            document::confirmed(attachment, &row.text, pending.retry(), bytes);
        }
        if let Some(Submission::Upload(request, _)) = pending.retry()
            && let Some(id) = request.effect
        {
            super::effects_dice_emoji::record_message_effect(c, pending.chat, real_id, id);
        }
    }
    Some(pending.chat)
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    for (&id, pending) in &mut c.pending_random_ids {
        if pending.end_attempt() {
            mark_unconfirmed(&mut c.messages, pending.chat, id);
        }
    }
}

pub(super) fn missing_receipt(c: &mut TelegramClient, id: i64) {
    if let Some(pending) = c.pending_random_ids.get_mut(&id) {
        if pending.end_attempt() {
            mark_unconfirmed(&mut c.messages, pending.chat, id);
        } else {
            c.pending_random_ids.remove(&id);
        }
    }
}

fn mark_unconfirmed(
    messages: &mut std::collections::HashMap<i64, Vec<crate::ChatMessage>>,
    chat: ChatId,
    id: i64,
) {
    if let Some(row) = messages.get_mut(&chat.stable_key()).and_then(|rows| {
        rows.iter_mut()
            .find(|m| m.id == id && m.outgoing && m.delivery == DeliveryState::Pending)
    }) {
        row.delivery = DeliveryState::Unconfirmed;
    }
}

pub(super) fn recover(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    action: MessageRecovery,
) {
    let key = chat.stable_key();
    if c.active_chat != Some(chat)
        || c.active_topic
            .as_ref()
            .is_some_and(|topic| !topic.contains(random_id))
        || (action == MessageRecovery::Retry && c.dialogs.get(&key).is_some_and(|d| !d.can_post))
    {
        return;
    }
    let Some(pending) = c
        .pending_random_ids
        .get(&random_id)
        .filter(|p| p.chat == chat)
    else {
        return;
    };
    if pending.schedule_row.is_some() {
        return;
    }
    if action == MessageRecovery::Retry
        && let Some(reason) = pending
            .target()
            .topic_restriction(c)
            .map(str::to_owned)
            .or_else(|| super::slow_mode::restriction(c, chat))
    {
        c.status_banner = Some(reason);
        c.mark_dirty_slices(crate::DirtySlices::BANNER);
        return;
    }
    let Some(request) = pending.retry() else {
        return;
    };
    let Some(rows) = c.messages.get(&key) else {
        return;
    };
    let Some(index) = rows
        .iter()
        .position(|m| m.id == random_id && m.outgoing && m.delivery.can_recover())
    else {
        return;
    };
    if action == MessageRecovery::Dismiss {
        if pending.is_upload() {
            storage::discard_upload(&mut c.cached_media_keys, chat, random_id);
        }
        discard(c, random_id);
        let Some(rows) = c.messages.get_mut(&key) else {
            return;
        };
        let removed = rows.remove(index);
        if let Some(topic) = &mut c.active_topic {
            topic.dismiss(random_id);
        }
        if let Some(dialog) = c.dialogs.get_mut(&key)
            && dialog.last_date == removed.date
            && dialog.preview == message_preview(&removed)
        {
            if let Some(last) = rows.last() {
                dialog.preview = message_preview(last);
                dialog.preview_thumb_bytes = crate::updates::message_preview_thumb(last);
                dialog.last_date = last.date;
                dialog.time_label.clone_from(&last.time_label);
            } else {
                dialog.preview.clear();
                dialog.preview_thumb_bytes = None;
                dialog.last_date = 0;
                dialog.time_label.clear();
            }
        }
        c.mark_dirty();
        return;
    }
    if let Submission::Upload(media, _) = request
        && let Err(reason) = quote::validate_media(c, chat, media)
    {
        c.status_banner = Some(reason.into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let target = DraftTarget {
        chat,
        topic_id: pending.topic_id,
    };
    let quote = match request.validate_quote(c, target, &rows[index]) {
        Ok(quote) => quote,
        Err(reason) => {
            c.status_banner = Some(reason.into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
    };
    let (reply, excerpt) = match quote {
        Some(verified) => {
            let (reply, excerpt) = verified.into_parts(c);
            (reply, Some(excerpt))
        }
        None => (target.reply_header(rows[index].reply_to_id), None),
    };
    let source = match pending_document(c, chat, random_id) {
        Ok(bytes) => bytes,
        Err(problem) => {
            problem.report(c, chat, random_id);
            return;
        }
    };
    if let Submission::RestoredDocument(file) = request
        && matches!(
            file.stage,
            storage::outbox::document::Stage::Uploading { .. }
        )
    {
        let Some(bytes) = source else { return };
        let result = paused::resume(c, target, &rows[index], file, bytes, reply)
            .map_err(str::to_owned)
            .and_then(|upload| upload.start(c, random_id));
        if let Err(reason) = result {
            c.status_banner = Some(reason);
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
        if let Some(rows) = c.messages.get_mut(&key) {
            rows[index].delivery = DeliveryState::Pending;
            if excerpt.is_some() {
                rows[index].reply_preview = excerpt;
            }
        }
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let mut resumed = None;
    let (result, rpc) = match request {
        Submission::Text(req, preview, ..) => (
            req.send(&mut c.link),
            PendingRpc::SendText {
                chat,
                random_id,
                preview: *preview,
            },
        ),
        Submission::Restored(options) => {
            let result = restored_request(c, target, &rows[index], options, reply)
                .and_then(|req| req.send(&mut c.link));
            (
                result,
                PendingRpc::SendText {
                    chat,
                    random_id,
                    preview: options.preview.layout(),
                },
            )
        }
        Submission::RestoredDocument(file) => {
            let Some(bytes) = source else {
                return;
            };
            let result =
                document::rebuild(c, target, &rows[index], file, &bytes, reply).and_then(|req| {
                    let id = super::request_id(&mut c.link, &req)?;
                    resumed = Some(Submission::Upload(
                        req,
                        Some(Source::new(file.digest, Retention::Persistent)),
                    ));
                    Ok(id)
                });
            (result, PendingRpc::SendMedia { chat, random_id })
        }
        Submission::Upload(req, _) => (
            super::request_id(&mut c.link, req),
            PendingRpc::SendMedia { chat, random_id },
        ),
    };
    match result {
        Ok(id) => {
            if let Some(submission) = resumed
                && let Some(pending) = c.pending_random_ids.get_mut(&random_id)
            {
                pending.state = OutgoingState::Submitted(Box::new(submission));
            }
            c.pending_rpcs.insert(id, rpc);
            if let Some(rows) = c.messages.get_mut(&key) {
                rows[index].delivery = DeliveryState::Pending;
                if excerpt.is_some() {
                    rows[index].reply_preview = excerpt;
                }
            }
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        Err(reason) => {
            c.status_banner = Some(reason);
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}
