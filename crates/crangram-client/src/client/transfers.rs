//! Multi-DC media link pool with `auth.exportAuthorization`/`importAuthorization`, uploads, and downloads.

use core::net::{IpAddr, SocketAddr};
use std::collections::HashMap;

use crangram_mtproto::{DcId, RpcErrorInfo};
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use crangram_voip::audio::extract_waveform_bars;
use cranpose_services::{unix_time_ms, unix_time_secs};

use super::{
    DispatchFeedback, PendingRpc, TelegramClient, build_connection_config,
    downloads::{self, FileState},
    messaging::{self, MessageOrigin},
    random_i64, secret,
};
use crate::{
    dc_link::{DcEvent, DcLink, DcLinkConfig, LinkPurpose},
    media::{
        CdnHomeRequest, CloudDocKind, CompletedDownload, DownloadTarget, NewUpload, ReadyUpload,
        UploadPayload,
    },
    model::{ChatId, ChatMessage, DeliveryState, DirtySlices, MessageAttachment, SharedBytes},
    storage::{media_blob_key, save_media},
    updates::format_time_label,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MediaDcAuth {
    NeedsExport,
    Exporting,
    Importing,
    Authorized,
    CdnReady,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MediaRpcKind {
    GetFile,
    GetCdnFile,
    WebPart,
    Broadcast,
}

pub(crate) struct MediaDcLink {
    pub(crate) link: DcLink,
    pub(crate) auth: MediaDcAuth,
    pub(crate) addr_index: usize,
    pub(crate) import_rpc_id: Option<i64>,
    pub(crate) pending_rpcs: HashMap<i64, (u64, MediaRpcKind)>,
}

pub(crate) fn clear_pool(c: &mut TelegramClient) {
    for entry in c.media_links.values_mut() {
        entry.link.disconnect();
    }
    super::invoice_photos::cancel_all(c);
    c.media_links.clear();
    c.cdn_dc_endpoints.clear();
    c.config_rpc_in_flight = false;
    c.config_loaded = false;
    c.config_failed = false;
}

pub(crate) fn request_config_if_needed(c: &mut TelegramClient) {
    if !c.link.is_ready() || c.config_rpc_in_flight || c.config_loaded || c.config_failed {
        return;
    }
    if let Ok(req_id) = c.link.send_rpc(&functions::help::GetConfig) {
        c.config_rpc_in_flight = true;
        c.pending_rpcs.insert(req_id, PendingRpc::GetConfig);
    }
}

pub(crate) fn on_config(c: &mut TelegramClient, body: &[u8]) {
    c.config_rpc_in_flight = false;
    let config = match types::Config::from_bytes(body) {
        Ok(cfg) => cfg,
        Err(err) => {
            log::warn!("failed to decode help.getConfig response: {err}");
            c.config_failed = true;
            super::invoice_photos::cancel_all(c);
            super::location_contact::on_config_updated(c);
            return;
        }
    };
    let mut ranked: HashMap<i16, Vec<(u8, SocketAddr)>> = HashMap::new();
    for opt in config.dc_options {
        if opt.secret.is_some() || opt.id <= 0 || opt.port <= 0 {
            continue;
        }
        let Ok(dc_id) = i16::try_from(opt.id) else {
            continue;
        };
        let Ok(port) = u16::try_from(opt.port) else {
            continue;
        };
        let Ok(ip) = opt.ip_address.parse::<IpAddr>() else {
            continue;
        };
        let priority = match (opt.cdn, ip.is_ipv4()) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        };
        ranked
            .entry(dc_id)
            .or_default()
            .push((priority, SocketAddr::new(ip, port)));
    }
    let mut endpoints = HashMap::with_capacity(ranked.len());
    for (dc_id, mut list) in ranked {
        list.sort_by_key(|(priority, _)| *priority);
        let mut addrs = Vec::with_capacity(list.len());
        for (_, addr) in list {
            if !addrs.contains(&addr) {
                addrs.push(addr);
            }
        }
        endpoints.insert(dc_id, addrs);
    }
    c.cdn_dc_endpoints = endpoints;
    c.venue_search_username = config
        .venue_search_username
        .map(|s| s.trim().trim_start_matches('@').to_owned())
        .filter(|s| !s.is_empty());
    c.config_loaded = true;
    super::invoice_photos::configured(c, config.webfile_dc_id);
    c.config_failed = false;
    super::location_contact::on_config_updated(c);
}

pub(crate) fn on_config_error(c: &mut TelegramClient, error: &RpcErrorInfo) {
    c.config_rpc_in_flight = false;
    c.config_failed = true;
    super::invoice_photos::cancel_all(c);
    log::warn!("help.getConfig failed: {error}");
    super::location_contact::on_config_updated(c);
}

pub(super) enum UploadChoice {
    Local(crate::AttachmentOptions),
    Quoted {
        selection: crate::SelectedQuote,
        kind: crate::AttachmentKind,
        delivery: crate::SendDeliveryMode,
    },
}

impl UploadChoice {
    pub(super) fn from_draft(
        reply: Option<crate::DraftReply>,
        kind: crate::AttachmentKind,
        delivery: crate::SendDeliveryMode,
    ) -> Self {
        let reply = match reply {
            Some(crate::DraftReply::External(selection)) => {
                return Self::Quoted {
                    selection,
                    kind,
                    delivery,
                };
            }
            Some(crate::DraftReply::Local(local)) => Some(local),
            None => None,
        };
        Self::Local(crate::AttachmentOptions {
            kind,
            delivery,
            reply,
        })
    }

    pub(super) fn prepare(
        self,
        c: &TelegramClient,
        target: super::DraftTarget,
    ) -> Result<UploadReplyOptions, &'static str> {
        if let Some(reason) = target.topic_restriction(c) {
            return Err(reason);
        }
        match self {
            Self::Local(options) => {
                if let Some(reply) = &options.reply
                    && let Some(quote) = &reply.quote
                {
                    super::quoted_reply::checked(c, target.chat, reply.message_id, quote)?;
                }
                Ok(UploadReplyOptions::new(c, options, |id| {
                    target.upload_reply_ids(id)
                }))
            }
            Self::Quoted {
                selection,
                kind,
                delivery,
            } => {
                if !super::draft_reply::current(c, target, &selection) {
                    return Err("The quote changed. Choose the attachment again.");
                }
                let (header, excerpt) =
                    super::quoted_reply::prepare(c, target, selection)?.into_parts(c);
                Ok(UploadReplyOptions {
                    origin: MessageOrigin::Live,
                    kind,
                    delivery,
                    parent: None,
                    header,
                    excerpt: Some(excerpt),
                })
            }
        }
    }
}

// An upload does not consume the independent text editor. Leave its cloud draft alone.
pub(crate) struct UploadReplyOptions {
    origin: MessageOrigin,
    kind: crate::AttachmentKind,
    delivery: crate::SendDeliveryMode,
    pub(super) excerpt: Option<crate::ReplyExcerpt>,
    pub(super) parent: Option<i64>,
    pub(crate) header: Option<enums::InputReplyTo>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UploadVisibility {
    Live,
    Scheduled,
}

impl UploadReplyOptions {
    fn target(&self, c: &TelegramClient, chat: ChatId) -> super::DraftTarget {
        match self.origin {
            MessageOrigin::Direct(topic_id) => super::DraftTarget { chat, topic_id },
            _ => super::DraftTarget::active(c, chat),
        }
    }

    // Scheduled queue IDs and live history IDs belong to separate namespaces.
    pub(super) fn stage(
        &self,
        c: &mut TelegramClient,
        chat: ChatId,
        random_id: i64,
    ) -> Option<UploadVisibility> {
        let target = self.target(c, chat);
        if let Some(reason) = target.topic_restriction(c) {
            c.status_banner = Some(reason.into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return None;
        }
        if self.delivery.schedule_date().is_none() {
            return (!super::slow_mode::reject(c, chat)).then_some(UploadVisibility::Live);
        }
        if let Err(reason) = super::scheduled::validate_single(c, chat, self.delivery) {
            c.status_banner = Some(reason.into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return None;
        }
        c.pending_random_ids
            .insert(random_id, self.pending(c, target, None));
        Some(UploadVisibility::Scheduled)
    }

    pub(crate) fn new(
        c: &TelegramClient,
        options: crate::AttachmentOptions,
        destination: impl FnOnce(Option<i64>) -> (Option<i64>, Option<i32>),
    ) -> Self {
        let parent = options.reply.as_ref().map(|value| value.message_id);
        let (id, root) = destination(parent);
        let mut header = messaging::reply_header(
            id.and_then(|n| i32::try_from(n).ok().filter(|&i| i > 0)),
            root,
        );
        let excerpt = options.reply.and_then(|value| value.quote).map(|quote| {
            let preview = crate::ReplyExcerpt::from(&*quote.preview());
            quote.apply_with_users(&mut header, |uid| c.input_user_for(uid));
            preview
        });
        Self {
            origin: MessageOrigin::Live,
            kind: options.kind,
            delivery: options.delivery,
            excerpt,
            parent,
            header,
        }
    }

    pub(crate) fn active(c: &TelegramClient, chat: ChatId) -> Self {
        let target = super::DraftTarget::active(c, chat);
        Self::new(c, crate::AttachmentOptions::default(), |id| {
            target.upload_reply_ids(id)
        })
    }

    pub(super) fn pending(
        &self,
        c: &TelegramClient,
        target: super::DraftTarget,
        cached: Option<&[u8]>,
    ) -> super::outgoing::PendingOutgoing {
        let original = self
            .parent
            .filter(|_| self.excerpt.is_some())
            .and_then(|id| super::downloads::cloud_message(c, target.chat, id));
        super::outgoing::PendingOutgoing::uploading(target, self.delivery, cached, original)
    }
}

pub(super) fn handle_shared_attachment(
    c: &mut TelegramClient,
    target: super::DraftTarget,
    file_name: String,
    mime_type: String,
    bytes: Vec<u8>,
) -> DispatchFeedback {
    let mut reply = UploadReplyOptions::new(c, crate::AttachmentOptions::default(), |id| {
        target.upload_reply_ids(id)
    });
    reply.origin = MessageOrigin::Direct(target.topic_id);
    handle_send_attachment_with_reply(
        c,
        target.chat,
        file_name,
        mime_type,
        bytes,
        String::new(),
        reply,
    )
}

pub(super) fn handle_send_attachment(
    c: &mut TelegramClient,
    target: super::DraftTarget,
    choice: UploadChoice,
    file_name: String,
    mime_type: String,
    bytes: Vec<u8>,
    caption: String,
) -> DispatchFeedback {
    let chat = target.chat;
    if super::contact_policy::reject(c, chat) {
        return DispatchFeedback::KeepDraft;
    }
    if target != super::DraftTarget::active(c, chat) {
        return DispatchFeedback::rejected(
            c,
            "The selected topic changed. Choose the attachment again.".into(),
        );
    }
    let reply = match choice.prepare(c, target) {
        Ok(reply) => reply,
        Err(reason) => return DispatchFeedback::rejected(c, reason.into()),
    };
    handle_send_attachment_with_reply(c, chat, file_name, mime_type, bytes, caption, reply)
}

pub(crate) fn handle_send_attachment_with_reply(
    c: &mut TelegramClient,
    chat: ChatId,
    file_name: String,
    mime_type: String,
    bytes: Vec<u8>,
    caption: String,
    reply: UploadReplyOptions,
) -> DispatchFeedback {
    let as_media = reply.kind == crate::AttachmentKind::Media;
    let is_image = reply.kind.sends_photo(&mime_type);
    let is_gif = as_media && mime_type == "image/gif";
    let is_video = as_media && mime_type.starts_with("video/");
    let is_audio = as_media && mime_type.starts_with("audio/");
    let random_id = random_i64();
    let Some(visibility) = reply.stage(c, chat, random_id) else {
        return DispatchFeedback::KeepDraft;
    };
    let document = || MessageAttachment::Document {
        file_name: file_name.clone(),
        mime_type: mime_type.clone(),
        size_bytes: bytes.len() as i64,
        downloaded: true,
        downloading: false,
    };
    let preview = if visibility == UploadVisibility::Scheduled {
        can_restore_scheduled(c, chat).then(document)
    } else if is_image {
        MessageAttachment::Photo {
            bytes: Some(SharedBytes::from(bytes.clone())),
            width: 0,
            height: 0,
            caption: caption.clone(),
            still: crate::PhotoStill::Original,
            spoiler: false,
        }
        .into()
    } else if is_video || is_gif {
        MessageAttachment::local_video(file_name.clone(), mime_type.clone(), bytes.len() as i64)
            .into()
    } else if is_audio {
        local_track(&file_name, &mime_type, bytes.len() as i64, FileState::Here).into()
    } else {
        Some(document())
    };
    if let Some(local_attachment) = preview {
        push_optimistic_media(
            c,
            chat,
            random_id,
            local_attachment,
            caption.clone(),
            &bytes,
            &reply,
        );
        if visibility == UploadVisibility::Live
            && (is_image || is_audio)
            && !chat.is_secret()
            && let Some(pending) = c.pending_random_ids.get_mut(&random_id)
        {
            pending.remember_source(&file_name, &mime_type, bytes.len() as i64);
        }
    }

    let payload = match chat {
        ChatId::Secret(chat_id) if is_image => UploadPayload::SecretPhoto {
            chat_id,
            meta: empty_media_meta(),
            dims: (0, 0),
            caption,
            random_id,
        },
        ChatId::Secret(chat_id) => UploadPayload::SecretDocument {
            chat_id,
            meta: empty_media_meta(),
            file_name: file_name.clone(),
            mime_type,
            caption,
            random_id,
        },
        other if is_image => UploadPayload::CloudPhoto {
            chat: other,
            caption,
            reply_to: reply.header,
            random_id,
            ttl_seconds: None,
        },
        other => UploadPayload::CloudDocument {
            kind: reply.kind,
            chat: other,
            file_name: file_name.clone(),
            mime_type,
            caption,
            reply_to: reply.header,
            random_id,
            ttl_seconds: None,
            is_round_video: false,
        },
    };
    if enqueue_attachment(
        c,
        chat,
        random_id,
        NewUpload {
            file_name,
            bytes,
            payload,
        },
    ) {
        DispatchFeedback::Handled
    } else {
        DispatchFeedback::KeepDraft
    }
}

// The upload queue cannot reconstruct a different sender after restart.
pub(super) fn can_restore_scheduled(c: &TelegramClient, chat: ChatId) -> bool {
    !chat.is_secret()
        && !crate::updates::chat_protected(chat, &c.chats)
        && super::send_as::input_peer_for(c, chat).is_none()
}

pub(super) fn enqueue_attachment(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    upload: NewUpload,
) -> bool {
    match c.media.enqueue_upload_from(upload, None) {
        Ok(job_id) => {
            super::outgoing::checkpoint(c, job_id);
            true
        }
        Err(err) => {
            mark_upload_failed(c, chat, random_id);
            c.status_banner = Some(err.to_string());
            c.mark_dirty();
            false
        }
    }
}

pub(super) fn local_track(
    file_name: &str,
    mime_type: &str,
    size: i64,
    state: FileState,
) -> MessageAttachment {
    let track = crate::track_metadata::TrackMetadata::new(None, file_name, mime_type);
    MessageAttachment::Audio {
        title: track.title,
        performer: track.performer,
        mime_type: track.mime_type,
        duration_secs: 0,
        size_bytes: size,
        downloaded: state == FileState::Here,
        downloading: state == FileState::Loading,
    }
}

fn supports_replacement_spoiler(kind: crate::AttachmentKind, mime_type: &str) -> bool {
    kind.sends_photo(mime_type)
        || (kind == crate::AttachmentKind::Media
            && (mime_type.starts_with("video/") || mime_type == "image/gif"))
}

fn validate_replace_target(
    c: &TelegramClient,
    chat: ChatId,
    message_id: i64,
    kind: crate::AttachmentKind,
    mime_type: &str,
) -> Result<bool, &'static str> {
    if chat.is_secret() {
        return Err("Secret chat messages cannot be edited");
    }
    if message_id <= 0 || i32::try_from(message_id).is_err() {
        return Err("Wait until the message finishes sending before replacing media");
    }
    let can_post = match chat {
        ChatId::Channel(cid) => c.chats.get(&cid).is_none_or(|rec| rec.can_post),
        _ => true,
    };
    if !can_post {
        return Err("You do not have permission to edit messages in this channel");
    }
    if c.input_peer_for(chat).is_none() {
        return Err("Unable to resolve chat for media replacement");
    }
    let existing = downloads::cloud_message(c, chat, message_id)
        .ok_or("Message is no longer available to edit")?;
    if !existing.outgoing {
        return Err("Only your own messages can have their media replaced");
    }
    if !existing.can_replace_media(chat) {
        return Err("This attachment type cannot be replaced");
    }
    let spoiler = existing
        .attachment
        .as_ref()
        .is_some_and(MessageAttachment::has_spoiler);
    if spoiler && !supports_replacement_spoiler(kind, mime_type) {
        return Err("Spoiler media can only be replaced with a photo or video");
    }
    Ok(spoiler)
}

pub(crate) fn enqueue_replace_message_media(
    c: &mut TelegramClient,
    draft: crate::ReplaceMessageMediaDraft,
) {
    if draft.bytes.is_empty() {
        c.status_banner = Some("Choose a non-empty replacement file".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let spoiler = match validate_replace_target(
        c,
        draft.chat,
        draft.message_id,
        draft.kind,
        &draft.mime_type,
    ) {
        Ok(spoiler) => spoiler,
        Err(reason) => {
            c.status_banner = Some(reason.into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
    };
    let label = draft.file_name.clone();
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name: draft.file_name.clone(),
        bytes: draft.bytes,
        payload: UploadPayload::ReplaceMessageMedia(Box::new(crate::media::ReplaceMediaUpload {
            chat: draft.chat,
            message_id: draft.message_id,
            caption: draft.caption,
            kind: draft.kind,
            file_name: draft.file_name,
            mime_type: draft.mime_type,
            spoiler,
        })),
    }) {
        c.status_banner = Some(err.to_string());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    c.status_banner = Some(format!("Replacing media ({label})…"));
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(super) fn enqueue_voice_upload_with_reply(
    c: &mut TelegramClient,
    chat: ChatId,
    encoded: crangram_voip::audio::VoiceNoteEncoded,
    reply: UploadReplyOptions,
) -> bool {
    let random_id = random_i64();
    let Some(visibility) = reply.stage(c, chat, random_id) else {
        return false;
    };
    let name = crate::media::VoiceEnvelope::NAME;
    if visibility == UploadVisibility::Live || can_restore_scheduled(c, chat) {
        let local_attachment = if visibility == UploadVisibility::Scheduled {
            MessageAttachment::Document {
                file_name: name.into(),
                mime_type: crate::storage::OGG_MIME.into(),
                size_bytes: encoded.ogg_bytes.len() as i64,
                downloaded: true,
                downloading: false,
            }
        } else {
            MessageAttachment::VoiceNote {
                duration_secs: encoded.duration_secs,
                waveform: extract_waveform_bars(&encoded.waveform, crate::RECORDING_WAVEFORM_BARS),
                playing: false,
                progress: 0.0,
                ogg_bytes: Some(SharedBytes::from(encoded.ogg_bytes.clone())),
            }
        };
        push_optimistic_media(
            c,
            chat,
            random_id,
            local_attachment,
            String::new(),
            &encoded.ogg_bytes,
            &reply,
        );
    }
    let payload = match chat {
        ChatId::Secret(chat_id) => UploadPayload::SecretVoice {
            chat_id,
            meta: empty_media_meta(),
            duration_secs: encoded.duration_secs,
            waveform: encoded.waveform,
            random_id,
        },
        other => UploadPayload::CloudVoice {
            chat: other,
            duration_secs: encoded.duration_secs,
            waveform: encoded.waveform,
            reply_to: reply.header,
            random_id,
            ttl_seconds: None,
        },
    };
    enqueue_attachment(
        c,
        chat,
        random_id,
        NewUpload {
            file_name: name.to_owned(),
            bytes: encoded.ogg_bytes,
            payload,
        },
    )
}

pub(super) fn push_optimistic_media(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    attachment: MessageAttachment,
    text: String,
    raw_bytes: &[u8],
    reply: &UploadReplyOptions,
) {
    let now_secs = unix_time_secs() as i32;
    let ttl_seconds = match chat {
        ChatId::Secret(sid) => c
            .secret_chats
            .iter()
            .find(|s| s.id().0 == sid)
            .map_or(0, crangram_secret::SecretChat::ttl_seconds),
        _ => 0,
    };
    let cache_key = crate::storage::message_media_cache_key(chat, random_id);
    let cached = if let Err(err) = save_media(&cache_key, raw_bytes) {
        log::warn!("failed to cache outgoing media {cache_key}: {err}");
        None
    } else {
        c.cached_media_keys.insert(media_blob_key(&cache_key));
        Some(raw_bytes)
    };
    let msg = ChatMessage {
        protected: crate::updates::chat_protected(chat, &c.chats),
        comments: None,
        id: random_id,
        sender_id: c.session.user_id.map(ChatId::User),
        sender_name: "You".to_owned(),
        outgoing: true,
        text,
        entities: Vec::new(),
        date: now_secs,
        time_label: format_time_label(now_secs, now_secs),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: reply.parent,
        reply_preview: reply.excerpt.clone(),
        delivery: DeliveryState::Pending,
        reactions: Vec::new(),
        attachment: Some(attachment),
        ttl_seconds,
        ttl_remaining_secs: (ttl_seconds > 0).then_some(ttl_seconds as u32),
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    };
    match chat {
        ChatId::Secret(sid) => {
            c.secret_messages.entry(sid).or_default().push(msg);
            secret::persist_secret_messages(c, sid);
            secret::seed_secret_dialogs(c);
            c.mark_dirty();
        }
        other => {
            // A shared file can belong to a different topic than the visible composer.
            let target = reply.target(c, other);
            let pending = reply.pending(c, target, cached);
            if reply.delivery.schedule_date().is_some() {
                c.pending_random_ids
                    .insert(random_id, pending.with_schedule_row(msg));
            } else {
                c.pending_random_ids.insert(random_id, pending);
                messaging::append_message(c, other, msg, reply.origin);
            }
        }
    }
}

pub(crate) fn on_upload_payload_error(c: &mut TelegramClient, payload: UploadPayload) {
    let (chat, random_id) = match payload {
        UploadPayload::CloudPhoto {
            chat, random_id, ..
        }
        | UploadPayload::CloudDocument {
            chat, random_id, ..
        }
        | UploadPayload::CloudVoice {
            chat, random_id, ..
        }
        | UploadPayload::EditedMedia {
            chat, random_id, ..
        }
        | UploadPayload::RoundVideo {
            chat, random_id, ..
        } => (chat, random_id),
        UploadPayload::EditedVideoCover { upload_id, .. }
        | UploadPayload::EditedLivePhotoVideo { upload_id, .. } => {
            super::media_editor::on_cover_upload_failed(c, upload_id, None);
            return;
        }
        UploadPayload::QuickReplyDocument { seq, .. } => {
            super::quick_replies::failed(c, seq, "UPLOAD_FAILED");
            return;
        }
        UploadPayload::ProfileMedia { .. } => {
            super::profile_media::on_upload_media_failed(c);
            return;
        }
        UploadPayload::StoryMedia(spec) => {
            super::stories::on_upload_failed(c, spec.seq);
            return;
        }
        UploadPayload::AlbumItem(spec) => {
            super::album_composer::on_upload_failed(c, spec.batch_id);
            return;
        }
        UploadPayload::PollMedia(spec) => {
            super::polls::on_upload_failed(c, spec.batch_id);
            return;
        }
        UploadPayload::ReplaceMessageMedia(_) => {
            c.status_banner = Some("Failed to upload replacement media".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
        UploadPayload::SecretPhoto {
            chat_id, random_id, ..
        }
        | UploadPayload::SecretDocument {
            chat_id, random_id, ..
        }
        | UploadPayload::SecretVoice {
            chat_id, random_id, ..
        } => (ChatId::Secret(chat_id), random_id),
        UploadPayload::ContactProfilePhoto { user_id, .. } => {
            super::extended_profile::on_contact_photo_upload_failed(c, user_id);
            return;
        }
        UploadPayload::CreateStickerPack { .. } => {
            super::stickers_gifs::on_pack_upload_failed(c);
            return;
        }
        UploadPayload::HistoryImport { seq, .. } => {
            super::data_portability::on_history_import_upload_failed(c, seq);
            return;
        }
        UploadPayload::Ringtone { .. } => {
            super::ringtones::on_ringtone_upload_failed(c);
            return;
        }
    };
    mark_upload_failed(c, chat, random_id);
}

pub(super) fn mark_upload_failed(c: &mut TelegramClient, chat: ChatId, random_id: i64) {
    match chat {
        ChatId::Secret(sid) => {
            secret::on_secret_send_error(c, sid, random_id);
        }
        other => {
            if c.pending_random_ids
                .get(&random_id)
                .is_some_and(|pending| pending.is_scheduled_upload())
            {
                super::outgoing::scheduled_upload::pause(
                    c,
                    random_id,
                    "The upload failed. The attachment was not scheduled.".into(),
                );
                return;
            }
            super::outgoing::discard(c, random_id);
            if let Some(list) = c.messages.get_mut(&other.stable_key())
                && let Some(msg) = list.iter_mut().find(|m| m.id == random_id)
            {
                msg.delivery = DeliveryState::Failed;
                c.mark_dirty();
            }
        }
    }
}

pub(crate) fn pump_media_transfers(c: &mut TelegramClient) {
    let home_dc = c.session.home_dc.bare_id();
    let dcs = c.media.idle_download_dcs();
    for dc_id in dcs {
        if dc_id == home_dc {
            while let Some(dl) = c.media.next_download_part_for_dc(dc_id) {
                c.send_rpc_tracked(&dl.request, PendingRpc::DownloadPart { job_id: dl.job_id });
            }
            continue;
        }
        ensure_media_link(c, dc_id);
        let ready_for_rpc = c
            .media_links
            .get(&dc_id)
            .is_some_and(|m| m.link.is_ready() && m.auth == MediaDcAuth::Authorized);
        if !ready_for_rpc {
            continue;
        }
        while let Some(dl) = c.media.next_download_part_for_dc(dc_id) {
            if let Some(entry) = c.media_links.get_mut(&dc_id) {
                match entry.link.send_rpc(&dl.request) {
                    Ok(req_id) => {
                        entry
                            .pending_rpcs
                            .insert(req_id, (dl.job_id, MediaRpcKind::GetFile));
                    }
                    Err(_) => {
                        c.media.reset_downloads_for_dc(dc_id);
                        break;
                    }
                }
            }
        }
    }
    let cdn_dcs = c.media.idle_cdn_download_dcs();
    for dc_id in cdn_dcs {
        ensure_cdn_link(c, dc_id);
        let ready_for_cdn = c.media_links.get(&dc_id).is_some_and(|m| {
            m.link.is_ready() && matches!(m.auth, MediaDcAuth::CdnReady | MediaDcAuth::Authorized)
        });
        if !ready_for_cdn {
            continue;
        }
        while let Some(dl) = c.media.next_cdn_download_part_for_dc(dc_id) {
            if let Some(entry) = c.media_links.get_mut(&dc_id) {
                match entry.link.send_rpc(&dl.request) {
                    Ok(req_id) => {
                        entry
                            .pending_rpcs
                            .insert(req_id, (dl.job_id, MediaRpcKind::GetCdnFile));
                    }
                    Err(_) => {
                        c.media.reset_downloads_for_dc(dc_id);
                        break;
                    }
                }
            }
        }
    }
    super::file_reference::ask_for_expired(c);
    while let Some(ctrl) = c.media.next_cdn_home_request() {
        match ctrl {
            CdnHomeRequest::GetHashes { job_id, request } => match c.link.send_rpc(&request) {
                Ok(req_id) => {
                    c.pending_rpcs
                        .insert(req_id, PendingRpc::GetCdnFileHashes { job_id });
                }
                Err(_) => c.media.fail_download(job_id),
            },
            CdnHomeRequest::Reupload { job_id, request } => match c.link.send_rpc(&request) {
                Ok(req_id) => {
                    c.pending_rpcs
                        .insert(req_id, PendingRpc::ReuploadCdnFile { job_id });
                }
                Err(_) => c.media.fail_download(job_id),
            },
        }
    }
    if let Some(ul) = c.media.next_upload_part() {
        if let Ok(req_id) = c.link.send_rpc_raw(&ul.query) {
            c.pending_rpcs
                .insert(req_id, PendingRpc::UploadPart { job_id: ul.job_id });
        } else if let Some(payload) = c.media.on_upload_error(ul.job_id) {
            on_upload_payload_error(c, payload);
        }
    }
}

pub(crate) fn ensure_media_link(c: &mut TelegramClient, dc_id: i16) {
    let bare = dc_id.max(1);
    if bare == c.session.home_dc.bare_id() {
        return;
    }
    if let Some(entry) = c.media_links.get_mut(&bare) {
        if !entry.link.is_ready() && !entry.link.is_connecting() {
            entry.link.connect_now(unix_time_ms());
        }
        return;
    }
    let config = DcLinkConfig {
        env: c.session.env,
        dc_id: DcId(bare),
        purpose: LinkPurpose::Media,
        connection: build_connection_config(c.session.api_id),
    };
    let mut link = DcLink::new(config, None);
    link.set_wake(c.wake.clone());
    link.connect_now(unix_time_ms());
    c.media_links.insert(
        bare,
        MediaDcLink {
            link,
            auth: MediaDcAuth::NeedsExport,
            addr_index: 0,
            import_rpc_id: None,
            pending_rpcs: HashMap::new(),
        },
    );
}

pub(crate) fn ensure_cdn_link(c: &mut TelegramClient, dc_id: i16) {
    let bare = dc_id.max(1);
    if let Some(entry) = c.media_links.get_mut(&bare) {
        if !entry.link.is_ready() && !entry.link.is_connecting() {
            if entry.auth == MediaDcAuth::CdnReady
                && let Some(addrs) = c.cdn_dc_endpoints.get(&bare)
                && !addrs.is_empty()
            {
                let addr = addrs[entry.addr_index % addrs.len()];
                entry.link.set_custom_addr(Some(addr));
            }
            entry.link.connect_now(unix_time_ms());
        }
        return;
    }
    let custom_addr = c
        .cdn_dc_endpoints
        .get(&bare)
        .and_then(|addrs| addrs.first().copied());
    let has_builtin = crangram_mtproto::dc_endpoint(c.session.env, DcId(bare)).is_some();
    if custom_addr.is_none() && !has_builtin {
        request_config_if_needed(c);
        if c.config_loaded || c.config_failed {
            log::warn!("no endpoint found in Telegram config for CDN DC {bare}");
            c.media.fail_cdn_downloads_for_dc(bare);
        }
        return;
    }
    let config = DcLinkConfig {
        env: c.session.env,
        dc_id: DcId(bare),
        purpose: LinkPurpose::Media,
        connection: build_connection_config(c.session.api_id),
    };
    let mut link = DcLink::new_with_addr(config, None, custom_addr);
    link.set_wake(c.wake.clone());
    link.connect_now(unix_time_ms());
    c.media_links.insert(
        bare,
        MediaDcLink {
            link,
            auth: MediaDcAuth::CdnReady,
            addr_index: 0,
            import_rpc_id: None,
            pending_rpcs: HashMap::new(),
        },
    );
}

pub(crate) fn on_exported_authorization(c: &mut TelegramClient, dc_id: i16, body: &[u8]) {
    let Ok(exported) = types::auth::ExportedAuthorization::from_bytes(body) else {
        on_export_auth_error(c, dc_id);
        return;
    };
    let Some(entry) = c.media_links.get_mut(&dc_id) else {
        return;
    };
    if !entry.link.is_ready() {
        on_export_auth_error(c, dc_id);
        return;
    }
    let req = functions::auth::ImportAuthorization {
        id: exported.id,
        bytes: exported.bytes,
    };
    match entry.link.send_rpc(&req) {
        Ok(req_id) => {
            entry.auth = MediaDcAuth::Importing;
            entry.import_rpc_id = Some(req_id);
        }
        Err(err) => {
            log::warn!("failed to send importAuthorization to DC {dc_id}: {err}");
            on_export_auth_error(c, dc_id);
        }
    }
}

pub(crate) fn on_export_auth_error(c: &mut TelegramClient, dc_id: i16) {
    super::invoice_photos::media_failed(c, dc_id);
    super::broadcast::media_failed(c, dc_id);
    if let Some(entry) = c.media_links.get_mut(&dc_id) {
        entry.auth = MediaDcAuth::NeedsExport;
    }
}

pub(crate) fn tick_media_links(c: &mut TelegramClient, now_ms: u64) {
    let dcs: Vec<i16> = c.media_links.keys().copied().collect();
    let mut need_export_dcs = Vec::new();
    let mut migrate_dcs = Vec::new();
    let mut web_events = Vec::new();
    let mut stream_events = Vec::new();

    for dc_id in dcs {
        let Some(entry) = c.media_links.get_mut(&dc_id) else {
            continue;
        };
        let mut authorized = false;
        let mut lost = false;
        let events = entry.link.tick(now_ms);
        for event in events {
            match event {
                DcEvent::Ready { .. } => {
                    if entry.auth == MediaDcAuth::NeedsExport {
                        need_export_dcs.push(dc_id);
                    }
                    c.media.reset_downloads_for_dc(dc_id);
                }
                DcEvent::RpcResult { req_msg_id, body } => {
                    if entry.import_rpc_id == Some(req_msg_id) {
                        entry.import_rpc_id = None;
                        entry.auth = MediaDcAuth::Authorized;
                        authorized = true;
                    } else if let Some((job_id, kind)) = entry.pending_rpcs.remove(&req_msg_id) {
                        match kind {
                            MediaRpcKind::Broadcast => stream_events.push((job_id, Ok(body))),
                            MediaRpcKind::WebPart => web_events.push((job_id, Some(body))),
                            MediaRpcKind::GetFile => match enums::upload::File::from_bytes(&body) {
                                Ok(file) => c.media.on_download_result(job_id, file),
                                Err(err) => {
                                    log::warn!("failed to decode upload.File response: {err}");
                                    c.media.fail_download(job_id);
                                }
                            },
                            MediaRpcKind::GetCdnFile => {
                                match enums::upload::CdnFile::from_bytes(&body) {
                                    Ok(file) => c.media.on_cdn_download_result(job_id, file),
                                    Err(err) => {
                                        log::warn!(
                                            "failed to decode upload.CdnFile response: {err}"
                                        );
                                        c.media.fail_download(job_id);
                                    }
                                }
                            }
                        }
                    }
                }
                DcEvent::RpcError { req_msg_id, error } => {
                    if entry.import_rpc_id == Some(req_msg_id) {
                        entry.import_rpc_id = None;
                        entry.auth = MediaDcAuth::NeedsExport;
                        lost = true;
                        log::warn!("importAuthorization failed on DC {dc_id}: {error}");
                    } else if let Some((job_id, kind)) = entry.pending_rpcs.remove(&req_msg_id) {
                        if kind == MediaRpcKind::Broadcast {
                            stream_events.push((job_id, Err(error)));
                        } else if kind == MediaRpcKind::WebPart {
                            web_events.push((job_id, None));
                        } else if let Some(next_dc) = c.media.on_download_error(job_id, &error) {
                            migrate_dcs.push((next_dc, kind));
                        }
                    }
                }
                DcEvent::AuthKeyInvalid { .. } => {
                    lost = true;
                    entry.import_rpc_id = None;
                    entry.pending_rpcs.clear();
                    if entry.auth != MediaDcAuth::CdnReady {
                        entry.auth = MediaDcAuth::NeedsExport;
                    }
                    c.media.reset_downloads_for_dc(dc_id);
                }
                DcEvent::Disconnected { .. } => {
                    lost = true;
                    entry.import_rpc_id = None;
                    entry.pending_rpcs.clear();
                    if entry.auth == MediaDcAuth::Importing {
                        entry.auth = MediaDcAuth::NeedsExport;
                    } else if entry.auth == MediaDcAuth::CdnReady
                        && let Some(addrs) = c.cdn_dc_endpoints.get(&dc_id)
                        && addrs.len() > 1
                    {
                        entry.addr_index = (entry.addr_index + 1) % addrs.len();
                        entry.link.set_custom_addr(Some(addrs[entry.addr_index]));
                    }
                    c.media.reset_downloads_for_dc(dc_id);
                }
                DcEvent::Update(_) => {}
            }
        }
        if entry.link.is_ready() && entry.auth == MediaDcAuth::NeedsExport {
            need_export_dcs.push(dc_id);
        }
        if lost {
            super::invoice_photos::media_failed(c, dc_id);
            super::broadcast::media_failed(c, dc_id);
        } else if authorized {
            super::invoice_photos::media_ready(c, dc_id);
            super::broadcast::media_ready(c, dc_id);
        }
    }
    for (id, event) in stream_events {
        match event {
            Ok(bytes) => super::broadcast::receive(c, id, &bytes),
            Err(error) => super::broadcast::rpc_error(c, id, &error),
        }
    }
    for (id, body) in web_events {
        match body {
            Some(bytes) => super::invoice_photos::receive(c, id, &bytes),
            None => super::invoice_photos::fail(c, id),
        }
    }

    if c.link.is_ready() {
        for dc_id in need_export_dcs {
            if let Some(entry) = c.media_links.get_mut(&dc_id)
                && entry.auth == MediaDcAuth::NeedsExport
            {
                entry.auth = MediaDcAuth::Exporting;
                let req = functions::auth::ExportAuthorization {
                    dc_id: i32::from(dc_id),
                };
                c.send_rpc_tracked(&req, PendingRpc::ExportAuthorization { dc_id });
            }
        }
    }
    for (next_dc, kind) in migrate_dcs {
        match kind {
            MediaRpcKind::GetFile | MediaRpcKind::WebPart | MediaRpcKind::Broadcast => {
                ensure_media_link(c, next_dc);
            }
            MediaRpcKind::GetCdnFile => ensure_cdn_link(c, next_dc),
        }
    }
}

fn download_matches_current_media(c: &TelegramClient, target: &DownloadTarget) -> bool {
    match *target {
        DownloadTarget::CloudPhoto {
            chat,
            message_id,
            photo_id,
            ..
        } => match c.message_media_ids.get(&(chat.stable_key(), message_id)) {
            Some(&current) => {
                current == super::MediaObjectId::Photo(photo_id)
                    || current == super::MediaObjectId::WebPagePhoto(photo_id)
            }
            None => downloads::cloud_message(c, chat, message_id)
                .is_none_or(|msg| msg.attachment.is_some()),
        },
        DownloadTarget::CloudDocument {
            chat,
            message_id,
            kind: CloudDocKind::Motion { .. },
            ..
        } => {
            c.pending_doc_downloads
                .get(&(chat.stable_key(), message_id))
                .is_some_and(|current| {
                    current.is_same_document(target)
                        && matches!(
                            current,
                            DownloadTarget::CloudDocument {
                                kind: CloudDocKind::Motion { .. },
                                ..
                            }
                        )
                })
                && downloads::cloud_message(c, chat, message_id).is_some_and(|m| {
                    matches!(m.attachment, Some(MessageAttachment::LivePhoto { .. }))
                })
        }
        DownloadTarget::CloudDocument {
            chat,
            message_id,
            doc_id,
            ..
        }
        | DownloadTarget::CloudDocumentThumb {
            chat,
            message_id,
            doc_id,
            ..
        } => match c.message_media_ids.get(&(chat.stable_key(), message_id)) {
            Some(&current) => current == super::MediaObjectId::Document(doc_id),
            None => downloads::cloud_message(c, chat, message_id)
                .is_none_or(|msg| msg.attachment.is_some()),
        },
        _ => true,
    }
}

fn is_message_keyed_cache_entry(target: &DownloadTarget, cache_key: &str) -> bool {
    let Some((chat, message_id)) = target.message_key() else {
        return false;
    };
    target.motion_cache_key().as_deref() == Some(cache_key)
        || cache_key == crate::storage::message_media_cache_key(chat, message_id)
        || cache_key == crate::storage::cloud_thumb_cache_key(chat.stable_key(), message_id)
}

pub(crate) fn drain_completed_downloads(c: &mut TelegramClient, now_ms: u64) {
    let mut dirty = DirtySlices::NONE;
    while let Some(mut done) = c.media.pop_completed_download() {
        if !done.persisted && super::paid_album::loaded(c, &done.cache_key, &mut done.bytes) {
            continue;
        }
        if !download_matches_current_media(c, &done.target) {
            if done.persisted && is_message_keyed_cache_entry(&done.target, &done.cache_key) {
                crate::storage::remove_media(&done.cache_key);
                c.cached_media_keys.remove(&media_blob_key(&done.cache_key));
            }
            continue;
        }
        if !done.persisted {
            match done.target {
                DownloadTarget::CloudPhoto {
                    chat, message_id, ..
                }
                | DownloadTarget::CloudDocument {
                    chat, message_id, ..
                } => {
                    dirty.insert(super::ephemeral_media::on_media_loaded(
                        c, chat, message_id, done.bytes, now_ms,
                    ));
                }
                _ => {}
            }
            continue;
        }
        c.cached_media_keys.insert(media_blob_key(&done.cache_key));
        dirty.insert(apply_completed_download(c, done));
    }
    while let Some(failed) = c.media.pop_failed_download() {
        if !super::paid_album::failed(c, &failed) && download_matches_current_media(c, &failed) {
            dirty.insert(clear_downloading_flag(c, failed));
        }
    }
    if !dirty.is_empty() {
        c.mark_dirty_slices(dirty);
    }
}

fn apply_completed_download(c: &mut TelegramClient, done: CompletedDownload) -> DirtySlices {
    super::data_usage::record_completed_download(c, &done.target, done.bytes.len());
    match done.target {
        DownloadTarget::Ringtone { clip, doc_id, .. } => {
            super::ringtone_files::received(c, doc_id, clip, Some(done.bytes));
            DirtySlices::ACCOUNT_SETTINGS
        }
        DownloadTarget::EffectSticker {
            file: crate::media::EffectFile::Preview,
            doc_id,
            ..
        } => super::effect_previews::loaded(c, doc_id, done.bytes),
        target @ DownloadTarget::EffectSticker { .. } => {
            super::effect_playback::complete(c, &target, Some(done.bytes))
        }
        DownloadTarget::CustomEmojiAsset { doc_id, .. } => {
            if !done.bytes.is_empty() {
                std::sync::Arc::make_mut(&mut c.effects_dice_emoji.state.inline_thumbnails)
                    .insert(doc_id, SharedBytes::from(done.bytes));
                DirtySlices::EFFECTS_DICE_EMOJI
            } else {
                DirtySlices::NONE
            }
        }
        DownloadTarget::PeerAvatar { chat, photo_id, .. } => {
            if super::peer_refresh::photo_id(c, chat) != Some(photo_id) {
                return DirtySlices::NONE;
            }
            let shared = SharedBytes::from(done.bytes);
            super::sync::apply_peer_avatar(c, chat, &shared);
            let mut dirty = DirtySlices::DIALOGS;
            if super::discussion::on_avatar_loaded(c, chat, &shared) {
                dirty.insert(DirtySlices::DISCUSSION);
            }
            if c.session.user_id.map(ChatId::User) == Some(chat) {
                dirty.insert(DirtySlices::PROFILE);
            }
            dirty
        }
        DownloadTarget::CloudPhoto {
            chat, message_id, ..
        } => {
            let shared = SharedBytes::from(done.bytes);
            if let Some(list) = c.messages.get_mut(&chat.stable_key())
                && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
            {
                apply_photo_download(msg, &shared);
            }
            let disc_hit = super::discussion::for_message_mut(c, chat, message_id, |msg| {
                apply_photo_download(msg, &shared);
            });
            let mut dirty = DirtySlices::PROFILE;
            if c.active_chat == Some(chat) {
                dirty.insert(DirtySlices::MESSAGES);
            }
            if disc_hit {
                dirty.insert(DirtySlices::DISCUSSION);
            }
            dirty
        }
        DownloadTarget::CloudDocument {
            chat,
            message_id,
            kind,
            ..
        } => {
            // A player or an export reads a file from the store, so its message keeps no bytes.
            // The bytes of a large file take tens of milliseconds to copy and to hash.
            let shared = matches!(
                kind,
                CloudDocKind::Voice | CloudDocKind::Sticker | CloudDocKind::Motion { .. }
            )
            .then(|| SharedBytes::from(done.bytes));
            if let Some(list) = c.messages.get_mut(&chat.stable_key())
                && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
            {
                apply_document_download(msg, kind, shared.as_ref());
            }
            let disc_hit = super::discussion::for_message_mut(c, chat, message_id, |msg| {
                apply_document_download(msg, kind, shared.as_ref());
            });
            let mut dirty = DirtySlices::PROFILE;
            if c.active_chat == Some(chat) {
                dirty.insert(DirtySlices::MESSAGES);
            }
            if disc_hit {
                dirty.insert(DirtySlices::DISCUSSION);
            }
            dirty
        }
        DownloadTarget::CloudDocumentThumb {
            chat, message_id, ..
        } => {
            let shared = SharedBytes::from(done.bytes);
            if let Some(list) = c.messages.get_mut(&chat.stable_key())
                && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
            {
                apply_thumb_download(msg, &shared);
            }
            let disc_hit = super::discussion::for_message_mut(c, chat, message_id, |msg| {
                apply_thumb_download(msg, &shared);
            });
            let mut dirty = DirtySlices::PROFILE;
            if c.active_chat == Some(chat) {
                dirty.insert(DirtySlices::MESSAGES);
            }
            if disc_hit {
                dirty.insert(DirtySlices::DISCUSSION);
            }
            dirty
        }
        DownloadTarget::SecretFile {
            chat_id,
            message_id,
            is_photo,
            is_voice,
            ..
        } => {
            let shared = (is_photo || is_voice).then(|| SharedBytes::from(done.bytes));
            if let Some(list) = c.secret_messages.get_mut(&chat_id)
                && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
            {
                match (&mut msg.attachment, is_photo, is_voice) {
                    (Some(MessageAttachment::Photo { bytes, still, .. }), true, _) => {
                        *bytes = shared;
                        *still = crate::PhotoStill::Original;
                    }
                    (Some(MessageAttachment::VoiceNote { ogg_bytes, .. }), _, true) => {
                        *ogg_bytes = shared;
                    }
                    (
                        Some(MessageAttachment::Document {
                            downloaded,
                            downloading,
                            ..
                        }),
                        false,
                        false,
                    ) => {
                        *downloaded = true;
                        *downloading = false;
                    }
                    _ => {}
                }
            }
            secret::persist_secret_messages(c, chat_id);
            if c.active_chat == Some(ChatId::Secret(chat_id)) {
                DirtySlices::MESSAGES.union(DirtySlices::PROFILE)
            } else {
                DirtySlices::PROFILE
            }
        }
    }
}

fn apply_photo_download(msg: &mut ChatMessage, shared: &SharedBytes) {
    match msg.attachment {
        Some(MessageAttachment::Photo {
            ref mut bytes,
            ref mut still,
            ..
        })
        | Some(MessageAttachment::LivePhoto {
            ref mut bytes,
            ref mut still,
            ..
        }) => {
            *bytes = Some(shared.clone());
            *still = crate::model::LivePhotoStill::Original;
        }
        Some(MessageAttachment::WebPage {
            ref mut photo_bytes,
            ..
        }) => {
            *photo_bytes = Some(shared.clone());
        }
        Some(MessageAttachment::Video {
            ref mut thumb_bytes,
            ..
        }) => {
            *thumb_bytes = Some(shared.clone());
        }
        _ => {}
    }
}

fn apply_document_download(
    msg: &mut ChatMessage,
    kind: CloudDocKind,
    shared: Option<&SharedBytes>,
) {
    match (&mut msg.attachment, kind) {
        (
            Some(MessageAttachment::LivePhoto {
                video_bytes,
                downloading,
                ..
            }),
            CloudDocKind::Motion { .. },
        ) => {
            *video_bytes = shared.cloned();
            *downloading = false;
        }
        (Some(MessageAttachment::VoiceNote { ogg_bytes, .. }), CloudDocKind::Voice) => {
            *ogg_bytes = shared.cloned();
        }
        (Some(MessageAttachment::Sticker { bytes, .. }), CloudDocKind::Sticker) => {
            *bytes = shared.cloned();
        }
        (
            Some(MessageAttachment::Document {
                downloaded,
                downloading,
                ..
            }),
            CloudDocKind::File,
        )
        | (
            Some(MessageAttachment::Video {
                downloaded,
                downloading,
                ..
            }),
            CloudDocKind::Video,
        )
        | (
            Some(MessageAttachment::Audio {
                downloaded,
                downloading,
                ..
            }),
            CloudDocKind::Audio,
        ) => {
            *downloaded = true;
            *downloading = false;
        }
        _ => {}
    }
}

fn apply_thumb_download(msg: &mut ChatMessage, shared: &SharedBytes) {
    match msg.attachment {
        Some(MessageAttachment::Video {
            ref mut thumb_bytes,
            ..
        }) => {
            *thumb_bytes = Some(shared.clone());
        }
        Some(MessageAttachment::Sticker { ref mut bytes, .. }) => {
            *bytes = Some(shared.clone());
        }
        _ => {}
    }
}

fn clear_downloading_flag(c: &mut TelegramClient, target: DownloadTarget) -> DirtySlices {
    let mut dirty = DirtySlices::NONE;
    if let DownloadTarget::CloudPhoto {
        chat, message_id, ..
    }
    | DownloadTarget::CloudDocument {
        chat, message_id, ..
    } = &target
    {
        dirty.insert(super::ephemeral_media::on_media_failed(
            c,
            *chat,
            *message_id,
        ));
    }
    match target {
        photo @ DownloadTarget::CloudPhoto { .. } => {
            dirty.insert(super::photo_transfers::failed(c, photo));
        }
        DownloadTarget::CloudDocument {
            chat,
            message_id,
            kind:
                CloudDocKind::File
                | CloudDocKind::Video
                | CloudDocKind::Audio
                | CloudDocKind::Motion { .. },
            ..
        } => {
            downloads::mark(c, chat, message_id, FileState::Remote);
        }
        DownloadTarget::SecretFile {
            chat_id,
            message_id,
            ..
        } => {
            if let Some(list) = c.secret_messages.get_mut(&chat_id)
                && let Some(msg) = list.iter_mut().find(|m| m.id == message_id)
            {
                match &mut msg.attachment {
                    Some(MessageAttachment::Photo { still, .. }) => {
                        *still = crate::PhotoStill::Preview
                    }
                    Some(MessageAttachment::Document { downloading, .. }) => *downloading = false,
                    _ => {}
                }
                if c.active_chat == Some(ChatId::Secret(chat_id)) {
                    dirty.insert(DirtySlices::MESSAGES);
                }
            }
        }
        DownloadTarget::CloudDocument {
            kind: CloudDocKind::Voice | CloudDocKind::Sticker,
            ..
        }
        | DownloadTarget::CloudDocumentThumb { .. } => {}
        DownloadTarget::PeerAvatar { chat, photo_id, .. } => {
            c.queued_avatars
                .remove(&crate::updates::avatar_cache_key(chat, photo_id));
        }
        DownloadTarget::Ringtone { clip, doc_id, .. } => {
            super::ringtone_files::received(c, doc_id, clip, None);
            dirty.insert(DirtySlices::ACCOUNT_SETTINGS);
        }
        target @ DownloadTarget::EffectSticker { .. } => {
            dirty.insert(super::effect_playback::complete(c, &target, None));
        }
        DownloadTarget::CustomEmojiAsset { .. } => {}
    }
    dirty
}

pub(crate) fn drain_ready_uploads(c: &mut TelegramClient) {
    while let Some(ready) = c.media.pop_ready_upload() {
        match ready {
            ReadyUpload::Cloud {
                input_file,
                payload,
            } => {
                send_uploaded_cloud_media(c, input_file, payload);
            }
            ReadyUpload::Secret {
                input_file,
                payload,
            } => {
                secret::send_uploaded_secret_media(c, input_file, payload);
            }
        }
    }
}

fn send_uploaded_cloud_media(
    c: &mut TelegramClient,
    input_file: enums::InputFile,
    payload: UploadPayload,
) {
    if let UploadPayload::ContactProfilePhoto {
        user_id,
        access_hash,
        action,
    } = payload
    {
        super::extended_profile::on_contact_photo_uploaded(
            c,
            user_id,
            access_hash,
            action,
            input_file,
        );
        return;
    }
    if let UploadPayload::CreateStickerPack {
        title,
        short_name,
        emoji,
        file_name,
    } = payload
    {
        super::stickers_gifs::on_sticker_file_uploaded(
            c, input_file, title, short_name, emoji, file_name,
        );
        return;
    }
    if let UploadPayload::HistoryImport {
        seq,
        target_chat,
        media_count,
    } = payload
    {
        super::data_portability::on_history_import_file_uploaded(
            c,
            seq,
            target_chat,
            media_count,
            input_file,
        );
        return;
    }
    if let UploadPayload::Ringtone {
        file_name,
        mime_type,
    } = payload
    {
        super::ringtones::on_ringtone_file_uploaded(c, input_file, file_name, mime_type);
        return;
    }
    let effect = match &payload {
        UploadPayload::EditedMedia { effect_id, .. } => *effect_id,
        _ => None,
    };
    let (chat, media, caption, random_id, reply_to, noforwards, invert_media) = match payload {
        UploadPayload::CloudPhoto {
            chat,
            caption,
            reply_to,
            random_id,
            ttl_seconds,
        } => (
            chat,
            uploaded_photo(input_file, ttl_seconds),
            caption,
            random_id,
            reply_to,
            ttl_seconds.is_some(),
            false,
        ),
        UploadPayload::CloudDocument {
            kind,
            chat,
            file_name,
            mime_type,
            caption,
            reply_to,
            random_id,
            ttl_seconds,
            is_round_video,
        } => (
            chat,
            build_cloud_document_media(
                input_file,
                kind,
                file_name,
                mime_type,
                ttl_seconds,
                is_round_video,
                false,
            ),
            caption,
            random_id,
            reply_to,
            ttl_seconds.is_some(),
            false,
        ),
        UploadPayload::CloudVoice {
            chat,
            duration_secs,
            waveform,
            reply_to,
            random_id,
            ttl_seconds,
        } => (
            chat,
            uploaded_voice(input_file, duration_secs, waveform, ttl_seconds),
            String::new(),
            random_id,
            reply_to,
            ttl_seconds.is_some(),
            false,
        ),
        UploadPayload::EditedMedia {
            chat,
            file_name,
            mime_type,
            caption,
            reply_to,
            random_id,
            delivery,
            spoiler,
            caption_placement,
            video_attr,
            muted_gif,
            video_thumb,
            video_cover,
            video_timestamp,
            live_photo,
            live_video_doc,
            ..
        } => (
            chat,
            super::media_editor::build_edited_cloud_media(
                input_file,
                super::media_editor::EditedCloudMediaSpec {
                    file_name,
                    mime_type,
                    delivery,
                    spoiler,
                    video_attr,
                    muted_gif,
                    video_thumb,
                    video_cover,
                    video_timestamp,
                    live_photo,
                    live_video_doc,
                },
            ),
            caption,
            random_id,
            reply_to,
            false,
            caption_placement.is_inverted(),
        ),
        UploadPayload::EditedVideoCover { upload_id, .. } => {
            super::media_editor::on_cover_file_uploaded(c, input_file, upload_id);
            return;
        }
        UploadPayload::EditedLivePhotoVideo { upload_id, .. } => {
            super::media_editor::on_live_photo_video_file_uploaded(c, input_file, upload_id);
            return;
        }
        UploadPayload::RoundVideo {
            chat,
            file_name,
            mime_type,
            duration_secs,
            width,
            height,
            reply_to,
            random_id,
        } => (
            chat,
            super::voice_recorder::build_round_video_media(
                input_file,
                file_name,
                mime_type,
                duration_secs,
                width,
                height,
            ),
            String::new(),
            random_id,
            reply_to,
            false,
            false,
        ),
        UploadPayload::QuickReplyDocument {
            seq,
            name,
            file_name,
            mime_type,
            caption,
        } => {
            let media = plain_document_media(
                input_file,
                crate::AttachmentKind::File,
                file_name,
                mime_type,
            );
            super::quick_replies::uploaded(c, seq, name, media, &caption);
            return;
        }
        UploadPayload::ProfileMedia { visibility, kind } => {
            super::profile_media::send_uploaded_profile_media(c, input_file, visibility, kind);
            return;
        }
        UploadPayload::StoryMedia(spec) => {
            super::stories::send_uploaded_story(c, input_file, *spec);
            return;
        }
        UploadPayload::AlbumItem(spec) => {
            super::album_composer::on_file_uploaded(c, input_file, *spec);
            return;
        }
        UploadPayload::PollMedia(spec) => {
            super::polls::on_file_uploaded(c, input_file, *spec);
            return;
        }
        UploadPayload::ReplaceMessageMedia(spec) => {
            send_replace_message_media(c, *spec, input_file);
            return;
        }
        _ => return,
    };
    let Some(mut request) = upload_request(c, chat, media, &caption, random_id, reply_to) else {
        mark_upload_failed(c, chat, random_id);
        return;
    };
    request.noforwards = noforwards;
    request.invert_media = invert_media;
    request.effect = effect;
    super::outgoing::submit_upload(c, chat, request);
}

pub(super) fn upload_request(
    c: &TelegramClient,
    chat: ChatId,
    media: enums::InputMedia,
    caption: &str,
    random_id: i64,
    reply_to: Option<enums::InputReplyTo>,
) -> Option<functions::messages::SendMedia> {
    let peer = c.input_peer_for(chat)?;
    let parsed_caption = crate::parse_markdown(caption);
    let caption_entities = crate::rich_text::encode_entities_with_users(
        &parsed_caption.text,
        &parsed_caption.entities,
        |uid| c.input_user_for(uid),
    );
    Some(functions::messages::SendMedia {
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer,
        reply_to,
        media,
        message: parsed_caption.text,
        random_id,
        reply_markup: None,
        entities: (!caption_entities.is_empty()).then_some(caption_entities),
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: super::send_as::input_peer_for(c, chat),
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars: None,
        suggested_post: None,
    })
}

pub(super) fn uploaded_voice(
    input_file: enums::InputFile,
    duration_secs: i32,
    waveform: Vec<u8>,
    ttl_seconds: Option<i32>,
) -> enums::InputMedia {
    enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
        nosound_video: false,
        force_file: false,
        spoiler: false,
        file: input_file,
        thumb: None,
        mime_type: crate::storage::OGG_MIME.to_owned(),
        attributes: vec![enums::DocumentAttribute::Audio(Box::new(
            types::DocumentAttributeAudio {
                voice: true,
                duration: duration_secs,
                title: None,
                performer: None,
                waveform: Some(waveform),
            },
        ))],
        stickers: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds,
    }))
}

pub(super) fn uploaded_photo(
    input_file: enums::InputFile,
    ttl_seconds: Option<i32>,
) -> enums::InputMedia {
    enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
        spoiler: false,
        live_photo: false,
        file: input_file,
        stickers: None,
        ttl_seconds,
        video: None,
    }))
}

pub(super) fn plain_document_media(
    input_file: enums::InputFile,
    kind: crate::AttachmentKind,
    file_name: String,
    mime_type: String,
) -> enums::InputMedia {
    build_cloud_document_media(input_file, kind, file_name, mime_type, None, false, false)
}

fn build_cloud_document_media(
    input_file: enums::InputFile,
    kind: crate::AttachmentKind,
    file_name: String,
    mime_type: String,
    ttl_seconds: Option<i32>,
    is_round_video: bool,
    spoiler: bool,
) -> enums::InputMedia {
    let mut attributes = vec![enums::DocumentAttribute::Filename(
        types::DocumentAttributeFilename { file_name },
    )];
    if kind == crate::AttachmentKind::Media {
        if mime_type == "image/gif" {
            attributes.push(enums::DocumentAttribute::Animated(
                types::DocumentAttributeAnimated,
            ));
        } else if mime_type.starts_with("video/") {
            attributes.push(enums::DocumentAttribute::Video(Box::new(
                types::DocumentAttributeVideo {
                    round_message: is_round_video,
                    supports_streaming: mime_type == "video/mp4" && ttl_seconds.is_none(),
                    nosound: false,
                    duration: 0.0,
                    w: 0,
                    h: 0,
                    preload_prefix_size: None,
                    video_start_ts: None,
                    video_codec: None,
                },
            )));
        } else if mime_type.starts_with("audio/") {
            attributes.push(enums::DocumentAttribute::Audio(Box::new(
                types::DocumentAttributeAudio {
                    voice: false,
                    duration: 0,
                    title: None,
                    performer: None,
                    waveform: None,
                },
            )));
        }
    }
    enums::InputMedia::UploadedDocument(Box::new(types::InputMediaUploadedDocument {
        nosound_video: false,
        force_file: kind == crate::AttachmentKind::File,
        spoiler,
        file: input_file,
        thumb: None,
        mime_type,
        attributes,
        stickers: None,
        video_cover: None,
        video_timestamp: None,
        ttl_seconds,
    }))
}

fn send_replace_message_media(
    c: &mut TelegramClient,
    spec: crate::media::ReplaceMediaUpload,
    input_file: enums::InputFile,
) {
    let crate::media::ReplaceMediaUpload {
        chat,
        message_id,
        caption,
        kind,
        file_name,
        mime_type,
        spoiler,
    } = spec;
    let validated_spoiler = match validate_replace_target(c, chat, message_id, kind, &mime_type) {
        Ok(current_spoiler) => spoiler || current_spoiler,
        Err(reason) => {
            c.status_banner = Some(reason.into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
    };
    if validated_spoiler && !supports_replacement_spoiler(kind, &mime_type) {
        c.status_banner = Some("Spoiler media can only be replaced with a photo or video".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        c.status_banner = Some("Unable to resolve chat for media replacement".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    let media = if kind.sends_photo(&mime_type) {
        enums::InputMedia::UploadedPhoto(Box::new(types::InputMediaUploadedPhoto {
            spoiler: validated_spoiler,
            live_photo: false,
            file: input_file,
            stickers: None,
            ttl_seconds: None,
            video: None,
        }))
    } else {
        build_cloud_document_media(
            input_file,
            kind,
            file_name,
            mime_type,
            None,
            false,
            validated_spoiler,
        )
    };
    let (message, entities) = match caption {
        Some(raw) => {
            let parsed = messaging::prepare_edited_text(c, chat, message_id, &raw);
            let tl_entities = crate::rich_text::encode_entities_with_users(
                &parsed.text,
                &parsed.entities,
                |uid| c.input_user_for(uid),
            );
            (
                Some(parsed.text),
                (!tl_entities.is_empty()).then_some(tl_entities),
            )
        }
        None => (None, None),
    };
    let req = functions::messages::EditMessage {
        no_webpage: false,
        invert_media: false,
        peer,
        id: message_id as i32,
        message,
        media: Some(media),
        reply_markup: None,
        entities,
        schedule_date: None,
        schedule_repeat_period: None,
        quick_reply_shortcut_id: None,
        rich_message: None,
    };
    if let Err(err) = super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ReplaceMessageMedia,
    ) {
        c.status_banner = Some(err);
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

fn empty_media_meta() -> crangram_secret::EncryptedMediaMeta {
    crangram_secret::EncryptedMediaMeta {
        key: [0u8; 32],
        iv: [0u8; 32],
        key_fingerprint: 0,
        original_size: 0,
    }
}
