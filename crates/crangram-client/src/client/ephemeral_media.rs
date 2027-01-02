//! Client orchestration for one-time voice/video messages and view-once photos (`M21`).

use crangram_tl::api::functions;
use crangram_voip::audio::extract_waveform_bars;
use cranpose_services::unix_time_secs;
use zeroize::Zeroize;

use super::{PendingRpc, TelegramClient, random_i64, transfers};
use crate::{
    ChatId, ChatMessage, DeliveryState, DirtySlices, EphemeralMediaKind, EphemeralMediaLifecycle,
    EphemeralMediaMode, EphemeralMediaSend, EphemeralMediaSummary, EphemeralMediaViewer,
    EphemeralVideoShape, MessageAttachment, SharedBytes,
    media::{CacheLookup, NewUpload, UploadPayload},
    updates::format_time_label,
};

pub(crate) struct ActiveEphemeralSession {
    visit: u64,
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) cache_key: String,
    pub(crate) read_sent: bool,
    pub(crate) consumed_on_server: bool,
    pub(crate) expires_at_ms: Option<u64>,
    pub(crate) viewer: EphemeralMediaViewer,
}

pub(crate) fn cache_key(chat: ChatId, message_id: i64) -> String {
    format!("ephemeral_{}_{message_id}", chat.stable_key())
}

fn can_receive(c: &TelegramClient, chat: ChatId) -> bool {
    let is_bot =
        matches!(chat, ChatId::User(id) if c.users.get(&id).is_some_and(|user| user.is_bot));
    chat.is_other_user(c.session.user_id) && !is_bot
}

pub(crate) fn handle_send_media(c: &mut TelegramClient, send: EphemeralMediaSend) {
    let EphemeralMediaSend {
        chat,
        reply,
        file_name,
        mime_type,
        bytes,
        caption,
        mode,
        video_shape,
    } = send;
    if !mode.is_ephemeral() {
        c.status_banner = Some("Select a view-once or timed expiry mode".to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    if !can_receive(c, chat) {
        c.status_banner = Some("View-once media is only available in private chats".to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }

    let is_image = matches!(
        mime_type.as_str(),
        "image/jpeg" | "image/png" | "image/webp"
    );
    let is_video = mime_type.starts_with("video/");
    let is_audio = mime_type.starts_with("audio/");
    let kind = if is_image {
        EphemeralMediaKind::Photo
    } else if is_audio {
        EphemeralMediaKind::VoiceNote
    } else if is_video {
        EphemeralMediaKind::Video {
            is_round: matches!(video_shape, EphemeralVideoShape::Round),
        }
    } else {
        c.status_banner =
            Some("View-once is supported for photos, voice messages, and videos".to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };

    let effective_mode = mode.normalized_for(kind);
    let ttl_seconds = effective_mode.to_ttl_seconds();
    let target = super::DraftTarget::active(c, chat);
    let choice = transfers::UploadChoice::Local(crate::AttachmentOptions {
        reply,
        ..crate::AttachmentOptions::default()
    });
    let reply = match choice.prepare(c, target) {
        Ok(reply) => reply,
        Err(reason) => {
            c.status_banner = Some(reason.into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
    };
    let random_id = random_i64();
    let summary = EphemeralMediaSummary {
        kind,
        mode: effective_mode,
        lifecycle: EphemeralMediaLifecycle::Unopened,
        duration_secs: 0,
        waveform: if is_audio { vec![0.2; 32] } else { Vec::new() },
        mime_type: mime_type.clone(),
        opened_by_recipient: false,
        caption: caption.clone(),
    };
    push_optimistic_ephemeral(c, chat, random_id, summary, caption.clone(), &reply);

    let payload = match kind {
        EphemeralMediaKind::Photo => UploadPayload::CloudPhoto {
            chat,
            caption,
            reply_to: reply.header,
            random_id,
            ttl_seconds,
        },
        EphemeralMediaKind::VoiceNote => UploadPayload::CloudVoice {
            chat,
            duration_secs: 0,
            waveform: Vec::new(),
            reply_to: reply.header,
            random_id,
            ttl_seconds,
        },
        EphemeralMediaKind::Video { is_round } => UploadPayload::CloudDocument {
            kind: crate::AttachmentKind::Media,
            chat,
            file_name: file_name.clone(),
            mime_type,
            caption,
            reply_to: reply.header,
            random_id,
            ttl_seconds,
            is_round_video: is_round,
        },
    };
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name,
        bytes,
        payload,
    }) {
        mark_optimistic_failed(c, chat, random_id);
        c.status_banner = Some(err.to_string());
        c.mark_dirty();
    }
}

pub(crate) fn handle_stop_and_send_voice(
    c: &mut TelegramClient,
    chat: ChatId,
    mode: EphemeralMediaMode,
) {
    if !mode.is_ephemeral() {
        c.status_banner = Some("Select view-once mode for one-time voice messages".to_owned());
        c.mark_dirty();
        return;
    }
    if !can_receive(c, chat) {
        c.status_banner =
            Some("One-time voice messages are only available in private chats".to_owned());
        c.mark_dirty();
        return;
    }
    let Some(pcm) = super::voice_recorder::take_recorded_pcm(c) else {
        return;
    };
    if pcm.is_empty() {
        c.mark_dirty();
        return;
    }
    match crate::media::encode_ogg_voice(&pcm, crangram_voip::audio::OPUS_SAMPLE_RATE as f32) {
        Ok(encoded) => enqueue_ephemeral_voice_upload(c, chat, encoded, mode),
        Err(err) => {
            c.status_banner = Some(format!("Voice encoding failed: {err}"));
            c.mark_dirty();
        }
    }
}

fn enqueue_ephemeral_voice_upload(
    c: &mut TelegramClient,
    chat: ChatId,
    encoded: crangram_voip::audio::VoiceNoteEncoded,
    mode: EphemeralMediaMode,
) {
    let effective_mode = mode.normalized_for(EphemeralMediaKind::VoiceNote);
    let ttl_seconds = effective_mode.to_ttl_seconds();
    let reply = transfers::UploadReplyOptions::active(c, chat);
    let random_id = random_i64();
    let waveform_bars = extract_waveform_bars(&encoded.waveform, 32);
    let summary = EphemeralMediaSummary {
        kind: EphemeralMediaKind::VoiceNote,
        mode: effective_mode,
        lifecycle: EphemeralMediaLifecycle::Unopened,
        duration_secs: encoded.duration_secs,
        waveform: waveform_bars,
        mime_type: "audio/ogg".to_owned(),
        opened_by_recipient: false,
        caption: String::new(),
    };
    push_optimistic_ephemeral(c, chat, random_id, summary, String::new(), &reply);

    let payload = UploadPayload::CloudVoice {
        chat,
        duration_secs: encoded.duration_secs,
        waveform: encoded.waveform,
        reply_to: reply.header,
        random_id,
        ttl_seconds,
    };
    if let Err(err) = c.media.enqueue_upload(NewUpload {
        file_name: "voice.ogg".to_owned(),
        bytes: encoded.ogg_bytes,
        payload,
    }) {
        mark_optimistic_failed(c, chat, random_id);
        c.status_banner = Some(err.to_string());
        c.mark_dirty();
    }
}

fn push_optimistic_ephemeral(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    summary: EphemeralMediaSummary,
    text: String,
    reply: &transfers::UploadReplyOptions,
) {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Unix timestamps fit within i32 until year 2038 matching Telegram TL"
    )]
    let now_secs = unix_time_secs() as i32;
    let key = chat.stable_key();
    c.individually_protected_messages.insert((key, random_id));
    let msg = ChatMessage {
        protected: true,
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
        attachment: Some(MessageAttachment::EphemeralMedia(summary)),
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    };
    c.messages.entry(key).or_default().push(msg);
    c.pending_random_ids.insert(
        random_id,
        reply.pending(c, super::DraftTarget::active(c, chat), None),
    );
    c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::DIALOGS));
}

fn mark_optimistic_failed(c: &mut TelegramClient, chat: ChatId, random_id: i64) {
    if let Some(list) = c.messages.get_mut(&chat.stable_key())
        && let Some(msg) = list.iter_mut().find(|m| m.id == random_id)
    {
        msg.delivery = DeliveryState::Failed;
    }
}

pub(crate) fn handle_open(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if !c.viewing(chat) {
        return;
    }
    if let Some(active) = c.active_ephemeral.as_ref() {
        // Only an explicit retry of this viewer may replace its failed request.
        if active.chat != chat
            || active.message_id != message_id
            || active.read_sent
            || active.viewer.error.is_none()
        {
            return;
        }
        handle_close(c);
    }

    let key = chat.stable_key();
    let Some((outgoing, sender_name, summary)) = c
        .messages
        .get(&key)
        .and_then(|rows| rows.iter().find(|m| m.id == message_id))
        .and_then(|msg| match &msg.attachment {
            Some(MessageAttachment::EphemeralMedia(summary)) => {
                Some((msg.outgoing, msg.sender_name.clone(), summary.clone()))
            }
            _ => None,
        })
    else {
        return;
    };

    if summary.kind != EphemeralMediaKind::Photo && super::messaging::call_owns_audio(c) {
        c.status_banner = Some("Finish the call before opening this message.".to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    if outgoing {
        c.status_banner = Some("You cannot reopen one-time media you sent".to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    if c.consumed_ephemeral.ensure_ready(&c.session).is_err() {
        c.status_banner = Some("Could not check one-time media expiry. Try again.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    if summary.lifecycle == EphemeralMediaLifecycle::Expired
        || c.consumed_ephemeral.contains(&(key, message_id))
    {
        expire_message(c, chat, message_id);
        c.status_banner = Some("This one-time media has expired".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::BANNER));
        return;
    }

    let Some(target) = c.ephemeral_downloads.get(&(key, message_id)).cloned() else {
        expire_message(c, chat, message_id);
        c.status_banner = Some("This one-time media is no longer available".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::BANNER));
        return;
    };

    set_lifecycle(c, chat, message_id, EphemeralMediaLifecycle::Loading);
    let dl_key = cache_key(chat, message_id);
    let remaining_secs = match summary.mode {
        EphemeralMediaMode::TimedSecs(secs) => Some(u32::try_from(secs.clamp(1, 60)).unwrap_or(1)),
        EphemeralMediaMode::Standard | EphemeralMediaMode::ViewOnce => None,
    };
    c.active_ephemeral = Some(ActiveEphemeralSession {
        visit: c.app_lock.visits().value().0,
        chat,
        message_id,
        cache_key: dl_key.clone(),
        read_sent: false,
        consumed_on_server: false,
        expires_at_ms: None,
        viewer: EphemeralMediaViewer {
            chat,
            message_id,
            sender_name,
            kind: summary.kind,
            mode: summary.mode,
            loading: true,
            error: None,
            media_bytes: None,
            mime_type: summary.mime_type,
            duration_secs: summary.duration_secs,
            waveform: summary.waveform,
            remaining_secs,
            caption: summary.caption,
            playback_progress: 0.0,
        },
    });
    c.media
        .enqueue_download_with_cache(dl_key, target, CacheLookup::MemoryOnly);
    c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::EPHEMERAL_MEDIA));
}

// A transfer can finish during ringing. Cancel before recording a view or sending a read.
pub(super) fn cancel_pending_playback(c: &mut TelegramClient) {
    if c.active_ephemeral.as_ref().is_some_and(|session| {
        session.viewer.loading && session.viewer.kind != EphemeralMediaKind::Photo
    }) {
        handle_close(c);
    }
}

pub(super) fn owns_playback(c: &TelegramClient) -> bool {
    c.active_ephemeral
        .as_ref()
        .is_some_and(|session| session.viewer.owns_playback())
}

pub(crate) fn on_media_loaded(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    mut bytes: Vec<u8>,
    now_ms: u64,
) -> DirtySlices {
    let Some(loading) = c.active_ephemeral.as_ref().filter(|active| {
        active.chat == chat && active.message_id == message_id && active.viewer.loading
    }) else {
        bytes.zeroize();
        return DirtySlices::NONE;
    };
    // A pause and a fast unlock can both precede the interruption collector.
    if !c.viewing(chat)
        || c.app_lock.visits().value().0 != loading.visit
        || (loading.viewer.kind != EphemeralMediaKind::Photo
            && super::messaging::call_owns_audio(c))
    {
        bytes.zeroize();
        handle_close(c);
        return DirtySlices::MESSAGES.union(DirtySlices::EPHEMERAL_MEDIA);
    }
    if bytes.is_empty() {
        return on_media_failed(c, chat, message_id);
    }

    if let Err(error) = c
        .consumed_ephemeral
        .begin_view((chat.stable_key(), message_id))
    {
        bytes.zeroize();
        log::warn!("Could not record one-time media open: {error}");
        let dirty = on_media_failed(c, chat, message_id);
        if let Some(session) = &mut c.active_ephemeral {
            session.viewer.error = Some(
                "Could not save one-time media expiry. Check device storage and retry.".into(),
            );
        }
        return dirty;
    }

    let send_read_id = if let Some(session) = &mut c.active_ephemeral {
        session.viewer.loading = false;
        session.viewer.error = None;
        session.viewer.media_bytes = Some(SharedBytes::from(bytes));
        if let EphemeralMediaMode::TimedSecs(secs) = session.viewer.mode {
            let clamped = u32::try_from(secs.clamp(1, 60)).unwrap_or(1);
            session.expires_at_ms = Some(now_ms.saturating_add(u64::from(clamped) * 1000));
            session.viewer.remaining_secs = Some(clamped);
        }
        if !session.read_sent {
            session.read_sent = true;
            i32::try_from(message_id).ok().filter(|&id| id > 0)
        } else {
            None
        }
    } else {
        bytes.zeroize();
        None
    };

    c.ephemeral_downloads
        .remove(&(chat.stable_key(), message_id));
    set_lifecycle(c, chat, message_id, EphemeralMediaLifecycle::Active);
    if let Some(msg_id) = send_read_id {
        let req = functions::messages::ReadMessageContents { id: vec![msg_id] };
        c.send_rpc_tracked(
            &req,
            PendingRpc::ReadEphemeralMediaContents { chat, message_id },
        );
    }
    let mut dirty = DirtySlices::MESSAGES.union(DirtySlices::EPHEMERAL_MEDIA);
    if owns_playback(c) {
        // Keep a draft, but never record the note or mix it with the draft preview.
        super::voice_recorder::handle_pause(c);
        if c.voice_player.state().is_some() {
            c.voice_player.pause_for_other_audio(&mut c.audio);
            dirty = dirty.union(DirtySlices::DISCUSSION);
        }
    }
    dirty
}

pub(crate) fn on_media_failed(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
) -> DirtySlices {
    let Some(session) = &mut c.active_ephemeral else {
        return DirtySlices::NONE;
    };
    if session.chat != chat || session.message_id != message_id || !session.viewer.loading {
        return DirtySlices::NONE;
    }
    session.viewer.loading = false;
    session.viewer.error = Some("Failed to load one-time media".to_owned());
    if !session.read_sent {
        set_lifecycle(c, chat, message_id, EphemeralMediaLifecycle::Unopened);
    }
    DirtySlices::MESSAGES.union(DirtySlices::EPHEMERAL_MEDIA)
}

pub(crate) fn on_read_contents_result(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if let Some(session) = &mut c.active_ephemeral
        && session.chat == chat
        && session.message_id == message_id
    {
        session.consumed_on_server = true;
    }
}

pub(crate) fn handle_close(c: &mut TelegramClient) {
    let Some(mut session) = c.active_ephemeral.take() else {
        return;
    };
    session.viewer.media_bytes = None;
    c.media.cancel_download(&session.cache_key);
    if session.read_sent || session.consumed_on_server {
        expire_message(c, session.chat, session.message_id);
    } else {
        restore_unopened_if_loading(c, session.chat, session.message_id);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::EPHEMERAL_MEDIA));
}

pub(crate) fn handle_finish_playback(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    let matches_active = c.active_ephemeral.as_ref().is_some_and(|active| {
        active.chat == chat && active.message_id == message_id && active.read_sent
    });
    if matches_active {
        handle_close(c);
    }
}

pub(crate) fn handle_update_playback_progress(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    progress: f32,
) {
    let Some(session) = &mut c.active_ephemeral else {
        return;
    };
    if session.chat != chat || session.message_id != message_id || !session.read_sent {
        return;
    }
    let clamped = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if (session.viewer.playback_progress - clamped).abs() >= 0.005 {
        session.viewer.playback_progress = clamped;
        c.mark_dirty_slices(DirtySlices::EPHEMERAL_MEDIA);
    }
}

pub(crate) fn tick_expiry(c: &mut TelegramClient, now_ms: u64) {
    let Some(deadline) = c
        .active_ephemeral
        .as_ref()
        .and_then(|session| session.expires_at_ms)
    else {
        return;
    };
    if now_ms >= deadline {
        handle_close(c);
        return;
    }
    let remaining_ms = deadline.saturating_sub(now_ms);
    let remaining_secs = u32::try_from(remaining_ms.div_ceil(1000)).unwrap_or(u32::MAX);
    if let Some(session) = &mut c.active_ephemeral
        && session.viewer.remaining_secs != Some(remaining_secs)
    {
        session.viewer.remaining_secs = Some(remaining_secs);
        c.mark_dirty_slices(DirtySlices::EPHEMERAL_MEDIA);
    }
}

pub(crate) fn on_read_messages_contents(c: &mut TelegramClient, message_ids: &[i32]) {
    if message_ids.is_empty() {
        return;
    }
    let mut changed = false;
    let mut to_cancel: Vec<(ChatId, i64)> = Vec::new();

    for (&chat_key, rows) in &mut c.messages {
        for msg in rows.iter_mut() {
            let Ok(id32) = i32::try_from(msg.id) else {
                continue;
            };
            if !message_ids.contains(&id32) {
                continue;
            }
            let Some(MessageAttachment::EphemeralMedia(summary)) = &mut msg.attachment else {
                continue;
            };
            c.consumed_ephemeral.insert((chat_key, msg.id));
            if msg.outgoing {
                if !summary.opened_by_recipient
                    || summary.lifecycle != EphemeralMediaLifecycle::Expired
                {
                    summary.opened_by_recipient = true;
                    summary.lifecycle = EphemeralMediaLifecycle::Expired;
                    changed = true;
                }
            } else {
                let is_open_here = c.active_ephemeral.as_ref().is_some_and(|active| {
                    active.chat.stable_key() == chat_key
                        && active.message_id == msg.id
                        && active.read_sent
                });
                if is_open_here {
                    if let Some(active) = &mut c.active_ephemeral {
                        active.consumed_on_server = true;
                    }
                } else {
                    if summary.lifecycle != EphemeralMediaLifecycle::Expired {
                        summary.lifecycle = EphemeralMediaLifecycle::Expired;
                        changed = true;
                    }
                    if let Some(chat) = c.dialogs.get(&chat_key).map(|d| d.id).or(c.active_chat)
                        && chat.stable_key() == chat_key
                    {
                        to_cancel.push((chat, msg.id));
                    } else {
                        c.ephemeral_downloads.remove(&(chat_key, msg.id));
                    }
                }
            }
        }
    }

    for (chat, msg_id) in to_cancel {
        c.ephemeral_downloads.remove(&(chat.stable_key(), msg_id));
        c.media.cancel_download(&cache_key(chat, msg_id));
        if c.active_ephemeral
            .as_ref()
            .is_some_and(|active| active.chat == chat && active.message_id == msg_id)
            && let Some(mut session) = c.active_ephemeral.take()
        {
            session.viewer.media_bytes = None;
            c.mark_dirty_slices(DirtySlices::EPHEMERAL_MEDIA);
        }
    }

    if changed {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_chat_left(c: &mut TelegramClient, next_chat: Option<ChatId>) {
    let should_close = c
        .active_ephemeral
        .as_ref()
        .is_some_and(|active| Some(active.chat) != next_chat);
    if should_close {
        handle_close(c);
    }
}

pub(super) fn withdraw(c: &mut TelegramClient, removed: impl Fn(i64) -> bool) {
    c.ephemeral_downloads.retain(|&key, _| {
        if removed(key.1) {
            c.consumed_ephemeral.insert(key);
            return false;
        }
        true
    });
    if c.active_ephemeral
        .as_ref()
        .is_some_and(|s| removed(s.message_id))
        && let Some(mut session) = c.active_ephemeral.take()
    {
        c.consumed_ephemeral
            .insert((session.chat.stable_key(), session.message_id));
        session.viewer.media_bytes = None;
        c.media.cancel_download(&session.cache_key);
        c.mark_dirty_slices(DirtySlices::EPHEMERAL_MEDIA);
    }
}

pub(crate) fn clear_all(c: &mut TelegramClient) {
    if let Some(mut session) = c.active_ephemeral.take() {
        session.viewer.media_bytes = None;
        c.media.cancel_download(&session.cache_key);
    }
    c.ephemeral_downloads.clear();
    c.consumed_ephemeral = crate::storage::ConsumedMedia::default();
}

// A history response may predate a local close or a read on another device.
// An older history page must respect the account's receipts even after restart.
pub(super) fn reconcile(c: &mut TelegramClient, row: &mut crate::updates::ExtractedMessage) {
    let Some(MessageAttachment::EphemeralMedia(summary)) = &mut row.message.attachment else {
        return;
    };
    let key = (row.chat.stable_key(), row.message.id);
    let session = c
        .active_ephemeral
        .as_ref()
        .filter(|s| s.chat == row.chat && s.message_id == row.message.id);
    // A read echo does not stop a playback already in progress.
    if session.is_some_and(|s| s.read_sent) {
        summary.lifecycle = EphemeralMediaLifecycle::Active;
        row.ephemeral_download = None;
        return;
    }
    if summary.lifecycle == EphemeralMediaLifecycle::Expired || c.consumed_ephemeral.contains(&key)
    {
        summary.lifecycle = EphemeralMediaLifecycle::Expired;
        summary.opened_by_recipient |= row.message.outgoing;
        row.ephemeral_download = None;
        if session.is_some() {
            handle_close(c);
        }
        c.consumed_ephemeral.insert(key);
        c.ephemeral_downloads.remove(&key);
        return;
    }
    if session.is_some_and(|s| s.viewer.loading) {
        summary.lifecycle = EphemeralMediaLifecycle::Loading;
    }
    if let Some(target) = row.ephemeral_download.take() {
        c.ephemeral_downloads.insert(key, target);
    }
}

fn expire_message(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    let key = chat.stable_key();
    c.ephemeral_downloads.remove(&(key, message_id));
    c.consumed_ephemeral.insert((key, message_id));
    set_lifecycle(c, chat, message_id, EphemeralMediaLifecycle::Expired);
}

fn set_lifecycle(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    lifecycle: EphemeralMediaLifecycle,
) {
    if let Some(rows) = c.messages.get_mut(&chat.stable_key())
        && let Some(msg) = rows.iter_mut().find(|m| m.id == message_id)
        && let Some(MessageAttachment::EphemeralMedia(summary)) = &mut msg.attachment
    {
        summary.lifecycle = lifecycle;
    }
}

fn restore_unopened_if_loading(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    if let Some(rows) = c.messages.get_mut(&chat.stable_key())
        && let Some(msg) = rows.iter_mut().find(|m| m.id == message_id)
        && let Some(MessageAttachment::EphemeralMedia(summary)) = &mut msg.attachment
        && summary.lifecycle == EphemeralMediaLifecycle::Loading
    {
        summary.lifecycle = EphemeralMediaLifecycle::Unopened;
    }
}
