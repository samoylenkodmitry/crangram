//! Keep an upload only when the original request can be rebuilt exactly.

use crangram_tl::{
    TlSerialize,
    api::{
        enums::{DocumentAttribute, InputFile, InputMedia},
        types::InputMediaUploadedDocument,
    },
};

use super::{DraftTarget, SendMedia, TelegramClient};
use crate::{
    AttachmentKind, ChatMessage, MessageAttachment,
    client::{downloads, transfers},
    media::{VoiceEnvelope, cloud_file},
    storage::{
        self,
        outbox::document::{self, Document, Kind},
    },
};

// A receipt retry must reconstruct the exact Telegram attributes, including the packed waveform.
fn document_kind(media: &InputMediaUploadedDocument) -> Option<Kind> {
    for attribute in &media.attributes {
        match attribute {
            DocumentAttribute::Audio(audio) if audio.voice => {
                return VoiceEnvelope::new(audio.duration, audio.waveform.as_deref()?)
                    .map(Kind::Voice);
            }
            DocumentAttribute::Video(video) if video.round_message => {
                if !video.duration.is_finite()
                    || video.duration.fract() != 0.0
                    || !(0.0..=f64::from(crate::MAX_ROUND_VIDEO_SECS)).contains(&video.duration)
                    || video.w <= 0
                    || video.h <= 0
                {
                    return None;
                }
                return Some(Kind::Round {
                    duration_secs: video.duration as i32,
                    width: video.w,
                    height: video.h,
                });
            }
            _ => {}
        }
    }
    Some(Kind::Document(if media.force_file {
        AttachmentKind::File
    } else {
        AttachmentKind::Media
    }))
}

pub(super) fn save(
    session: &storage::SessionRecord,
    target: DraftTarget,
    rows: &[ChatMessage],
    request: &SendMedia,
    quote: Option<storage::outbox::QuoteAnchor>,
    digest: [u8; 32],
    original: Option<&document::Original>,
) -> Result<bool, crate::ClientError> {
    let (input, kind) = match &request.media {
        InputMedia::UploadedPhoto(photo) => (&photo.file, Kind::Photo),
        InputMedia::UploadedDocument(media) => {
            let Some(kind) = document_kind(media) else {
                return Ok(false);
            };
            (&media.file, kind)
        }
        _ => return Ok(false),
    };
    if request.send_as.is_some()
        || request.noforwards
        || request.invert_media
        || request.effect.is_some()
    {
        return Ok(false);
    }
    let Some(row) = rows
        .iter()
        .find(|row| row.id == request.random_id && row.outgoing)
    else {
        return Ok(false);
    };
    if row.protected
        || row.ttl_seconds > 0
        || (quote.is_none()
            && request.reply_to.as_ref().map(TlSerialize::to_bytes)
                != target
                    .reply_header(row.reply_to_id)
                    .as_ref()
                    .map(TlSerialize::to_bytes))
    {
        return Ok(false);
    }
    let file_id = match input {
        InputFile::InputFile(file) => file.id,
        InputFile::Big(file) => file.id,
        _ => return Ok(false),
    };
    let Some((name, mime, _)) = document::metadata(row, original) else {
        return Ok(false);
    };
    if rebuild_media(input.clone(), kind, name, mime) != request.media {
        return Ok(false);
    }
    document::save(
        session,
        target,
        row,
        &Document {
            quote,
            stage: document::Stage::Submitted,
            file_id,
            kind,
            delivery: if request.silent {
                crate::SendDeliveryMode::Silent
            } else {
                crate::SendDeliveryMode::Normal
            },
            digest,
        },
        original,
    )
}

fn rebuild_media(input: InputFile, kind: Kind, name: &str, mime: &str) -> InputMedia {
    match kind {
        Kind::Photo => transfers::uploaded_photo(input, None),
        Kind::Voice(note) => {
            transfers::uploaded_voice(input, note.duration_secs, note.waveform().to_vec(), None)
        }
        Kind::Round {
            duration_secs,
            width,
            height,
        } => crate::client::voice_recorder::build_round_video_media(
            input,
            name.to_owned(),
            mime.to_owned(),
            duration_secs,
            width,
            height,
        ),
        Kind::Document(kind) => {
            transfers::plain_document_media(input, kind, name.to_owned(), mime.to_owned())
        }
    }
}

// A restored local file becomes a normal media bubble only after Telegram confirms it.
pub(super) fn confirmed(
    attachment: &mut MessageAttachment,
    caption: &str,
    submission: Option<&super::Submission>,
    bytes: Option<Vec<u8>>,
) {
    let MessageAttachment::Document {
        file_name,
        mime_type,
        size_bytes,
        downloaded,
        ..
    } = attachment
    else {
        return;
    };
    let kind = match submission {
        Some(super::Submission::RestoredDocument(file)) => file.kind,
        Some(super::Submission::Upload(request, _)) => match &request.media {
            InputMedia::UploadedPhoto(_) => Kind::Photo,
            InputMedia::UploadedDocument(doc) if !doc.force_file => {
                let Some(kind) = document_kind(doc) else {
                    return;
                };
                kind
            }
            _ => return,
        },
        _ => return,
    };
    match kind {
        Kind::Photo => {
            *attachment = MessageAttachment::Photo {
                bytes: bytes.map(crate::SharedBytes::from),
                width: 0,
                height: 0,
                caption: caption.to_owned(),
                still: crate::PhotoStill::Original,
                spoiler: false,
            };
        }
        Kind::Voice(note) => {
            *attachment = MessageAttachment::VoiceNote {
                duration_secs: note.duration_secs,
                waveform: crangram_voip::audio::extract_waveform_bars(
                    note.waveform(),
                    crate::RECORDING_WAVEFORM_BARS,
                ),
                playing: false,
                progress: 0.0,
                ogg_bytes: bytes.map(crate::SharedBytes::from),
            };
        }
        Kind::Round {
            duration_secs,
            width,
            height,
        } => {
            *attachment = MessageAttachment::Video {
                file_name: std::mem::take(file_name),
                mime_type: std::mem::take(mime_type),
                duration_secs,
                width,
                height,
                is_gif: false,
                is_round: true,
                size_bytes: *size_bytes,
                thumb_bytes: None,
                downloaded: *downloaded,
                downloading: false,
                spoiler: false,
            };
        }
        Kind::Document(AttachmentKind::Media) if mime_type.starts_with("audio/") => {
            let state = if *downloaded {
                downloads::FileState::Here
            } else {
                downloads::FileState::Remote
            };
            *attachment = transfers::local_track(file_name, mime_type, *size_bytes, state);
        }
        Kind::Document(_) => {}
    }
}

pub(in crate::client) enum DocumentProblem {
    Missing,
    Changed,
    Unreadable,
}

impl DocumentProblem {
    pub(in crate::client) fn report(self, c: &mut TelegramClient, chat: crate::ChatId, id: i64) {
        let mut paused = false;
        // A temporary storage error should leave Retry available.
        if !matches!(self, Self::Unreadable)
            && let Some(row) = c
                .messages
                .get_mut(&chat.stable_key())
                .and_then(|rows| rows.iter_mut().find(|row| row.id == id && row.outgoing))
            && let Some(downloaded) = row
                .attachment
                .as_mut()
                .and_then(MessageAttachment::local_upload_downloaded_mut)
        {
            paused = row.delivery == crate::DeliveryState::UploadPaused;
            *downloaded = false;
            // Keep the receipt record, but never restore a rejected cache entry as available.
            storage::discard_upload(&mut c.cached_media_keys, chat, id);
        }
        c.status_banner = Some(
            match self {
                Self::Missing if paused => "The original file is unavailable. Attach it again.",
                Self::Changed if paused => "The original file has changed. Attach it again.",
                Self::Missing => "The original file is unavailable. Telegram may still deliver it.",
                Self::Changed => "The original file has changed. Telegram may still deliver it.",
                Self::Unreadable => "CranGram could not read the file. Try again.",
            }
            .into(),
        );
        c.mark_dirty_slices(crate::DirtySlices::BANNER.union(crate::DirtySlices::MESSAGES));
    }
}

// Read once at the point of use. Export and retry must consume the same bytes they checked.
pub(in crate::client) fn pending_document(
    c: &TelegramClient,
    chat: crate::ChatId,
    id: i64,
) -> Result<Option<Vec<u8>>, DocumentProblem> {
    let Some(pending) = c
        .pending_random_ids
        .get(&id)
        .filter(|pending| pending.chat == chat)
    else {
        return Ok(None);
    };
    let Some((_, _, size_bytes)) = pending
        .schedule_row
        .as_deref()
        .or_else(|| downloads::media_message(c, chat, id))
        .and_then(|row| row.attachment.as_ref())
        .and_then(MessageAttachment::local_upload)
    else {
        return Ok(None);
    };
    let digest = pending.upload_digest().ok_or(DocumentProblem::Missing)?;
    let key = storage::message_media_cache_key(chat, id);
    let bytes = storage::load_media(&key)
        .map_err(|_| DocumentProblem::Unreadable)?
        .ok_or(DocumentProblem::Missing)?;
    if usize::try_from(size_bytes).ok() != Some(bytes.len())
        || crangram_crypto::sha256(&bytes) != *digest
    {
        return Err(DocumentProblem::Changed);
    }
    Ok(Some(bytes))
}

pub(super) fn rebuild(
    c: &TelegramClient,
    target: DraftTarget,
    row: &ChatMessage,
    file: &Document,
    bytes: &[u8],
    reply: Option<crangram_tl::api::enums::InputReplyTo>,
) -> Result<SendMedia, String> {
    let Some((file_name, mime_type, _)) = row
        .attachment
        .as_ref()
        .and_then(MessageAttachment::local_upload)
    else {
        return Err("The pending document is unavailable.".into());
    };
    let media = rebuild_media(
        cloud_file(file.file_id, file_name.to_owned(), bytes),
        file.kind,
        file_name,
        mime_type,
    );
    let mut request = transfers::upload_request(c, target.chat, media, &row.text, row.id, reply)
        .ok_or("Open this chat again to refresh its details.")?;
    if request.send_as.is_some() {
        return Err("Select the original sender to retry this document.".into());
    }
    request.silent = file.delivery == crate::SendDeliveryMode::Silent;
    Ok(request)
}
